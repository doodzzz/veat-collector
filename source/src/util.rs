//! Small value conversions shared by the tab builders.

use chrono::{DateTime, Datelike, Local, NaiveDateTime, Timelike, Utc};
use std::sync::OnceLock;

static UTC_MODE: OnceLock<bool> = OnceLock::new();

/// RVTools writes timestamps in the collector's local time; `--utc` writes UTC instead.
pub fn set_utc(on: bool) {
    let _ = UTC_MODE.set(on);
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
    // Truncate to whole seconds, as RVTools shows them.
    let dt = dt.with_timezone(&Utc);
    let secs = dt.timestamp();
    let dt = DateTime::<Utc>::from_timestamp(secs, 0)?;
    // vSphere reports unset times as 0001-01-01 or 1970-01-01; Excel cannot hold dates before 1900.
    if dt.year() < 1971 {
        return None;
    }
    if *UTC_MODE.get().unwrap_or(&false) {
        Some(dt.naive_utc())
    } else {
        Some(dt.with_timezone(&Local).naive_local())
    }
}

pub fn now_local() -> NaiveDateTime {
    let n = if *UTC_MODE.get().unwrap_or(&false) { Utc::now().naive_utc() } else { Local::now().naive_local() };
    n.with_nanosecond(0).unwrap_or(n)
}

pub const MIB: f64 = 1_048_576.0;

/// Bytes to whole MiB (RVTools writes integer MiB).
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
