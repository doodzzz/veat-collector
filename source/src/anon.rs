//! Anonymization of VM names, VM IPs, ESX host names, ESX IPs and Supervisor addresses.
//!
//! * Names become stable pseudonyms (`vm-<12 hex>`, `esx-<12 hex>`) derived with
//!   HMAC-SHA256 under a secret key, so the same name maps to the same pseudonym
//!   in every tab and in every vCenter collected with the same key.
//! * IPv4/IPv6 addresses are mapped with Crypto-PAn (prefix-preserving, AES-128):
//!   two addresses that share an n-bit prefix still share an n-bit prefix after
//!   mapping, so subnets, duplicates and VLAN/subnet analysis keep working while
//!   the real addresses are hidden. Loopback, link-local (APIPA), multicast,
//!   0.0.0.0 and broadcast are left as they are because they reveal nothing and
//!   analysis tools look for them.

use aes::cipher::{BlockEncrypt, KeyInit};
use aes::Aes128;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Mutex;

type HmacSha256 = Hmac<Sha256>;

pub struct Anon {
    name_key: [u8; 32],
    aes: Aes128,
    pad: [u8; 16],
    cache: Mutex<HashMap<(u8, String), String>>,
    record: bool,
}

pub fn random_key() -> [u8; 32] {
    let mut k = [0u8; 32];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut k);
    } else {
        // Fallback: time + pid hashed (only if /dev/urandom is missing).
        let seed = format!("{:?}{}", std::time::SystemTime::now(), std::process::id());
        k.copy_from_slice(&Sha256::digest(seed.as_bytes()));
    }
    k
}

impl Anon {
    pub fn new(secret: &[u8], record: bool) -> Anon {
        let name_key: [u8; 32] = Sha256::digest([b"veat-names:".as_slice(), secret].concat()).into();
        let ck: [u8; 32] = Sha256::digest([b"veat-cryptopan:".as_slice(), secret].concat()).into();
        let aes = Aes128::new_from_slice(&ck[..16]).expect("aes key");
        let mut pad = aes::Block::clone_from_slice(&ck[16..32]);
        aes.encrypt_block(&mut pad);
        let mut p = [0u8; 16];
        p.copy_from_slice(&pad);
        Anon { name_key, aes, pad: p, cache: Mutex::new(HashMap::new()), record }
    }

    fn token(&self, kind: &str, value: &str) -> String {
        let mut m = <HmacSha256 as Mac>::new_from_slice(&self.name_key).expect("hmac");
        m.update(kind.as_bytes());
        m.update(&[0]);
        m.update(value.as_bytes());
        let d = m.finalize().into_bytes();
        d[..6].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn memo(&self, kind: u8, value: &str, f: impl FnOnce() -> String) -> String {
        if let Some(v) = self.cache.lock().unwrap().get(&(kind, value.to_string())) {
            return v.clone();
        }
        let v = f();
        self.cache.lock().unwrap().insert((kind, value.to_string()), v.clone());
        v
    }

    /// VM name. A trailing " (uuid)" (VMware Cloud Director naming) is preserved.
    pub fn vm(&self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        self.memo(1, name, || {
            let (base, suffix) = split_uuid_suffix(name);
            format!("vm-{}{}", self.token("vm", base), suffix)
        })
    }

    /// ESX host name (an address used as a name is mapped like an address).
    pub fn host(&self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        if name.parse::<IpAddr>().is_ok() {
            return self.ip(name);
        }
        self.memo(2, name, || format!("esx-{}", self.token("host", &name.to_lowercase())))
    }

    /// DNS name reported by the guest: treated like a VM name.
    pub fn guest_hostname(&self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        self.memo(3, name, || format!("vm-{}", self.token("dns", &name.to_lowercase())))
    }

    /// One IPv4/IPv6 address (with optional /prefix or %zone); anything else is returned unchanged.
    pub fn ip(&self, s: &str) -> String {
        let t = s.trim();
        if t.is_empty() {
            return s.to_string();
        }
        self.memo(4, t, || {
            let (addr, rest) = match t.find(['/', '%']) {
                Some(i) => (&t[..i], &t[i..]),
                None => (t, ""),
            };
            match addr.parse::<IpAddr>() {
                Ok(IpAddr::V4(a)) => format!("{}{}", self.v4(a), rest),
                Ok(IpAddr::V6(a)) => format!("{}{}", self.v6(a), rest),
                Err(_) => t.to_string(),
            }
        })
    }

    /// A Supervisor address: an IP (optionally with :port, [v6]:port or a URL scheme)
    /// is mapped like any address; a DNS name becomes `sv-<12 hex>`. The port and
    /// scheme are kept.
    pub fn endpoint(&self, s: &str) -> String {
        let t = s.trim();
        if t.is_empty() {
            return s.to_string();
        }
        let (scheme, rest) = match t.find("://") {
            Some(i) => (&t[..i + 3], &t[i + 3..]),
            None => ("", t),
        };
        let (hostport, path) = match rest.find('/') {
            Some(i) if scheme.is_empty() && rest[i..].trim_start_matches('/').chars().all(|c| c.is_ascii_digit()) => (rest, ""),
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        if hostport.parse::<IpAddr>().is_ok() || hostport.contains('/') {
            return format!("{scheme}{}{path}", self.ip(hostport));
        }
        let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
            match h.find(']') {
                Some(i) => (&h[..i], &h[i + 1..]),
                None => (hostport, ""),
            }
        } else {
            match hostport.rfind(':') {
                Some(i) if hostport[i + 1..].chars().all(|c| c.is_ascii_digit()) => (&hostport[..i], &hostport[i..]),
                _ => (hostport, ""),
            }
        };
        let mapped = if host.parse::<IpAddr>().is_ok() {
            let m = self.ip(host);
            if hostport.starts_with('[') { format!("[{m}]") } else { m }
        } else {
            self.memo(5, host, || format!("sv-{}", self.token("supervisor", &host.to_lowercase())))
        };
        format!("{scheme}{mapped}{port}{path}")
    }

    /// A list of addresses as the layout writes them ("a, b" / "a,b" / "a b").
    #[allow(dead_code)]
    pub fn ip_list(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut tok = String::new();
        for c in s.chars() {
            if c == ',' || c == ' ' || c == ';' {
                if !tok.is_empty() {
                    out.push_str(&self.ip(&tok));
                    tok.clear();
                }
                out.push(c);
            } else {
                tok.push(c);
            }
        }
        if !tok.is_empty() {
            out.push_str(&self.ip(&tok));
        }
        out
    }

    /// Replace the real VM name inside a datastore path / file name.
    pub fn in_path(&self, path: &str, real: &str, pseudo: &str) -> String {
        if real.is_empty() || !path.contains(real) {
            return path.to_string();
        }
        let (base, _) = split_uuid_suffix(real);
        let (pbase, _) = split_uuid_suffix(pseudo);
        let mut p = path.replace(real, pseudo);
        if !base.is_empty() && base != real {
            p = p.replace(base, pbase);
        }
        p
    }

    fn bit(&self, block: [u8; 16]) -> u8 {
        let mut b = aes::Block::clone_from_slice(&block);
        self.aes.encrypt_block(&mut b);
        b[0] >> 7
    }

    fn cryptopan(&self, orig: &[u8]) -> Vec<u8> {
        let nbits = orig.len() * 8;
        let mut out = vec![0u8; orig.len()];
        for pos in 0..nbits {
            // First `pos` bits from the address, the rest from the pad.
            let mut input = self.pad;
            for i in 0..pos {
                let byte = i / 8;
                let mask = 0x80u8 >> (i % 8);
                if orig[byte] & mask != 0 {
                    input[byte] |= mask;
                } else {
                    input[byte] &= !mask;
                }
            }
            let f = self.bit(input);
            if f == 1 {
                out[pos / 8] |= 0x80u8 >> (pos % 8);
            }
        }
        out.iter().zip(orig).map(|(a, b)| a ^ b).collect()
    }

    fn v4(&self, a: Ipv4Addr) -> Ipv4Addr {
        let o = a.octets();
        if a.is_unspecified() || a.is_loopback() || a.is_link_local() || a.is_multicast() || a.is_broadcast() || o[0] == 0 {
            return a;
        }
        let m = self.cryptopan(&o);
        Ipv4Addr::new(m[0], m[1], m[2], m[3])
    }

    fn v6(&self, a: Ipv6Addr) -> Ipv6Addr {
        if a.is_unspecified() || a.is_loopback() || a.is_multicast() {
            return a;
        }
        let o = a.octets();
        if let Some(v4) = a.to_ipv4_mapped() {
            return self.v4(v4).to_ipv6_mapped();
        }
        let mut m = self.cryptopan(&o);
        if o[0] == 0xfe && (o[1] & 0xc0) == 0x80 {
            // Link-local: keep fe80::/64, hide the interface identifier.
            m[..8].copy_from_slice(&o[..8]);
        }
        let mut b = [0u8; 16];
        b.copy_from_slice(&m);
        Ipv6Addr::from(b)
    }

    /// (kind, original, pseudonym) for every value mapped so far.
    pub fn mapping(&self) -> Vec<(String, String, String)> {
        if !self.record {
            return Vec::new();
        }
        let c = self.cache.lock().unwrap();
        let mut v: Vec<(String, String, String)> = c
            .iter()
            .filter(|((_, k), v)| k != *v)
            .map(|((kind, k), v)| {
                let kind = match kind {
                    1 => "vm-name",
                    2 => "esx-host",
                    3 => "vm-dns-name",
                    5 => "supervisor-endpoint",
                    _ => "ip-address",
                };
                (kind.to_string(), k.clone(), v.clone())
            })
            .collect();
        v.sort();
        v
    }
}

fn split_uuid_suffix(name: &str) -> (&str, &str) {
    // "name (8-4-4-4-12)"
    if name.len() > 39 && name.ends_with(')') && name.is_char_boundary(name.len() - 39) {
        let i = name.len() - 39;
        let s = &name[i..];
        if s.starts_with(" (") {
            let u = &s[2..38];
            let ok = u.len() == 36
                && u.chars().enumerate().all(|(j, c)| if [8, 13, 18, 23].contains(&j) { c == '-' } else { c.is_ascii_hexdigit() });
            if ok {
                return (&name[..i], s);
            }
        }
    }
    (name, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_preserving() {
        let a = Anon::new(b"secret", false);
        let x = a.ip("10.1.2.3");
        let y = a.ip("10.1.2.99");
        let z = a.ip("10.1.3.3");
        let px: Vec<&str> = x.split('.').collect();
        let py: Vec<&str> = y.split('.').collect();
        let pz: Vec<&str> = z.split('.').collect();
        assert_eq!(px[..3], py[..3]);
        assert_eq!(px[..2], pz[..2]);
        assert_ne!(x, "10.1.2.3");
        assert_eq!(a.ip("169.254.1.1"), "169.254.1.1");
        assert_eq!(a.ip("10.1.2.3"), x);
        assert_eq!(a.ip("10.0.0.0/8").split('/').nth(1), Some("8"));
    }
    #[test]
    fn supervisor_endpoints() {
        let a = Anon::new(b"k", false);
        let ip = a.ip("192.168.10.20");
        assert_eq!(a.endpoint("192.168.10.20"), ip);
        assert_eq!(a.endpoint("192.168.10.20:6443"), format!("{ip}:6443"));
        assert_eq!(a.endpoint("https://192.168.10.20:443/"), format!("https://{ip}:443/"));
        let v6 = a.ip("fd00::5");
        assert_eq!(a.endpoint("[fd00::5]:443"), format!("[{v6}]:443"));
        let n = a.endpoint("wcp.corp.local");
        assert!(n.starts_with("sv-") && !n.contains("corp"));
        assert_eq!(a.endpoint("https://WCP.corp.local:6443"), format!("https://{n}:6443"));
        assert_eq!(a.endpoint(""), "");
    }
    #[test]
    fn names_stable_and_suffix_kept() {
        let a = Anon::new(b"k", false);
        let b = Anon::new(b"k", false);
        assert_eq!(a.vm("web01"), b.vm("web01"));
        assert_ne!(a.vm("web01"), a.vm("web02"));
        let v = a.vm("app (12345678-1234-1234-1234-123456789abc)");
        assert!(v.ends_with(" (12345678-1234-1234-1234-123456789abc)"));
        assert!(a.host("esx01.corp.local").starts_with("esx-"));
        assert_eq!(a.ip_list("10.0.0.1, fe80::1"), format!("{}, {}", a.ip("10.0.0.1"), a.ip("fe80::1")));
        assert!(a.ip("fe80::250:56ff:fe00:1").starts_with("fe80::"));
        // multi-byte names must not panic
        let _ = a.vm("Ünïcödé-VM-ñame-with-a-long-tail-to-exceed-39-bytes)");
        let _ = a.vm("サーバー01 (12345678-1234-1234-1234-123456789abc)");
    }
}
