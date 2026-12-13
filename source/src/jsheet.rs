//! Sheets built from JSON items (Cloud Director, VCF Operations).
//!
//! Each sheet is one closure that reads an item column by column through `R`; the same closure
//! run on `null` gives the headers, so headers and values cannot drift apart. Every sheet ends
//! with one fixed column naming the server the row comes from.

use crate::cell::Cell;
use crate::writer::SheetDef;
use serde_json::Value;

pub struct Built {
    pub name: &'static str,
    pub headers: Vec<String>,
    pub dates: Vec<bool>,
    pub rows: Vec<Vec<Cell>>,
}

impl Built {
    pub fn def(&self) -> SheetDef {
        SheetDef { name: self.name.to_string(), headers: self.headers.clone(), dates: self.dates.clone() }
    }
}

// ---------------------------------------------------------------- JSON access

/// Dotted path into a JSON value; a numeric segment indexes an array.
pub fn at<'v>(v: &'v Value, path: &str) -> Option<&'v Value> {
    let mut cur = v;
    for seg in path.split('.') {
        cur = match cur {
            Value::Object(m) => m.get(seg)?,
            Value::Array(a) => a.get(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    if cur.is_null() { None } else { Some(cur) }
}

/// Text of a value: strings, numbers, booleans; arrays of those (or of named objects) joined;
/// an object's `name`.
pub fn text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(a)) => a.iter().map(|x| text(Some(x))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        Some(Value::Object(o)) => o.get("name").map(|n| text(Some(n))).unwrap_or_default(),
    }
}

pub fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn int(v: Option<&Value>) -> Option<i64> {
    num(v).map(|f| f.round() as i64)
}

pub fn boolean(v: Option<&Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(*b),
        Value::String(s) => crate::util::truthy(s),
        Value::Number(n) => n.as_i64().map(|x| x != 0),
        _ => None,
    }
}

pub fn arr<'v>(v: &'v Value, path: &str) -> Vec<&'v Value> {
    match at(v, path) {
        Some(Value::Array(a)) => a.iter().collect(),
        _ => Vec::new(),
    }
}

pub fn join<F: Fn(&Value) -> String>(v: &Value, path: &str, f: F) -> String {
    arr(v, path).into_iter().map(f).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

pub fn first(v: &Value, paths: &[&str]) -> String {
    paths.iter().map(|p| text(at(v, p))).find(|s| !s.is_empty()).unwrap_or_default()
}

// ---------------------------------------------------------------- row builder

pub struct R<'a, C> {
    hdr: bool,
    heads: Vec<(String, bool)>,
    cells: Vec<Cell>,
    pub ctx: &'a C,
}

impl<'a, C> R<'a, C> {
    pub fn put(&mut self, h: &str, date: bool, c: Cell) {
        if self.hdr {
            self.heads.push((h.to_string(), date));
        } else {
            self.cells.push(c);
        }
    }
    /// Text at a path.
    pub fn s(&mut self, h: &str, v: &Value, path: &str) {
        let t = text(at(v, path));
        self.put(h, false, Cell::txt(Some(&t)));
    }
    /// Computed text.
    pub fn t(&mut self, h: &str, t: impl AsRef<str>) {
        self.put(h, false, Cell::txt(Some(t.as_ref())));
    }
    pub fn i(&mut self, h: &str, v: &Value, path: &str) {
        self.put(h, false, Cell::int(int(at(v, path))));
    }
    pub fn n(&mut self, h: &str, x: Option<i64>) {
        self.put(h, false, Cell::int(x));
    }
    pub fn f(&mut self, h: &str, x: Option<f64>) {
        self.put(h, false, x.map(|f| Cell::F((f * 10.0).round() / 10.0)).unwrap_or(Cell::E));
    }
    pub fn b(&mut self, h: &str, v: &Value, path: &str) {
        self.put(h, false, Cell::bool(boolean(at(v, path))));
    }
    pub fn bv(&mut self, h: &str, x: Option<bool>) {
        self.put(h, false, Cell::bool(x));
    }
    pub fn d(&mut self, h: &str, v: &Value, path: &str) {
        let s = text(at(v, path));
        self.put(h, true, Cell::date(crate::util::time(Some(s.as_str()))));
    }
    /// A date given as epoch milliseconds.
    pub fn ms(&mut self, h: &str, v: &Value, path: &str) {
        self.put(h, true, Cell::date(int(at(v, path)).and_then(crate::util::from_millis)));
    }
}

/// Runs `f` once for the headers and once per item; `tail` is the last column (header, value).
/// `sorted` sorts the rows by their first three columns; false keeps the order of `items`.
pub fn build<C, F: Fn(&mut R<C>, &Value)>(name: &'static str, items: &[Value], ctx: &C, sorted: bool, tail: (&str, &str), f: F) -> Built {
    let mut h = R { hdr: true, heads: Vec::new(), cells: Vec::new(), ctx };
    f(&mut h, &Value::Null);
    h.put(tail.0, false, Cell::E);
    let mut rows: Vec<Vec<Cell>> = items
        .iter()
        .map(|it| {
            let mut r = R { hdr: false, heads: Vec::new(), cells: Vec::new(), ctx };
            f(&mut r, it);
            r.cells.push(Cell::s(tail.1.to_string()));
            debug_assert_eq!(r.cells.len(), h.heads.len(), "{name}");
            r.cells
        })
        .collect();
    let key = |r: &Vec<Cell>| -> (String, String, String) {
        let t = |i: usize| r.get(i).map(|c| c.to_csv().to_lowercase()).unwrap_or_default();
        (t(0), t(1), t(2))
    };
    if sorted {
        rows.sort_by_key(key);
    }
    Built { name, headers: h.heads.iter().map(|x| x.0.clone()).collect(), dates: h.heads.iter().map(|x| x.1).collect(), rows }
}

/// Subject, issuer, not-before and not-after (epoch seconds) of the first certificate in `s`:
/// PEM text, or base64 DER.
pub fn cert_info(s: &str) -> Option<(String, String, i64, i64)> {
    use rustls::pki_types::pem::PemObject;
    let der: Vec<u8> = if s.contains("BEGIN CERTIFICATE") {
        rustls::pki_types::CertificateDer::from_pem_slice(s.as_bytes()).ok()?.as_ref().to_vec()
    } else {
        use base64::Engine;
        let b: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(b).ok()?
    };
    let (_, c) = x509_parser::parse_x509_certificate(&der).ok()?;
    Some((c.subject().to_string(), c.issuer().to_string(), c.validity().not_before.timestamp(), c.validity().not_after.timestamp()))
}
