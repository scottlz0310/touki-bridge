//! 様式 XML を編集するための小さな木構造。
//! 名前空間の接頭辞（`rdf:RDF` など）を書かれたまま保つ必要があるため、自前で持つ。

use quick_xml::XmlVersion;
use quick_xml::escape::{escape, resolve_xml_entity};
use quick_xml::events::{BytesStart, Event};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String),
    Pi(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub prolog: Vec<Node>,
    pub root: Element,
}

impl Element {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Element> {
        self.children.iter_mut().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            _ => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    pub fn is_leaf(&self) -> bool {
        self.elements().next().is_none()
    }

    /// 直下の文字列。
    pub fn text(&self) -> String {
        self.children
            .iter()
            .filter_map(|n| match n {
                Node::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn set_text(&mut self, value: &str) {
        self.children.clear();
        if !value.is_empty() {
            self.children.push(Node::Text(value.to_owned()));
        }
    }

    /// 子孫から最初に見つかった要素。
    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(|e| {
            if e.name == name {
                Some(e)
            } else {
                e.find(name)
            }
        })
    }

    pub fn find_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.elements_mut().find_map(|e| {
            if e.name == name {
                Some(e)
            } else {
                e.find_mut(name)
            }
        })
    }
}

impl Document {
    pub fn parse(source: &str) -> Result<Self> {
        let mut reader = quick_xml::Reader::from_str(source.trim_start_matches('\u{feff}'));
        let mut prolog = Vec::new();
        let mut stack: Vec<Element> = Vec::new();
        let mut root = None;
        let bad = |e: &dyn std::fmt::Display| Error::msg(format!("XML を読めません: {e}"));
        loop {
            match reader.read_event().map_err(|e| bad(&e))? {
                Event::Start(tag) => stack.push(start(&tag)?),
                Event::Empty(tag) => close(start(&tag)?, &mut stack, &mut root),
                Event::End(_) => {
                    let done = stack
                        .pop()
                        .ok_or_else(|| Error::msg("XML の終了タグが余っています"))?;
                    close(done, &mut stack, &mut root);
                }
                Event::Text(t) => push_text(&mut stack, &t.xml10_content()),
                Event::CData(t) => push_text(&mut stack, &t.xml10_content()),
                Event::GeneralRef(r) => {
                    let text = match r.resolve_char_ref().map_err(|e| bad(&e))? {
                        Some(c) => c.to_string(),
                        None => {
                            let name = r.xml10_content();
                            resolve_xml_entity(&name)
                                .ok_or_else(|| {
                                    Error::msg(format!("XML に未知の参照 &{name}; があります"))
                                })?
                                .to_owned()
                        }
                    };
                    push_text(&mut stack, &text);
                }
                Event::PI(pi) if stack.is_empty() && root.is_none() => {
                    prolog.push(Node::Pi(pi.as_ref().to_owned()));
                }
                Event::Eof => break,
                Event::PI(_) | Event::Comment(_) | Event::Decl(_) | Event::DocType(_) => {}
            }
        }
        if !stack.is_empty() {
            return Err(Error::msg("XML が途中で終わっています"));
        }
        let root = root.ok_or_else(|| Error::msg("XML に中身がありません"))?;
        Ok(Self { prolog, root })
    }

    pub fn to_xml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n");
        for node in &self.prolog {
            if let Node::Pi(text) = node {
                out.push_str(&format!("<?{text}?>\r\n"));
            }
        }
        write_element(&self.root, 0, &mut out);
        out
    }
}

fn start(tag: &BytesStart) -> Result<Element> {
    let mut element = Element::new(tag.name().as_ref());
    for attr in tag.attributes() {
        let attr = attr.map_err(|e| Error::msg(format!("XML の属性を読めません: {e}")))?;
        let value = attr
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|e| Error::msg(format!("XML の属性を読めません: {e}")))?;
        element
            .attrs
            .push((attr.key.as_ref().to_owned(), value.into_owned()));
    }
    Ok(element)
}

fn push_text(stack: &mut [Element], text: &str) {
    let Some(top) = stack.last_mut() else { return };
    if let Some(Node::Text(existing)) = top.children.last_mut() {
        existing.push_str(text);
    } else {
        top.children.push(Node::Text(text.to_owned()));
    }
}

/// 字下げのための空白だけの文字列は捨てる。全角空白は値として意味があるので残す。
fn close(mut element: Element, stack: &mut [Element], root: &mut Option<Element>) {
    element.children.retain(|n| match n {
        Node::Text(t) => !t.trim_matches(|c: char| c.is_ascii_whitespace()).is_empty(),
        _ => true,
    });
    match stack.last_mut() {
        Some(parent) => parent.children.push(Node::Element(element)),
        None => *root = Some(element),
    }
}

fn write_element(element: &Element, depth: usize, out: &mut String) {
    let indent = "\t".repeat(depth);
    out.push_str(&indent);
    out.push('<');
    out.push_str(&element.name);
    for (key, value) in &element.attrs {
        out.push_str(&format!(" {key}=\"{}\"", escape(value.as_str())));
    }
    if element.children.is_empty() {
        out.push_str(" />\r\n");
        return;
    }
    out.push('>');
    if element.is_leaf() {
        out.push_str(&escape(element.text().as_str()));
    } else {
        out.push_str("\r\n");
        for child in element.elements() {
            write_element(child, depth + 1, out);
        }
        out.push_str(&indent);
    }
    out.push_str(&format!("</{}>\r\n", element.name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 接頭辞と全角空白と参照を保って往復できる() {
        let source = "<?xml version=\"1.0\"?><?xml-stylesheet type=\"text/xsl\" href=\"a.xsl\"?>\
            <rdf:RDF xmlns:rdf=\"http://x\"><甲>\u{3000}</甲><乙>\n\t</乙><丙>A&amp;B&#x3042;</丙></rdf:RDF>";
        let doc = Document::parse(source).unwrap();
        assert_eq!(doc.root.name, "rdf:RDF");
        assert_eq!(doc.root.child("甲").unwrap().text(), "\u{3000}");
        assert_eq!(doc.root.child("乙").unwrap().text(), "");
        assert_eq!(doc.root.child("丙").unwrap().text(), "A&Bあ");
        assert_eq!(Document::parse(&doc.to_xml()).unwrap(), doc);
        assert!(doc.to_xml().contains("href=\"a.xsl\""));
    }

    #[test]
    fn 壊れた_xml_はエラーになる() {
        for source in ["", "<a>", "<a></b>", "<a>&unknown;</a>"] {
            assert!(Document::parse(source).is_err(), "{source}");
        }
    }
}
