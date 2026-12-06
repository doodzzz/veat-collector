//! Web service configuration (`/etc/veat-collector/web.toml`) and the data directory layout.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG: &str = "/etc/veat-collector/web.toml";
pub const DEFAULT_DATA: &str = "/var/lib/veat-collector";
pub const DEFAULT_LISTEN: &str = "0.0.0.0:8443";

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct File {
    listen: Option<String>,
    data_dir: Option<PathBuf>,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    session_idle_minutes: Option<u64>,
    session_max_hours: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct WebConfig {
    pub listen: SocketAddr,
    pub data: PathBuf,
    pub tls_cert: PathBuf,
    pub tls_key: PathBuf,
    pub idle_minutes: u64,
    pub max_hours: u64,
    pub config_file: Option<PathBuf>,
}

impl WebConfig {
    /// Reads the config file (a missing default file is fine) and applies command-line overrides.
    pub fn load(path: &Path, listen: Option<&str>, data: Option<&Path>) -> Result<WebConfig> {
        let (f, used) = match std::fs::read_to_string(path) {
            Ok(s) => (toml::from_str::<File>(&s).with_context(|| format!("{} is not valid", path.display()))?, Some(path.to_path_buf())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && path == Path::new(DEFAULT_CONFIG) => (File::default(), None),
            Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
        };
        let listen_s = listen.map(str::to_string).or(f.listen).unwrap_or_else(|| DEFAULT_LISTEN.into());
        let listen: SocketAddr = listen_s
            .parse()
            .with_context(|| format!("listen address '{listen_s}' is not valid (example: 0.0.0.0:8443 or [::]:8443)"))?;
        let data = data.map(Path::to_path_buf).or(f.data_dir).unwrap_or_else(|| PathBuf::from(DEFAULT_DATA));
        if !data.is_absolute() {
            bail!("data_dir must be an absolute path (got {})", data.display());
        }
        let tls_cert = f.tls_cert.unwrap_or_else(|| data.join("web/tls/web.crt"));
        let tls_key = f.tls_key.unwrap_or_else(|| data.join("web/tls/web.key"));
        Ok(WebConfig {
            listen,
            tls_cert,
            tls_key,
            idle_minutes: f.session_idle_minutes.unwrap_or(30).clamp(5, 24 * 60),
            max_hours: f.session_max_hours.unwrap_or(12).clamp(1, 24 * 7),
            data,
            config_file: used,
        })
    }

    pub fn exports(&self) -> PathBuf {
        self.data.join("exports")
    }
    pub fn inputs(&self) -> PathBuf {
        self.data.join("inputs")
    }
    pub fn ca(&self) -> PathBuf {
        self.data.join("ca")
    }
    pub fn keys(&self) -> PathBuf {
        self.data.join("keys")
    }
    pub fn anon_key(&self) -> PathBuf {
        self.keys().join("anon.key")
    }
    pub fn maps(&self) -> PathBuf {
        self.data.join("maps")
    }
    pub fn runs(&self) -> PathBuf {
        self.data.join("runs")
    }
    pub fn tmp(&self) -> PathBuf {
        self.data.join("tmp")
    }
    pub fn admin_file(&self) -> PathBuf {
        self.data.join("web/admin.json")
    }
    /// Upload destinations (secrets inside: 0600). Next to `ca/`, which holds their CA bundles.
    pub fn destinations(&self) -> PathBuf {
        self.data.join("destinations.json")
    }
    pub fn schedules(&self) -> PathBuf {
        self.data.join("web/schedules.json")
    }

    /// Creates the directory tree (private where it holds credentials or keys).
    pub fn ensure_dirs(&self) -> Result<()> {
        for (d, mode) in [
            (self.data.clone(), 0o750),
            (self.exports(), 0o2770),
            (self.inputs(), 0o700),
            (self.ca(), 0o750),
            (self.keys(), 0o700),
            (self.maps(), 0o700),
            (self.runs(), 0o750),
            (self.tmp(), 0o700),
            (self.data.join("web"), 0o700),
        ] {
            if !d.exists() {
                std::fs::create_dir_all(&d).with_context(|| format!("cannot create {}", d.display()))?;
                set_mode(&d, mode);
                fix_owner(&d, &self.data);
            }
        }
        if let Some(p) = self.tls_cert.parent()
            && !p.exists()
        {
            std::fs::create_dir_all(p).with_context(|| format!("cannot create {}", p.display()))?;
            set_mode(p, 0o700);
            fix_owner(p, &self.data);
        }
        Ok(())
    }
}

pub fn set_mode(p: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    }
}

/// When root writes into the data directory (installer, `web-password`), hand the file to the
/// directory's owner so the service account can keep using it.
pub fn fix_owner(p: &Path, data: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        let Ok(m) = std::fs::metadata(data) else { return };
        if m.uid() == 0 {
            return;
        }
        let _ = std::os::unix::fs::chown(p, Some(m.uid()), Some(m.gid()));
    }
}

/// Writes a file atomically with the given mode.
pub fn write_private(path: &Path, bytes: &[u8], mode: u32, data: &Path) -> Result<()> {
    let dir = path.parent().context("path has no parent")?;
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?;
        set_mode(&tmp, mode);
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fix_owner(&tmp, data);
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    use std::io::Read;
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom");
    b
}

pub fn hostname() -> String {
    let mut buf = [0u8; 256];
    let r = unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) };
    if r != 0 {
        return "localhost".into();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).to_string()
}

/// Non-loopback IPv4/IPv6 addresses of this machine (for the certificate and the URL hint).
pub fn host_ips() -> Vec<std::net::IpAddr> {
    let mut out = Vec::new();
    unsafe {
        let mut ifa: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifa) != 0 {
            return out;
        }
        let mut p = ifa;
        while !p.is_null() {
            let a = (*p).ifa_addr;
            if !a.is_null() {
                match (*a).sa_family as i32 {
                    libc::AF_INET => {
                        let sin = &*(a as *const libc::sockaddr_in);
                        let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                        if !ip.is_loopback() {
                            out.push(ip.into());
                        }
                    }
                    libc::AF_INET6 => {
                        let sin6 = &*(a as *const libc::sockaddr_in6);
                        let ip = std::net::Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                        if !ip.is_loopback() && (ip.segments()[0] & 0xffc0) != 0xfe80 {
                            out.push(ip.into());
                        }
                    }
                    _ => {}
                }
            }
            p = (*p).ifa_next;
        }
        libc::freeifaddrs(ifa);
    }
    out.sort();
    out.dedup();
    out
}

/// Free and total bytes of the file system holding `p`.
pub fn disk_space(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let bs = s.f_frsize as u64;
    Some((s.f_bavail as u64 * bs, s.f_blocks as u64 * bs))
}
