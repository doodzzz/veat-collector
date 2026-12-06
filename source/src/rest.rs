//! vSphere Automation REST API session, shared by the tag and the Supervisor/VPC readers.

use crate::log::Log;
use anyhow::{anyhow, Result};
use serde_json::Value;

pub struct Rest {
    http: reqwest::Client,
    base: String,
    token: String,
    /// /rest (vSphere 6.5/6.7) instead of /api.
    pub legacy: bool,
}

/// Result of a GET that may be missing on this vCenter.
pub enum Got {
    Ok(Value),
    /// 404 (or 400 for an unknown operation on older releases): the API does not exist here.
    Missing,
    /// 401/403: the account may not read it.
    Denied(u16),
    Failed(String),
}

impl Rest {
    /// Opens a session: /api (7.0+) first, then /rest (6.5/6.7).
    pub async fn login(http: &reqwest::Client, base: &str, user: &str, pass: &str, log: &Log) -> Result<Rest> {
        for (path, legacy) in [("/api/session", false), ("/rest/com/vmware/cis/session", true)] {
            let r = http.post(format!("{base}{path}")).basic_auth(user, Some(pass)).send().await;
            match r {
                Ok(resp) if resp.status().is_success() => {
                    let v: Value = resp.json().await.unwrap_or(Value::Null);
                    let token = if legacy { v.get("value").and_then(|x| x.as_str()) } else { v.as_str() }.map(|s| s.to_string());
                    if let Some(token) = token {
                        log.debug(format!("REST session opened ({path})"));
                        return Ok(Rest { http: http.clone(), base: base.to_string(), token, legacy });
                    }
                }
                Ok(resp) => log.debug(format!("REST: {path} -> HTTP {}", resp.status())),
                Err(e) => log.debug(format!("REST: {path} -> {e}")),
            }
        }
        Err(anyhow!("cannot open a vSphere Automation API session"))
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        match self.try_get(path).await {
            Got::Ok(v) => Ok(v),
            Got::Missing => Err(anyhow!("GET {path}: not found")),
            Got::Denied(s) => Err(anyhow!("GET {path}: HTTP {s}")),
            Got::Failed(e) => Err(anyhow!("GET {path}: {e}")),
        }
    }

    pub async fn try_get(&self, path: &str) -> Got {
        let r = match self.http.get(format!("{}{}", self.base, path)).header("vmware-api-session-id", &self.token).send().await {
            Ok(r) => r,
            Err(e) => return Got::Failed(e.to_string()),
        };
        let st = r.status().as_u16();
        let body = r.bytes().await.unwrap_or_default();
        match st {
            200..=299 => {
                let v: Value = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).unwrap_or(Value::Null) };
                Got::Ok(if self.legacy { v.get("value").cloned().unwrap_or(Value::Null) } else { v })
            }
            404 | 400 | 405 | 501 => Got::Missing,
            401 | 403 => Got::Denied(st),
            _ => Got::Failed(format!("HTTP {st}")),
        }
    }

    pub async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self.http.post(format!("{}{}", self.base, path)).header("vmware-api-session-id", &self.token).json(body).send().await?;
        let st = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if !st.is_success() {
            return Err(anyhow!("POST {path}: HTTP {st}"));
        }
        Ok(if self.legacy { v.get("value").cloned().unwrap_or(Value::Null) } else { v })
    }

    pub async fn logout(&self) {
        let path = if self.legacy { "/rest/com/vmware/cis/session" } else { "/api/session" };
        let _ = self.http.delete(format!("{}{path}", self.base)).header("vmware-api-session-id", &self.token).send().await;
    }
}

/// Percent-encodes an identifier for use in a URL path.
pub fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
