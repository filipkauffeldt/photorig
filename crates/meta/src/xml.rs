use std::collections::HashMap;

use quick_xml::escape::partial_escape;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, Writer};

use crate::error::{MetaError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlAttribute {
    pub name: String,
    pub namespace: String,
    pub local: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlContent {
    Element(XmlElement),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmlElement {
    pub name: String,
    pub namespace: String,
    pub local: String,
    pub attributes: Vec<XmlAttribute>,
    pub content: Vec<XmlContent>,
}

impl XmlElement {
    pub fn qualified(namespace: &str, local: &str, prefix: &str) -> Self {
        XmlElement {
            name: format!("{prefix}:{local}"),
            namespace: namespace.to_owned(),
            local: local.to_owned(),
            attributes: Vec::new(),
            content: Vec::new(),
        }
    }

    pub fn with_attribute(mut self, name: &str, value: &str) -> Self {
        let (namespace, local) = split_qualified_name(name);
        self.attributes.push(XmlAttribute {
            name: name.to_owned(),
            namespace,
            local,
            value: value.to_owned(),
        });
        self
    }

    pub fn with_text(mut self, text: &str) -> Self {
        self.content.push(XmlContent::Text(text.to_owned()));
        self
    }

    pub fn without_indentation(&self) -> XmlElement {
        let has_child_elements = self
            .content
            .iter()
            .any(|item| matches!(item, XmlContent::Element(_)));
        let content = self
            .content
            .iter()
            .filter(|item| !(has_child_elements && is_blank_text(item)))
            .map(|item| match item {
                XmlContent::Element(child) => XmlContent::Element(child.without_indentation()),
                XmlContent::Text(text) => XmlContent::Text(text.clone()),
            })
            .collect();
        XmlElement {
            content,
            ..self.clone()
        }
    }

    pub fn with_child(mut self, child: XmlElement) -> Self {
        self.content.push(XmlContent::Element(child));
        self
    }

    pub fn child_elements(&self) -> impl Iterator<Item = &XmlElement> {
        self.content.iter().filter_map(|item| match item {
            XmlContent::Element(element) => Some(element),
            XmlContent::Text(_) => None,
        })
    }

    pub fn find(&self, namespace: &str, local: &str) -> Option<&XmlElement> {
        self.child_elements()
            .find(|element| element.namespace == namespace && element.local == local)
    }

    pub fn find_mut(&mut self, namespace: &str, local: &str) -> Option<&mut XmlElement> {
        self.child_elements_mut()
            .find(|element| element.namespace == namespace && element.local == local)
    }

    pub fn child_elements_mut(&mut self) -> impl Iterator<Item = &mut XmlElement> {
        self.content.iter_mut().filter_map(|item| match item {
            XmlContent::Element(element) => Some(element),
            XmlContent::Text(_) => None,
        })
    }

    pub fn direct_text(&self) -> String {
        let mut text = String::new();
        for item in &self.content {
            if let XmlContent::Text(chunk) = item {
                text.push_str(chunk);
            }
        }
        text
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|attribute| attribute.name == name)
            .map(|attribute| attribute.value.as_str())
    }

    pub fn set_attribute(&mut self, name: &str, value: &str) {
        if let Some(existing) = self.attributes.iter_mut().find(|a| a.name == name) {
            existing.value = value.to_owned();
        } else {
            let (namespace, local) = split_qualified_name(name);
            self.attributes.push(XmlAttribute {
                name: name.to_owned(),
                namespace,
                local: local.to_owned(),
                value: value.to_owned(),
            });
        }
    }

    pub fn remove_attribute(&mut self, name: &str) {
        self.attributes.retain(|attribute| attribute.name != name);
    }

    pub fn remove_children_where(&mut self, keep: impl Fn(&XmlElement) -> bool) {
        self.content.retain(|item| match item {
            XmlContent::Element(element) => keep(element),
            XmlContent::Text(_) => true,
        });
    }
}

const MAXIMUM_ELEMENT_DEPTH: usize = 256;

/// Parses only a document that writing out again would keep whole.
pub(crate) fn parse_document_keeping_everything(text: &str) -> Result<XmlElement> {
    reject_what_writing_out_would_lose(text.trim_start_matches('\u{feff}'))?;
    parse_document(text)
}

fn reject_what_writing_out_would_lose(text: &str) -> Result<()> {
    let lost = || MetaError::XmpParse("holds what would be lost in writing it".to_owned());
    let mut reader = Reader::from_str(text);
    let mut open_elements = 0_usize;
    let mut root_elements = 0_usize;
    loop {
        let event = reader
            .read_event()
            .map_err(|failure| MetaError::XmpParse(failure.to_string()))?;
        let is_outside_the_root = open_elements == 0;
        match event {
            Event::Start(start) => {
                reject_unreadable_attributes(&start).ok_or_else(lost)?;
                root_elements += usize::from(is_outside_the_root);
                open_elements += 1;
            }
            Event::Empty(start) => {
                reject_unreadable_attributes(&start).ok_or_else(lost)?;
                root_elements += usize::from(is_outside_the_root);
            }
            Event::End(_) => open_elements = open_elements.saturating_sub(1),
            Event::Text(chunk) => {
                let is_blank = chunk.iter().all(u8::is_ascii_whitespace);
                if is_outside_the_root && !is_blank {
                    return Err(lost());
                }
            }
            Event::GeneralRef(reference) => {
                let referenced = referenced_text(&reference)?;
                if is_outside_the_root || referenced.starts_with('&') && referenced.len() > 1 {
                    return Err(lost());
                }
            }
            Event::CData(_) if is_outside_the_root => return Err(lost()),
            Event::DocType(_) => return Err(lost()),
            Event::CData(_) | Event::Decl(_) | Event::PI(_) | Event::Comment(_) => {}
            Event::Eof => break,
        }
    }
    match open_elements == 0 && root_elements == 1 {
        true => Ok(()),
        false => Err(lost()),
    }
}

fn reject_unreadable_attributes(start: &BytesStart) -> Option<()> {
    start.attributes().try_for_each(|attribute| {
        let attribute = attribute.ok()?;
        let value = std::str::from_utf8(&attribute.value).ok()?;
        quick_xml::escape::unescape(value).ok().map(drop)
    })
}

pub fn parse_document(text: &str) -> Result<XmlElement> {
    let mut reader = Reader::from_str(text);
    let mut scopes: Vec<HashMap<String, String>> = Vec::new();
    let mut stack: Vec<XmlElement> = Vec::new();
    let mut root: Option<XmlElement> = None;

    loop {
        let event = reader
            .read_event()
            .map_err(|failure| MetaError::XmpParse(failure.to_string()))?;
        match event {
            Event::Start(start) => {
                reject_nesting_beyond_limit(stack.len())?;
                scopes.push(namespace_scope_of(&start));
                stack.push(element_from_start(&start, &scopes));
            }
            Event::Empty(start) => {
                scopes.push(namespace_scope_of(&start));
                let element = element_from_start(&start, &scopes);
                scopes.pop();
                attach_element(&mut stack, &mut root, element);
            }
            Event::End(_) => {
                scopes.pop();
                if let Some(finished) = stack.pop() {
                    attach_element(&mut stack, &mut root, finished);
                }
            }
            Event::Text(text) => {
                let unescaped = text
                    .decode()
                    .map_err(|failure| MetaError::XmpParse(failure.to_string()))?;
                append_text(&mut stack, &unescaped);
            }
            Event::GeneralRef(reference) => {
                append_text(&mut stack, &referenced_text(&reference)?);
            }
            Event::CData(text) => {
                let unescaped = String::from_utf8_lossy(text.as_ref()).into_owned();
                append_text(&mut stack, &unescaped);
            }
            Event::Eof => break,
            Event::Decl(_) | Event::PI(_) | Event::Comment(_) | Event::DocType(_) => {}
        }
    }

    root.ok_or_else(|| MetaError::XmpParse("no root element".to_owned()))
}

fn reject_nesting_beyond_limit(open_elements: usize) -> Result<()> {
    if open_elements >= MAXIMUM_ELEMENT_DEPTH {
        return Err(MetaError::XmpNestedTooDeeply {
            limit: MAXIMUM_ELEMENT_DEPTH,
        });
    }
    Ok(())
}

fn attach_element(stack: &mut [XmlElement], root: &mut Option<XmlElement>, element: XmlElement) {
    match stack.last_mut() {
        Some(parent) => parent.content.push(XmlContent::Element(element)),
        None => *root = Some(element),
    }
}

fn append_text(stack: &mut [XmlElement], text: &str) {
    let Some(current) = stack.last_mut() else {
        return;
    };
    match current.content.last_mut() {
        Some(XmlContent::Text(held)) => held.push_str(text),
        _ => current.content.push(XmlContent::Text(text.to_owned())),
    }
}

fn referenced_text(reference: &BytesRef) -> Result<String> {
    let name = reference
        .decode()
        .map_err(|failure| MetaError::XmpParse(failure.to_string()))?;
    let character = reference
        .resolve_char_ref()
        .map_err(|failure| MetaError::XmpParse(failure.to_string()))?;
    match character {
        Some(character) => Ok(character.to_string()),
        None => Ok(quick_xml::escape::resolve_predefined_entity(&name)
            .map_or_else(|| format!("&{name};"), str::to_owned)),
    }
}

fn element_from_start(start: &BytesStart, scopes: &[HashMap<String, String>]) -> XmlElement {
    let raw_name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    let (namespace, local) = resolve_name(&raw_name, scopes);
    let mut attributes = Vec::new();
    for attribute in start.attributes().flatten() {
        let attribute_name = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
        // XML 1.0 §3.3.3: literal white space in an attribute value reads as a space.
        let raw_value = String::from_utf8_lossy(&attribute.value)
            .replace("\r\n", " ")
            .replace(['\t', '\n', '\r'], " ");
        let value = quick_xml::escape::unescape(&raw_value)
            .map_err(|_| MetaError::XmpParse(format!("bad escape in attribute {attribute_name}")))
            .ok()
            .map(|unescaped| unescaped.into_owned())
            .unwrap_or(raw_value);
        let (attribute_namespace, attribute_local) = if attribute_name.starts_with("xmlns") {
            (String::new(), attribute_name.clone())
        } else {
            resolve_name(&attribute_name, scopes)
        };
        attributes.push(XmlAttribute {
            name: attribute_name,
            namespace: attribute_namespace,
            local: attribute_local,
            value,
        });
    }
    XmlElement {
        name: raw_name,
        namespace,
        local,
        attributes,
        content: Vec::new(),
    }
}

fn namespace_scope_of(start: &BytesStart) -> HashMap<String, String> {
    let mut scope = HashMap::new();
    for attribute in start.attributes().flatten() {
        let key: &[u8] = attribute.key.as_ref();
        if key == b"xmlns" {
            scope.insert(
                String::new(),
                String::from_utf8_lossy(&attribute.value).into_owned(),
            );
        } else if let Some(prefix) = key.strip_prefix(b"xmlns:") {
            scope.insert(
                String::from_utf8_lossy(prefix).into_owned(),
                String::from_utf8_lossy(&attribute.value).into_owned(),
            );
        }
    }
    scope
}

fn resolve_name(raw: &str, scopes: &[HashMap<String, String>]) -> (String, String) {
    let (prefix, local) = split_qualified_name(raw);
    for scope in scopes.iter().rev() {
        if let Some(namespace) = scope.get(&prefix) {
            return (namespace.clone(), local);
        }
    }
    (String::new(), local)
}

fn split_qualified_name(raw: &str) -> (String, String) {
    match raw.split_once(':') {
        Some((prefix, local)) => (prefix.to_owned(), local.to_owned()),
        None => (String::new(), raw.to_owned()),
    }
}

fn is_blank_text(item: &XmlContent) -> bool {
    matches!(item, XmlContent::Text(text) if text.trim().is_empty())
}

pub fn serialize_document(root: &XmlElement) -> String {
    let mut writer = Writer::new(Vec::new());
    write_element(&mut writer, root);
    String::from_utf8_lossy(&writer.into_inner()).into_owned()
}

fn write_element(writer: &mut Writer<Vec<u8>>, element: &XmlElement) {
    let mut start = BytesStart::new(element.name.clone());
    for attribute in &element.attributes {
        let safe_value = escaped_attribute_value(&attribute.value);
        start.push_attribute((attribute.name.as_bytes(), safe_value.as_bytes()));
    }
    if element.content.is_empty() {
        let _ = writer.write_event(Event::Empty(start));
        return;
    }
    let _ = writer.write_event(Event::Start(start));
    for item in &element.content {
        match item {
            XmlContent::Text(text) => {
                let _ = writer.write_event(Event::Text(
                    quick_xml::events::BytesText::from_escaped(partial_escape(text)),
                ));
            }
            XmlContent::Element(child) => write_element(writer, child),
        }
    }
    let _ = writer.write_event(Event::End(quick_xml::events::BytesEnd::new(
        element.name.clone(),
    )));
}

// why: written literally, a line break in an attribute would be read back as a space
fn escaped_attribute_value(value: &str) -> String {
    quick_xml::escape::escape(without_invalid_xml_characters(value))
        .replace('\t', "&#x9;")
        .replace('\n', "&#xA;")
        .replace('\r', "&#xD;")
}

pub fn without_invalid_xml_characters(value: &str) -> String {
    value
        .chars()
        .filter(|character| {
            !matches!(
                character,
                '\u{0}'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}'
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_namespaces_attributes_and_nested_text() {
        let document = parse_document(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" >
  <rdf:Description rdf:about=\"\" dc:city=\"Göteborg\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">
   <dc:subject><rdf:Bag><rdf:li>football</rdf:li></rdf:Bag></dc:subject>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>",
        )
        .unwrap();
        assert_eq!(document.namespace, "adobe:ns:meta/");
        assert_eq!(document.local, "xmpmeta");
        let rdf = document
            .find("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "RDF")
            .unwrap();
        let description = rdf
            .find("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "Description")
            .unwrap();
        let city = description
            .attributes
            .iter()
            .find(|attribute| attribute.name == "dc:city")
            .unwrap();
        assert_eq!(city.value, "Göteborg");
        let subject = description
            .find("http://purl.org/dc/elements/1.1/", "subject")
            .unwrap();
        let bag = subject
            .find("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "Bag")
            .unwrap();
        let item = bag
            .find("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "li")
            .unwrap();
        assert_eq!(item.direct_text(), "football");
    }

    #[test]
    fn round_trips_a_document_through_serialize() {
        let source = "<a xmlns=\"urn:a\"><b x=\"1\">text<c/></b><!-- comment dropped --></a>";
        let document = parse_document(source).unwrap();
        let serialized = serialize_document(&document);
        let reparsed = parse_document(&serialized).unwrap();
        assert_eq!(document, reparsed);
    }

    #[test]
    fn escapes_markup_characters_in_text_and_attributes() {
        let element = XmlElement::qualified("urn:a", "b", "a")
            .with_attribute("x", "a\"b<c>&d")
            .with_text("1 < 2 && 3 > 2 \"q\" 'a'\r\n\t");
        let serialized = serialize_document(&element);
        assert_eq!(
            serialized,
            "<a:b x=\"a&quot;b&lt;c&gt;&amp;d\">1 &lt; 2 &amp;&amp; 3 &gt; 2 \"q\" 'a'\r\n\t</a:b>"
        );
    }

    #[test]
    fn reads_entity_and_character_references_in_text() {
        let document =
            parse_document("<a>1 &lt; 2 &amp;&amp; &#x41;&#66; &quot;c&quot;</a>").unwrap();
        assert_eq!(document.direct_text(), "1 < 2 && AB \"c\"");
        assert_eq!(
            parse_document(&serialize_document(&document)).unwrap(),
            document
        );
    }

    #[test]
    fn rejects_documents_nested_beyond_the_depth_limit_without_overflowing_the_stack() {
        let levels = 100_000;
        let document = format!("{}{}", "<a>".repeat(levels), "</a>".repeat(levels));
        let failure = parse_document(&document).unwrap_err();
        assert!(matches!(failure, MetaError::XmpNestedTooDeeply { .. }));
    }

    #[test]
    fn parses_documents_nested_exactly_to_the_depth_limit() {
        let levels = MAXIMUM_ELEMENT_DEPTH;
        let document = format!("{}{}", "<a>".repeat(levels), "</a>".repeat(levels));
        let parsed = parse_document(&document).unwrap();
        assert_eq!(parsed.local, "a");
    }

    #[test]
    fn rejects_documents_without_a_root_element() {
        assert!(parse_document("<!-- only a comment -->").is_err());
    }

    #[test]
    fn dropping_indentation_keeps_text_leaves_and_every_element() {
        let source = "<a xmlns=\"urn:a\">\n  <b>  </b>\n  <c>text <d/> more</c>\n</a>";
        let document = parse_document(source).unwrap();

        let compact = serialize_document(&document.without_indentation());

        assert_eq!(
            compact,
            "<a xmlns=\"urn:a\"><b>  </b><c>text <d/> more</c></a>"
        );
    }
}
