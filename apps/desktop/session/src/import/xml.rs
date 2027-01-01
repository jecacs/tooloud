//! Bounded MusicXML 4.0 partwise reader. Unsupported semantic content is diagnosed.

use std::fmt;

use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};

use super::{DEPTH_LIMIT, ELEMENT_LIMIT, EXPANSION_LIMIT, Issue};

mod score;
pub(super) use score::score;

#[derive(Clone, Copy)]
pub(super) enum MinorModePolicy {
    RequireReview,
    DiscloseEach,
    DiscloseFirst,
}

const FIELD_LIMIT: usize = 4096;
const XML_SPACE: [char; 4] = [' ', '\t', '\r', '\n'];
const NORMALIZED_ATTRIBUTE: u8 = 1;
const MARKED_TEXT: u8 = 2;
const SCALAR_SPAN: u8 = 4;
const NON_VERBATIM: u8 = 8;

pub struct Node {
    pub name: String,
    pub children: Vec<Node>,
    attributes: Vec<(String, String)>,
    text: String,
    provenance: u8,
}

impl fmt::Debug for Node {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Node")
            .field("name", &self.name)
            .field("child_count", &self.children.len())
            .finish_non_exhaustive()
    }
}

impl Node {
    pub(super) fn has_attributes(&self) -> bool {
        !self.attributes.is_empty()
    }

    pub(super) fn has_only_attribute(&self, name: &str) -> bool {
        matches!(self.attributes.as_slice(), [(key, _)] if key == name)
    }

    pub(super) fn has_exact_attributes(&self, names: &[&str]) -> bool {
        self.attributes.len() == names.len()
            && self
                .attributes
                .iter()
                .all(|(name, _)| names.contains(&name.as_str()))
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn attributes_with_local_name<'a>(
        &'a self,
        local_name: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.attributes.iter().filter_map(move |(name, value)| {
            (!name.starts_with("xmlns:") && name.rsplit(':').next() == Some(local_name))
                .then_some(value.as_str())
        })
    }

    pub(super) fn has_qualified_attribute(&self, local_name: &str) -> bool {
        self.attributes.iter().any(|(name, _)| {
            !name.starts_with("xmlns:")
                && name
                    .rsplit_once(':')
                    .is_some_and(|(_, local)| local == local_name)
        })
    }

    /// Whether a normalized attribute differs from its original XML token.
    pub(super) fn has_normalized_attribute(&self) -> bool {
        self.provenance & NORMALIZED_ATTRIBUTE != 0
    }

    /// Whether direct markup contributed to or interrupted this node's text.
    pub(super) fn has_marked_text(&self) -> bool {
        self.provenance & MARKED_TEXT != 0
    }

    /// Exactly one unchanged character-data or CDATA span in a direct leaf.
    pub(super) fn verbatim_scalar(&self) -> Option<&str> {
        (self.children.is_empty()
            && self.attributes.is_empty()
            && self.provenance & (SCALAR_SPAN | NON_VERBATIM) == SCALAR_SPAN)
            .then_some(self.text.as_str())
    }

    pub fn text(&self) -> &str {
        self.text.trim_matches(XML_SPACE)
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    /// The supported XML dialects use unqualified element names. Inspect the
    /// bounded tree before interpreting names in any of these dialects.
    pub(super) fn has_default_namespace(&self) -> bool {
        self.attribute("xmlns")
            .is_some_and(|namespace| !namespace.is_empty())
            || self.children.iter().any(Self::has_default_namespace)
    }

    fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

fn malformed(message: impl Into<String>) -> Issue {
    Issue::new("malformedXml", message)
}

fn xml_chars(text: &str) -> bool {
    text.chars().all(|ch| matches!(ch, '\t' | '\r' | '\n' | ' '..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}'))
}

fn xml_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().enumerate().all(|(index, ch)| {
            ch.is_ascii_alphabetic()
                || matches!(ch, b'_' | b':')
                || index > 0 && (ch.is_ascii_digit() || matches!(ch, b'.' | b'-'))
        })
}

fn node(start: &BytesStart<'_>) -> Result<Node, Issue> {
    let name = start.name();
    let name = name.as_ref();
    if !xml_name(name) {
        return Err(malformed("The XML element name is invalid or unsupported."));
    }
    let mut attributes = Vec::new();
    let mut provenance = 0;
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|error| malformed(error.to_string()))?;
        let key = attribute.key.as_ref();
        if !xml_name(key) || attributes.len() == 32 || attribute.value.len() > FIELD_LIMIT {
            return Err(Issue::new(
                "xmlFieldLimit",
                "An XML tag has too many attributes or an invalid field.",
            ));
        }
        if attribute.value.contains('<') {
            return Err(malformed("An XML attribute contains a raw less-than sign."));
        }
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|error| malformed(error.to_string()))?;
        if !xml_chars(&value) {
            return Err(malformed(
                "An XML attribute contains a forbidden character.",
            ));
        }
        if value.as_bytes() != attribute.value.as_bytes() {
            provenance |= NORMALIZED_ATTRIBUTE;
        }
        attributes.push((key.to_owned(), value.into_owned()));
    }
    Ok(Node {
        name: name.to_owned(),
        children: Vec::new(),
        attributes,
        text: String::new(),
        provenance,
    })
}

fn attach(stack: &mut [Node], root: &mut Option<Node>, node: Node) -> Result<(), Issue> {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else if root.replace(node).is_some() {
        return Err(malformed(
            "An XML document must have exactly one root element.",
        ));
    }
    Ok(())
}

fn append_text(stack: &mut [Node], text: &str) -> Result<(), Issue> {
    if !xml_chars(text) {
        return Err(malformed("XML contains a forbidden character."));
    }
    if let Some(parent) = stack.last_mut() {
        if parent.text.is_empty() && text.trim_matches(XML_SPACE).is_empty() {
            return Ok(());
        }
        if parent.text.len() + text.len() > FIELD_LIMIT {
            return Err(Issue::new(
                "xmlFieldLimit",
                "XML element text exceeds 4096 bytes.",
            ));
        }
        parent.text.push_str(text);
    } else if !text.trim_matches(XML_SPACE).is_empty() {
        return Err(malformed("Content outside the XML root is not allowed."));
    }
    Ok(())
}

fn record_scalar_span(stack: &mut [Node], unchanged: bool) {
    if let Some(node) = stack.last_mut() {
        if !unchanged || node.provenance & SCALAR_SPAN != 0 {
            node.provenance |= NON_VERBATIM;
        }
        node.provenance |= SCALAR_SPAN;
    }
}

fn mark_text(stack: &mut [Node], interrupt: bool) {
    if let Some(node) = stack.last_mut() {
        node.provenance |= MARKED_TEXT;
        if interrupt {
            node.provenance |= NON_VERBATIM;
        }
    }
}

/// The XML reader never resolves a URI or loads a DTD. Only predefined and
/// numeric character references are interpreted.
pub fn read_tree(bytes: &[u8]) -> Result<Node, Issue> {
    if bytes.len() > EXPANSION_LIMIT {
        return Err(Issue::new(
            "xmlByteLimit",
            "Expanded XML may contain at most 32 MiB.",
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| malformed("Only UTF-8 XML is supported."))?;
    if !xml_chars(text) {
        return Err(malformed("XML contains a forbidden character."));
    }
    let mut reader = Reader::from_str(text);
    reader.config_mut().enable_all_checks(true);
    let mut stack = Vec::new();
    let mut root = None;
    let mut elements = 0;
    let mut first = true;
    loop {
        let token = reader
            .read_event()
            .map_err(|error| malformed(error.to_string()))?;
        match token {
            Event::Start(ref start) | Event::Empty(ref start) => {
                elements += 1;
                if elements > ELEMENT_LIMIT || stack.len() >= DEPTH_LIMIT {
                    return Err(Issue::new(
                        "xmlStructureLimit",
                        "XML exceeds 64 levels or 250,000 elements.",
                    ));
                }
                let item = node(start)?;
                if matches!(token, Event::Empty(_)) {
                    attach(&mut stack, &mut root, item)?;
                } else {
                    stack.push(item);
                }
            }
            Event::End(_) => {
                let item = stack
                    .pop()
                    .ok_or_else(|| malformed("Unexpected closing XML tag."))?;
                attach(&mut stack, &mut root, item)?;
            }
            Event::Text(text) => {
                let value = text.xml10_content();
                record_scalar_span(&mut stack, value.as_ref() == text.as_ref());
                if value.contains("]]>") {
                    return Err(malformed(
                        "The CDATA closing sequence cannot appear in plain XML text.",
                    ));
                }
                append_text(&mut stack, &value)?;
            }
            Event::CData(text) if !stack.is_empty() => {
                let value = text.xml10_content();
                record_scalar_span(&mut stack, value.as_ref() == text.as_ref());
                mark_text(&mut stack, false);
                append_text(&mut stack, &value)?
            }
            Event::GeneralRef(reference) if !stack.is_empty() => {
                mark_text(&mut stack, true);
                let value = match reference.as_ref() {
                    "lt" => '<',
                    "gt" => '>',
                    "amp" => '&',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => reference
                        .resolve_char_ref()
                        .map_err(|error| malformed(error.to_string()))?
                        .ok_or_else(|| {
                            Issue::new(
                                "xmlReference",
                                "Named XML entities are not available in score files.",
                            )
                        })?,
                };
                append_text(&mut stack, value.encode_utf8(&mut [0; 4]))?;
            }
            Event::Decl(declaration) if first => {
                let version = declaration
                    .version()
                    .map_err(|error| malformed(error.to_string()))?;
                let encoding = declaration
                    .encoding()
                    .transpose()
                    .map_err(|error| malformed(error.to_string()))?;
                if version != "1.0"
                    || encoding.is_some_and(|value| !value.eq_ignore_ascii_case("UTF-8"))
                {
                    return Err(malformed("Only XML 1.0 with UTF-8 encoding is supported."));
                }
            }
            Event::Comment(_) => mark_text(&mut stack, true),
            Event::Eof if stack.is_empty() => {
                return root.ok_or_else(|| malformed("The XML document is empty."));
            }
            Event::DocType(_) | Event::PI(_) => {
                return Err(Issue::new(
                    "xmlExternalContent",
                    "DTD and processing instructions are outside the import profile.",
                ));
            }
            _ => return Err(malformed("Unexpected or incomplete XML content.")),
        }
        first = false;
    }
}
