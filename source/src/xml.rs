//! Minimal XML DOM for vSphere SOAP responses.
//!
//! Responses are parsed into a small tree of `Node`s with namespace prefixes
//! stripped. `xsi:type` is kept (vSphere uses it for polymorphic values such
//! as devices and backings) and so is the plain `type` attribute carried by
//! managed object references.

use anyhow::{anyhow, Result};
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Default, Clone)]
pub struct Node {
    pub name: String,
    /// `xsi:type` without its namespace prefix (e.g. "VirtualDisk", "string").
    pub xtype: Option<String>,
    /// Plain `type` attribute (managed object references).
    pub mtype: Option<String>,
    pub text: String,
    pub children: Vec<Node>,
}

fn local(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    match s.rfind(':') {
        Some(i) => s[i + 1..].to_string(),
        None => s.into_owned(),
    }
}

pub fn parse(bytes: &[u8]) -> Result<Node> {
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(false);
    let mut stack: Vec<Node> = vec![Node { name: "#document".into(), ..Default::default() }];
    let mut buf = Vec::with_capacity(4096);
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let mut n = Node { name: local(e.name().as_ref()), ..Default::default() };
                read_attrs(&e, &mut n)?;
                stack.push(n);
            }
            Ok(Event::Empty(e)) => {
                let mut n = Node { name: local(e.name().as_ref()), ..Default::default() };
                read_attrs(&e, &mut n)?;
                stack.last_mut().unwrap().children.push(n);
            }
            Ok(Event::End(_)) => {
                let n = stack.pop().ok_or_else(|| anyhow!("unbalanced XML"))?;
                match stack.last_mut() {
                    Some(p) => p.children.push(n),
                    None => return Err(anyhow!("unbalanced XML")),
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.decode().map_err(|e| anyhow!("XML text decode: {e}"))?;
                stack.last_mut().unwrap().text.push_str(&s);
            }
            Ok(Event::GeneralRef(r)) => {
                // Entity and character references (&amp; &#10; ...).
                let name = String::from_utf8_lossy(r.as_ref()).to_string();
                let s = match name.as_str() {
                    "amp" => "&".to_string(),
                    "lt" => "<".to_string(),
                    "gt" => ">".to_string(),
                    "quot" => "\"".to_string(),
                    "apos" => "'".to_string(),
                    n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                        .map(|c| c.to_string())
                        .unwrap_or_default(),
                    n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default(),
                    _ => String::new(),
                };
                stack.last_mut().unwrap().text.push_str(&s);
            }
            Ok(Event::CData(t)) => {
                stack.last_mut().unwrap().text.push_str(&String::from_utf8_lossy(&t));
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(anyhow!("XML parse error at byte {}: {e}", reader.buffer_position())),
        }
        buf.clear();
    }
    let mut doc = stack.pop().ok_or_else(|| anyhow!("empty XML"))?;
    if !stack.is_empty() {
        return Err(anyhow!("truncated XML response"));
    }
    if doc.children.len() == 1 {
        Ok(doc.children.pop().unwrap())
    } else {
        Ok(doc)
    }
}

fn read_attrs(e: &quick_xml::events::BytesStart, n: &mut Node) -> Result<()> {
    for a in e.attributes().with_checks(false).flatten() {
        let key = String::from_utf8_lossy(a.key.as_ref()).to_string();
        let rawv = String::from_utf8_lossy(&a.value).to_string();
        let val = quick_xml::escape::unescape(&rawv).map(|v| v.to_string()).unwrap_or(rawv);
        if key == "type" {
            n.mtype = Some(val);
        } else if key.ends_with(":type") {
            let v = match val.rfind(':') {
                Some(i) => val[i + 1..].to_string(),
                None => val,
            };
            n.xtype = Some(v);
        }
    }
    Ok(())
}

impl Node {
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
    /// Dotted path lookup: "summary.config.numCpu".
    pub fn at(&self, path: &str) -> Option<&Node> {
        let mut cur = self;
        for part in path.split('.') {
            cur = cur.child(part)?;
        }
        Some(cur)
    }
    /// All nodes matching the last segment of a dotted path (arrays repeat the element).
    pub fn at_all<'a>(&'a self, path: &str) -> Vec<&'a Node> {
        let parts: Vec<&str> = path.split('.').collect();
        let mut cur: Vec<&Node> = vec![self];
        for p in parts {
            let mut next = Vec::new();
            for n in cur {
                next.extend(n.children.iter().filter(|c| c.name == p));
            }
            cur = next;
        }
        cur
    }
    pub fn s(&self, path: &str) -> Option<&str> {
        self.at(path).map(|n| n.text.as_str())
    }
    pub fn string(&self, path: &str) -> Option<String> {
        self.s(path).map(|s| s.to_string())
    }
    pub fn i(&self, path: &str) -> Option<i64> {
        self.s(path).and_then(|s| s.trim().parse::<i64>().ok())
    }
    pub fn b(&self, path: &str) -> Option<bool> {
        self.s(path).and_then(|s| match s.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        })
    }
    pub fn ty(&self) -> &str {
        self.xtype.as_deref().unwrap_or("")
    }
    pub fn int(&self) -> Option<i64> {
        self.text.trim().parse().ok()
    }
    pub fn boolean(&self) -> Option<bool> {
        match self.text.trim() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c => o.push(c),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_types_and_entities() {
        let x = br#"<a xmlns:xsi="x"><b xsi:type="xsd:string">x &amp; y &#10;z</b><obj type="VirtualMachine">vm-1</obj><c/></a>"#;
        let n = parse(x).unwrap();
        assert_eq!(n.name, "a");
        assert_eq!(n.child("b").unwrap().text, "x & y \nz");
        assert_eq!(n.child("b").unwrap().ty(), "string");
        assert_eq!(n.child("obj").unwrap().mtype.as_deref(), Some("VirtualMachine"));
        assert!(n.child("c").is_some());
    }
}
