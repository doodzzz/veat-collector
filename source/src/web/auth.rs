//! Single administrator login: scrypt password hash on disk, server-side sessions in memory,
//! CSRF token per session, and a per-address throttle on failed logins.

use super::config::{random_bytes, write_private, WebConfig};
use anyhow::{bail, Context, Result};
use base64::Engine;
use scrypt::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const USER: &str = "admin";
pub const MIN_PASSWORD: usize = 12;
pub const COOKIE: &str = "veatc_session";
const MAX_FAILURES: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(10 * 60);

#[derive(Serialize, Deserialize, Clone)]
pub struct Admin {
    pub user: String,
    pub hash: String,
    pub must_change: bool,
    pub changed: String,
}

pub fn hash_password(pw: &str) -> Result<String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|e| anyhow::anyhow!("salt: {e}"))?;
    // ln=15 (32 MiB), r=8, p=1: about 0.1 s per check
    let params = scrypt::Params::new(15, 8, 1, 32).map_err(|e| anyhow::anyhow!("scrypt params: {e}"))?;
    let h = scrypt::Scrypt
        .hash_password_customized(pw.as_bytes(), None, None, params, &salt)
        .map_err(|e| anyhow::anyhow!("hash: {e}"))?;
    Ok(h.to_string())
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    let Ok(h) = PasswordHash::new(hash) else { return false };
    scrypt::Scrypt.verify_password(pw.as_bytes(), &h).is_ok()
}

pub fn check_policy(pw: &str) -> Result<()> {
    if pw.chars().count() < MIN_PASSWORD {
        bail!("the password must have at least {MIN_PASSWORD} characters");
    }
    if pw.chars().count() > 256 {
        bail!("the password is too long (256 characters at most)");
    }
    if pw.trim() != pw {
        bail!("the password must not start or end with spaces");
    }
    Ok(())
}

pub fn generate_password() -> String {
    // 18 random bytes -> 24 URL-safe characters
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<18>())
}

pub fn load_admin(cfg: &WebConfig) -> Result<Option<Admin>> {
    let p = cfg.admin_file();
    match std::fs::read(&p) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b).with_context(|| format!("{} is damaged; reset it with `veat-collector web-password`", p.display()))?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", p.display())),
    }
}

pub fn save_admin(cfg: &WebConfig, pw: &str, must_change: bool) -> Result<()> {
    let a = Admin {
        user: USER.into(),
        hash: hash_password(pw)?,
        must_change,
        changed: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    };
    write_private(&cfg.admin_file(), &serde_json::to_vec_pretty(&a)?, 0o600, &cfg.data)
}

pub struct Session {
    pub csrf: String,
    pub created: Instant,
    pub seen: Instant,
    pub must_change: bool,
}

#[derive(Default)]
pub struct Auth {
    sessions: Mutex<HashMap<String, Session>>,
    failures: Mutex<HashMap<IpAddr, Vec<Instant>>>,
}

pub enum Login {
    Ok { token: String, csrf: String, must_change: bool },
    Wrong,
    Throttled(u64),
    NotConfigured,
}

fn key(token: &str) -> String {
    let d = Sha256::digest(token.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

impl Auth {
    pub async fn login(&self, cfg: &WebConfig, ip: IpAddr, pw: &str) -> Result<Login> {
        if let Some(wait) = self.throttled(ip) {
            return Ok(Login::Throttled(wait));
        }
        let Some(admin) = load_admin(cfg)? else { return Ok(Login::NotConfigured) };
        let pw2 = pw.to_string();
        let hash = admin.hash.clone();
        let ok = tokio::task::spawn_blocking(move || verify_password(&pw2, &hash)).await.unwrap_or(false);
        if !ok {
            self.failures.lock().unwrap().entry(ip).or_default().push(Instant::now());
            tokio::time::sleep(Duration::from_millis(400)).await;
            return Ok(Login::Wrong);
        }
        self.failures.lock().unwrap().remove(&ip);
        let token = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<32>());
        let csrf = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes::<24>());
        let now = Instant::now();
        self.sessions.lock().unwrap().insert(
            key(&token),
            Session { csrf: csrf.clone(), created: now, seen: now, must_change: admin.must_change },
        );
        Ok(Login::Ok { token, csrf, must_change: admin.must_change })
    }

    fn throttled(&self, ip: IpAddr) -> Option<u64> {
        let mut f = self.failures.lock().unwrap();
        let v = f.entry(ip).or_default();
        v.retain(|t| t.elapsed() < FAILURE_WINDOW);
        if v.len() >= MAX_FAILURES {
            let oldest = v.iter().min().copied()?;
            return Some(FAILURE_WINDOW.saturating_sub(oldest.elapsed()).as_secs().max(1));
        }
        None
    }

    /// Returns (csrf, must_change) for a valid session and refreshes its idle timer.
    pub fn touch(&self, cfg: &WebConfig, token: &str) -> Option<(String, bool)> {
        let mut s = self.sessions.lock().unwrap();
        let k = key(token);
        let idle = Duration::from_secs(cfg.idle_minutes * 60);
        let max = Duration::from_secs(cfg.max_hours * 3600);
        let x = s.get(&k)?;
        let valid = x.seen.elapsed() < idle && x.created.elapsed() < max;
        if !valid {
            s.remove(&k);
            return None;
        }
        let x = s.get_mut(&k)?;
        x.seen = Instant::now();
        Some((x.csrf.clone(), x.must_change))
    }

    pub fn logout(&self, token: &str) {
        self.sessions.lock().unwrap().remove(&key(token));
    }

    /// After a password change: every other session ends, this one stays and is unlocked.
    pub fn password_changed(&self, keep: &str) {
        let k = key(keep);
        let mut s = self.sessions.lock().unwrap();
        s.retain(|kk, _| *kk == k);
        if let Some(x) = s.get_mut(&k) {
            x.must_change = false;
        }
    }

    pub fn sweep(&self, cfg: &WebConfig) {
        let idle = Duration::from_secs(cfg.idle_minutes * 60);
        let max = Duration::from_secs(cfg.max_hours * 3600);
        self.sessions.lock().unwrap().retain(|_, x| x.seen.elapsed() < idle && x.created.elapsed() < max);
        self.failures.lock().unwrap().retain(|_, v| v.iter().any(|t| t.elapsed() < FAILURE_WINDOW));
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}

/// Constant-time string comparison for the CSRF token.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hash_roundtrip() {
        let h = hash_password("correct horse battery").unwrap();
        assert!(h.starts_with("$scrypt$"));
        assert!(verify_password("correct horse battery", &h));
        assert!(!verify_password("correct horse batterz", &h));
        assert!(check_policy("short").is_err());
        assert!(check_policy(" leading-space-pw").is_err());
        assert!(check_policy(&generate_password()).is_ok());
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
