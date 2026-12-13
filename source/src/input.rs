//! List of vCenters or Cloud Directors (CSV): fqdn, ip, username, password [, port]

use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Target {
    #[allow(dead_code)]
    pub line: usize,
    pub fqdn: String,
    pub ip: Option<IpAddr>,
    pub port: u16,
    pub username: String,
    pub password: String,
}

impl Target {
    /// Name used for the output directory and the "VI SDK Server" column.
    pub fn server(&self) -> String {
        if !self.fqdn.is_empty() {
            self.fqdn.clone()
        } else {
            self.ip.map(|i| i.to_string()).unwrap_or_default()
        }
    }
    /// Host used in URLs (TLS name).
    pub fn host(&self) -> String {
        if !self.fqdn.is_empty() {
            self.fqdn.clone()
        } else {
            match self.ip {
                Some(IpAddr::V6(v6)) => format!("[{v6}]"),
                Some(ip) => ip.to_string(),
                None => String::new(),
            }
        }
    }
    /// "VI SDK Server" value: the name as given, with the port when it is not 443.
    pub fn sdk_server(&self) -> String {
        if self.port == 443 { self.server() } else { format!("{}:{}", self.server(), self.port) }
    }
    pub fn dir_name(&self) -> String {
        let s: String = self
            .server()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
            .collect();
        if self.port != 443 { format!("{s}_{}", self.port) } else { s }
    }
}

fn col(headers: &[String], names: &[&str]) -> Option<usize> {
    headers.iter().position(|h| names.contains(&h.as_str()))
}

pub fn load(path: &Path) -> Result<(Vec<Target>, Vec<String>)> {
    let mut warnings = Vec::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(path)
            && m.permissions().mode() & 0o077 != 0 {
                warnings.push(format!(
                    "{} holds passwords and is readable by other users; run: chmod 600 {}",
                    path.display(),
                    path.display()
                ));
            }
    }
    let raw = std::fs::read(path).with_context(|| format!("cannot read the list {}", path.display()))?;
    let text = String::from_utf8(raw).map_err(|_| anyhow!("{} is not UTF-8 text", path.display()))?;
    let text = text.trim_start_matches('\u{feff}');
    let delim = {
        let first = text.lines().find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).unwrap_or("");
        if first.matches(';').count() > first.matches(',').count() { b';' } else { b',' }
    };
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .comment(Some(b'#'))
        .flexible(true)
        .trim(csv::Trim::Headers)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.trim().to_lowercase().replace([' ', '-'], "_")).collect();
    let c_fqdn = col(&headers, &["fqdn", "vcenter", "vcenter_fqdn", "server", "host", "hostname", "name"]);
    let c_ip = col(&headers, &["ip", "ip_address", "ipaddress", "address"]);
    let c_user = col(&headers, &["username", "user", "user_name", "login"]);
    let c_pass = col(&headers, &["password", "pass", "pwd"]);
    let c_port = col(&headers, &["port"]);
    if c_fqdn.is_none() && c_ip.is_none() {
        bail!("{}: header must contain 'fqdn' and/or 'ip' columns (found: {})", path.display(), headers.join(", "));
    }
    if c_user.is_none() || c_pass.is_none() {
        bail!("{}: header must contain 'username' and 'password' columns (found: {})", path.display(), headers.join(", "));
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (i, rec) in rdr.records().enumerate() {
        let line = i + 2;
        let rec = rec.with_context(|| format!("{}: line {line} is not valid CSV", path.display()))?;
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        let get = |c: Option<usize>| c.and_then(|c| rec.get(c)).unwrap_or("").to_string();
        let fqdn = get(c_fqdn).trim().to_string();
        let ip_s = get(c_ip).trim().to_string();
        // Passwords are taken verbatim (no trimming): spaces can be part of a password.
        let username = get(c_user).trim().to_string();
        let password = get(c_pass);
        let ip = if ip_s.is_empty() {
            None
        } else {
            Some(ip_s.parse::<IpAddr>().map_err(|_| anyhow!("{}: line {line}: '{ip_s}' is not an IP address", path.display()))?)
        };
        if fqdn.is_empty() && ip.is_none() {
            bail!("{}: line {line}: neither fqdn nor ip is set", path.display());
        }
        if username.is_empty() {
            bail!("{}: line {line}: username is empty", path.display());
        }
        if password.is_empty() {
            bail!("{}: line {line}: password is empty", path.display());
        }
        let port = match get(c_port).trim() {
            "" => 443,
            p => p.parse::<u16>().map_err(|_| anyhow!("{}: line {line}: port '{p}' is not a number", path.display()))?,
        };
        let t = Target { line, fqdn, ip, port, username, password };
        let key = t.dir_name().to_lowercase();
        if !seen.insert(key) {
            bail!("{}: line {line}: {} is listed twice", path.display(), t.server());
        }
        out.push(t);
    }
    if out.is_empty() {
        bail!("{}: no rows found (columns fqdn, ip, username, password)", path.display());
    }
    Ok((out, warnings))
}

pub const TEMPLATE: &str = "# VEAT Collector vCenter list (keep this file private: chmod 600)\n\
# fqdn: name used for TLS and in the output; ip: optional, used to connect when DNS is not available\n\
fqdn,ip,username,password\n\
vcenter01.example.local,10.0.0.10,svc-veat@vsphere.local,ChangeMe!\n\
vcenter02.example.local,,EXAMPLE\\svc-veat,\"pass,with,commas\"\n";

/// Template of a VMware Cloud Director list (same format; collected with `--source vcd`).
pub const VCD_TEMPLATE: &str = "# VEAT Collector VMware Cloud Director list (keep this file private: chmod 600)\n\
# collect with --source vcd; username: a provider account of the System organization\n\
fqdn,ip,username,password\n\
vcd01.example.local,10.0.0.20,svc-veat@System,ChangeMe!\n";

/// Template of a VCF Operations list (same format; collected with `--source vcfops`).
pub const VCFOPS_TEMPLATE: &str = "# VEAT Collector VCF Operations list (keep this file private: chmod 600)\n\
# collect with --source vcfops; VCF Operations 9.1 or later, port 443\n\
# username: a local VCF Operations account, or SOURCE\\user for an account of an authentication source\n\
fqdn,ip,username,password\n\
vcfops01.example.local,10.0.0.30,svc-veat,ChangeMe!\n\
vcfops02.example.local,,vIDMAuthSource\\svc-veat@example.local,ChangeMe!\n";
