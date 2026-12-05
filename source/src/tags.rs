//! vSphere tags through the vSphere Automation (CIS) REST API, as RVTools reads them.

use crate::log::Log;
use anyhow::{anyhow, Result};
use futures::stream::{self, StreamExt};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub type TagMap = HashMap<String, BTreeMap<String, Vec<String>>>;

struct Api<'a> {
    http: &'a reqwest::Client,
    base: String,
    token: String,
    legacy: bool, // /rest (vSphere 6.5/6.7) instead of /api
}

impl Api<'_> {
    async fn get(&self, path: &str) -> Result<Value> {
        let r = self.http.get(format!("{}{}", self.base, path)).header("vmware-api-session-id", &self.token).send().await?;
        let st = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if !st.is_success() {
            return Err(anyhow!("GET {path}: HTTP {st}"));
        }
        Ok(if self.legacy { v.get("value").cloned().unwrap_or(Value::Null) } else { v })
    }
    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self.http.post(format!("{}{}", self.base, path)).header("vmware-api-session-id", &self.token).json(body).send().await?;
        let st = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        if !st.is_success() {
            return Err(anyhow!("POST {path}: HTTP {st}"));
        }
        Ok(if self.legacy { v.get("value").cloned().unwrap_or(Value::Null) } else { v })
    }
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default()
}

pub async fn fetch(http: &reqwest::Client, base: &str, user: &str, pass: &str, log: &Log) -> Result<TagMap> {
    // Session: /api (7.0+) first, then /rest (6.5/6.7).
    let mut api = None;
    for (path, legacy) in [("/api/session", false), ("/rest/com/vmware/cis/session", true)] {
        let r = http.post(format!("{base}{path}")).basic_auth(user, Some(pass)).send().await;
        match r {
            Ok(resp) if resp.status().is_success() => {
                let v: Value = resp.json().await.unwrap_or(Value::Null);
                let token = if legacy { v.get("value").and_then(|x| x.as_str()) } else { v.as_str() }.map(|s| s.to_string());
                if let Some(token) = token {
                    api = Some(Api { http, base: base.to_string(), token, legacy });
                    break;
                }
            }
            Ok(resp) => log.debug(format!("tags: {path} -> HTTP {}", resp.status())),
            Err(e) => log.debug(format!("tags: {path} -> {e}")),
        }
    }
    let api = api.ok_or_else(|| anyhow!("cannot open a vSphere Automation API session (tags unavailable)"))?;
    let (cat_list, tag_list, cat_item, tag_item, assoc) = if api.legacy {
        (
            "/rest/com/vmware/cis/tagging/category",
            "/rest/com/vmware/cis/tagging/tag",
            "/rest/com/vmware/cis/tagging/category/id:",
            "/rest/com/vmware/cis/tagging/tag/id:",
            "/rest/com/vmware/cis/tagging/tag-association?~action=list-attached-objects-on-tags",
        )
    } else {
        (
            "/api/cis/tagging/category",
            "/api/cis/tagging/tag",
            "/api/cis/tagging/category/",
            "/api/cis/tagging/tag/",
            "/api/cis/tagging/tag-association?action=list-attached-objects-on-tags",
        )
    };
    let result = async {
        let cats = ids(&api.get(cat_list).await?);
        let tags = ids(&api.get(tag_list).await?);
        log.debug(format!("tags: {} categories, {} tags", cats.len(), tags.len()));
        let cat_names: HashMap<String, String> = stream::iter(cats)
            .map(|id| {
                let api = &api;
                async move {
                    let v = api.get(&format!("{cat_item}{}", urlenc(&id))).await.ok()?;
                    Some((id, v.get("name")?.as_str()?.to_string()))
                }
            })
            .buffer_unordered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let tag_info: HashMap<String, (String, String)> = stream::iter(tags.clone())
            .map(|id| {
                let api = &api;
                async move {
                    let v = api.get(&format!("{tag_item}{}", urlenc(&id))).await.ok()?;
                    Some((id, (v.get("name")?.as_str()?.to_string(), v.get("category_id")?.as_str()?.to_string())))
                }
            })
            .buffer_unordered(16)
            .filter_map(|x| async move { x })
            .collect()
            .await;
        let mut out: TagMap = HashMap::new();
        for chunk in tags.chunks(200) {
            let v = api.post(assoc, &serde_json::json!({ "tag_ids": chunk })).await?;
            for item in v.as_array().cloned().unwrap_or_default() {
                let tid = item.get("tag_id").and_then(|x| x.as_str()).unwrap_or("");
                let Some((tname, cid)) = tag_info.get(tid) else { continue };
                let cname = cat_names.get(cid).cloned().unwrap_or_else(|| cid.clone());
                for o in item.get("object_ids").and_then(|x| x.as_array()).cloned().unwrap_or_default() {
                    if let Some(oid) = o.get("id").and_then(|x| x.as_str()) {
                        let e = out.entry(oid.to_string()).or_default().entry(cname.clone()).or_default();
                        if !e.contains(tname) {
                            e.push(tname.clone());
                        }
                    }
                }
            }
        }
        for m in out.values_mut() {
            for v in m.values_mut() {
                v.sort();
            }
        }
        Ok::<TagMap, anyhow::Error>(out)
    }
    .await;
    let logout = if api.legacy { "/rest/com/vmware/cis/session" } else { "/api/session" };
    let _ = http.delete(format!("{base}{logout}")).header("vmware-api-session-id", &api.token).send().await;
    result
}

fn urlenc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b':' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
