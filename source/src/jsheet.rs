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
    /// Column kinds for the layout: 's' text, 'i' integer, 'f' decimal, 'b' boolean, 'd' date.
    pub kinds: Vec<char>,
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
    heads: Vec<(String, bool, char)>,
    cells: Vec<Cell>,
    pub ctx: &'a C,
}

impl<'a, C> R<'a, C> {
    pub fn put(&mut self, h: &str, date: bool, c: Cell) {
        self.put_k(h, if date { 'd' } else { 's' }, c);
    }
    fn put_k(&mut self, h: &str, kind: char, c: Cell) {
        if self.hdr {
            self.heads.push((h.to_string(), kind == 'd', kind));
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
        self.put_k(h, 'i', Cell::int(int(at(v, path))));
    }
    pub fn n(&mut self, h: &str, x: Option<i64>) {
        self.put_k(h, 'i', Cell::int(x));
    }
    pub fn f(&mut self, h: &str, x: Option<f64>) {
        self.put_k(h, 'f', x.map(|f| Cell::F((f * 10.0).round() / 10.0)).unwrap_or(Cell::E));
    }
    pub fn b(&mut self, h: &str, v: &Value, path: &str) {
        self.put_k(h, 'b', Cell::bool(boolean(at(v, path))));
    }
    pub fn bv(&mut self, h: &str, x: Option<bool>) {
        self.put_k(h, 'b', Cell::bool(x));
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
    Built { name, headers: h.heads.iter().map(|x| x.0.clone()).collect(), dates: h.heads.iter().map(|x| x.1).collect(), kinds: h.heads.iter().map(|x| x.2).collect(), rows }
}

/// Subject, issuer, not-before and not-after (epoch seconds) of the first certificate in `s`:
/// PEM text, or base64 DER.
/// DER certificates in a text: PEM (also PEM folded onto one line with spaces, as VCF Operations
/// hands it over), or bare base64 DER.
pub fn cert_ders(s: &str) -> Vec<Vec<u8>> {
    use base64::Engine;
    let b64 = |t: &str| base64::engine::general_purpose::STANDARD.decode(t.chars().filter(|c| !c.is_whitespace()).collect::<String>()).ok();
    if !s.contains("BEGIN CERTIFICATE") {
        return b64(s).into_iter().collect();
    }
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("-----BEGIN CERTIFICATE-----") {
        let body = &rest[i + "-----BEGIN CERTIFICATE-----".len()..];
        let Some(j) = body.find("-----END CERTIFICATE-----") else { break };
        if let Some(d) = b64(&body[..j]) {
            out.push(d);
        }
        rest = &body[j + "-----END CERTIFICATE-----".len()..];
    }
    out
}

pub fn cert_info(s: &str) -> Option<(String, String, i64, i64)> {
    let der = cert_ders(s).into_iter().next()?;
    let (_, c) = x509_parser::parse_x509_certificate(&der).ok()?;
    Some((c.subject().to_string(), c.issuer().to_string(), c.validity().not_before.timestamp(), c.validity().not_after.timestamp()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBkDCCATWgAwIBAgIUZG95lUmS7v/9SsdCQKrNNbjcNAwwCgYIKoZIzj0EAwIw\nHTEbMBkGA1UEAwwSdGVzdC5leGFtcGxlLmxvY2FsMB4XDTI2MTIxMzEzMTcwM1oX\nDTM2MTIxMDEzMTcwM1owHTEbMBkGA1UEAwwSdGVzdC5leGFtcGxlLmxvY2FsMFkw\nEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE/iQTbpSfDhiuNdEE9RQNdeEAIVgjP6vM\nJSjnyqU7vwtsJCAitvrsUHTCwjMf4YUO7xyUdbS+Z/PqPOLEdYxDKqNTMFEwHQYD\nVR0OBBYEFB9WhtGga2BcG+u37PsKYoj0HjlFMB8GA1UdIwQYMBaAFB9WhtGga2Bc\nG+u37PsKYoj0HjlFMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSQAwRgIh\nAOLmPztFXQGMKbY42fRtHxUXAvvNHWym8ntlxCJcOTCjAiEAxYRXmDdP+P30z0iL\n7zLUqv/3nWuPOWHj2p7KDk9P61A=\n-----END CERTIFICATE-----";

    #[test]
    fn pem_forms() {
        let one_line = PEM.replace('\n', " ");
        let bare: String = PEM.lines().filter(|l| !l.starts_with("-----")).collect();
        let two = format!("{PEM}\n{PEM}");
        for (s, n) in [(PEM.to_string(), 1), (one_line, 1), (bare, 1), (two, 2), ("not a certificate".to_string(), 0)] {
            assert_eq!(cert_ders(&s).len(), n, "{s}");
        }
        let (subject, _, nb, na) = cert_info(&PEM.replace('\n', " ")).expect("one-line PEM");
        assert!(subject.contains("test.example.local") && na > nb);
    }
}
