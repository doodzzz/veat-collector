//! Small value conversions shared by the tab builders.

use anyhow::{bail, Result};
use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use std::sync::OnceLock;

/// The time zone timestamps are written in: the local time of this machine by default;
/// `--timezone` (or `--utc`) picks another zone without depending on the system's tz database.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Zone {
    Local,
    Utc,
    Named(chrono_tz::Tz),
}

static ZONE: OnceLock<Zone> = OnceLock::new();

pub fn set_zone(z: Zone) {
    let _ = ZONE.set(z);
}

fn zone() -> Zone {
    *ZONE.get().unwrap_or(&Zone::Local)
}

/// "local", "UTC" or an IANA name such as "Asia/Riyadh" (case-insensitive).
pub fn parse_zone(s: &str) -> Result<Zone> {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("local") {
        return Ok(Zone::Local);
    }
    if t.eq_ignore_ascii_case("utc") || t.eq_ignore_ascii_case("z") {
        return Ok(Zone::Utc);
    }
    if let Ok(z) = t.parse::<chrono_tz::Tz>() {
        return Ok(Zone::Named(z));
    }
    if let Some(z) = chrono_tz::TZ_VARIANTS.iter().find(|z| z.name().eq_ignore_ascii_case(t)) {
        return Ok(Zone::Named(*z));
    }
    bail!("unknown time zone '{t}': use local, UTC or an IANA name such as Asia/Riyadh")
}

pub fn zone_label() -> String {
    match zone() {
        Zone::Local => format!("local ({})", Local::now().format("%:z")),
        Zone::Utc => "UTC".into(),
        Zone::Named(z) => z.name().to_string(),
    }
}

fn in_zone(dt: DateTime<Utc>) -> DateTime<FixedOffset> {
    match zone() {
        Zone::Local => dt.with_timezone(&Local).fixed_offset(),
        Zone::Utc => dt.fixed_offset(),
        Zone::Named(z) => {
            let off = z.offset_from_utc_datetime(&dt.naive_utc()).fix();
            dt.with_timezone(&off)
        }
    }
}

/// Current time in the selected zone, whole seconds.
pub fn now_fixed() -> DateTime<FixedOffset> {
    let n = in_zone(Utc::now());
    n.with_nanosecond(0).unwrap_or(n)
}

pub fn time(s: Option<&str>) -> Option<NaiveDateTime> {
    let s = s?.trim();
    if s.is_empty() {
        return None;
    }
    let dt = DateTime::parse_from_rfc3339(s)
        .ok()
        .or_else(|| DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f%z").ok())
        .map(|d| d.with_timezone(&Utc))
        .or_else(|| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|n| n.and_utc()))?;
    // Truncate to whole seconds, as the layout shows them.
    let dt = DateTime::<Utc>::from_timestamp(dt.timestamp(), 0)?;
    // vSphere reports unset times as 0001-01-01 or 1970-01-01; Excel cannot hold dates before 1900.
    if dt.year() < 1971 {
        return None;
    }
    Some(in_zone(dt).naive_local())
}

/// A time given as epoch milliseconds, in the selected zone, whole seconds (None for 0 or
/// anything before 1971).
pub fn from_millis(ms: i64) -> Option<NaiveDateTime> {
    let dt = DateTime::<Utc>::from_timestamp(ms.div_euclid(1000), 0)?;
    if dt.year() < 1971 {
        return None;
    }
    Some(in_zone(dt).naive_local())
}

pub fn now_local() -> NaiveDateTime {
    now_fixed().naive_local()
}

pub const MIB: f64 = 1_048_576.0;

/// Bytes to whole MiB (the layout uses integer MiB).
pub fn mib(bytes: Option<i64>) -> Option<i64> {
    bytes.map(|b| (b as f64 / MIB).round() as i64)
}

pub fn kib_to_mib(kib: Option<i64>) -> Option<i64> {
    kib.map(|k| (k as f64 / 1024.0).round() as i64)
}

pub fn pct(part: f64, whole: f64) -> Option<i64> {
    if whole <= 0.0 {
        None
    } else {
        Some((part * 100.0 / whole).round() as i64)
    }
}

/// "vmx-19" -> 19
pub fn hw_version(v: Option<&str>) -> Option<i64> {
    let v = v?;
    v.trim_start_matches("vmx-").parse().ok()
}

pub fn truthy(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zones_parse() {
        assert_eq!(parse_zone("local").unwrap(), Zone::Local);
        assert_eq!(parse_zone("utc").unwrap(), Zone::Utc);
        assert_eq!(parse_zone("asia/riyadh").unwrap(), Zone::Named(chrono_tz::Asia::Riyadh));
        assert!(parse_zone("Mars/Olympus").is_err());
    }
}
