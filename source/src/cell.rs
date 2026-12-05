//! Typed worksheet cells (numbers, booleans and dates stay native in xlsx).

use chrono::NaiveDateTime;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    E,
    S(String),
    I(i64),
    F(f64),
    B(bool),
    D(NaiveDateTime),
}

impl Cell {
    pub fn s(v: impl Into<String>) -> Cell {
        Cell::S(v.into())
    }
    /// Empty string becomes an empty cell.
    pub fn txt(v: Option<&str>) -> Cell {
        match v {
            Some(s) if !s.is_empty() => Cell::S(s.to_string()),
            _ => Cell::E,
        }
    }
    pub fn int(v: Option<i64>) -> Cell {
        v.map(Cell::I).unwrap_or(Cell::E)
    }
    pub fn bool(v: Option<bool>) -> Cell {
        v.map(Cell::B).unwrap_or(Cell::E)
    }
    pub fn date(v: Option<NaiveDateTime>) -> Cell {
        v.map(Cell::D).unwrap_or(Cell::E)
    }

    /// Text form used by the CSV export (.NET conventions: True/False, yyyy/MM/dd).
    pub fn to_csv(&self) -> String {
        match self {
            Cell::E => String::new(),
            Cell::S(s) => s.replace(['\r', '\n'], " "),
            Cell::I(i) => i.to_string(),
            Cell::F(f) => fmt_float(*f),
            Cell::B(b) => if *b { "True" } else { "False" }.to_string(),
            Cell::D(d) => d.format("%Y/%m/%d %H:%M:%S").to_string(),
        }
    }
    pub fn display_len(&self) -> usize {
        match self {
            Cell::E => 0,
            Cell::S(s) => s.chars().count(),
            Cell::D(_) => 19,
            other => other.to_csv().len(),
        }
    }
}

pub fn fmt_float(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        let s = format!("{f}");
        s
    }
}

impl From<String> for Cell {
    fn from(s: String) -> Cell {
        if s.is_empty() { Cell::E } else { Cell::S(s) }
    }
}
impl From<&str> for Cell {
    fn from(s: &str) -> Cell {
        if s.is_empty() { Cell::E } else { Cell::S(s.to_string()) }
    }
}
impl From<Option<String>> for Cell {
    fn from(s: Option<String>) -> Cell {
        match s {
            Some(s) if !s.is_empty() => Cell::S(s),
            _ => Cell::E,
        }
    }
}
impl From<i64> for Cell {
    fn from(i: i64) -> Cell {
        Cell::I(i)
    }
}
impl From<bool> for Cell {
    fn from(b: bool) -> Cell {
        Cell::B(b)
    }
}
