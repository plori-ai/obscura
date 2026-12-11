mod serialize;

pub use serialize::serialize_xml;

use crate::{Attribute, DomTree, NodeData, NodeId};
use xml::common::Position;
use html5ever::{LocalName, Namespace, Prefix, QualName};
use xml::name::OwnedName;
use xml::reader::{ParserConfig, XmlEvent};

fn qualified(name: OwnedName) -> QualName {
    QualName::new(name.prefix.as_deref().map(Prefix::from),
        Namespace::from(name.namespace.as_deref().unwrap_or_default()), LocalName::from(name.local_name))
}

fn xhtml_entities(public_id: &str) -> bool {
    matches!(public_id, "-//W3C//DTD XHTML 1.0 Transitional//EN" | "-//W3C//DTD XHTML 1.1//EN"
        | "-//W3C//DTD XHTML 1.0 Strict//EN" | "-//W3C//DTD XHTML 1.0 Frameset//EN"
        | "-//W3C//DTD XHTML Basic 1.0//EN" | "-//W3C//DTD XHTML 1.1 plus MathML 2.0//EN"
        | "-//W3C//DTD XHTML 1.1 plus MathML 2.0 plus SVG 1.1//EN" | "-//W3C//DTD MathML 2.0//EN"
        | "-//WAPFORUM//DTD XHTML Mobile 1.0//EN" | "-//WAPFORUM//DTD XHTML Mobile 1.1//EN"
        | "-//WAPFORUM//DTD XHTML Mobile 1.2//EN")
}

fn read_xml(tree: &DomTree, root: NodeId, input: &str) -> Result<(), String> {
    let mut stack = vec![(root, xml::namespace::Namespace::empty())];
    let mut reader = ParserConfig::new().ignore_comments(false).ignore_invalid_encoding_declarations(true)
        .coalesce_characters(false).whitespace_to_characters(true)
        .override_encoding(Some(xml::Encoding::Utf8)).allow_multiple_root_elements(false)
        .create_reader(input.as_bytes());
    loop {
        let event = reader.next().map_err(|error| {
            let position = error.position();
            let detail = match error.kind() {
                xml::reader::ErrorKind::Syntax(message) => match message.strip_prefix("Unexpected closing tag: ")
                    .and_then(|names| names.split_once(" != ")) {
                    Some((closing, opening)) => format!("Opening and ending tag mismatch: {opening} and {closing}"),
                    None => message.to_string(),
                },
                _ => error.to_string(),
            };
            format!("error on line {} at column {}: {detail}", position.row + 1, position.column + 1)
        })?;
        let (parent, inherited) = stack.last().ok_or("Missing XML document element")?;
        let data = match event {
            XmlEvent::StartElement { name, attributes, namespace } => {
                if stack.len() > crate::tree_sink::MAX_PARSER_DEPTH {
                    return Err("Excessive depth in XML document".into());
                }
                let name = qualified(name);
                let mut attrs = Vec::with_capacity(attributes.len());
                for (prefix, uri) in &namespace.0 {
                    if prefix == "xml" || prefix == "xmlns" || inherited.get(prefix) == Some(uri.as_str())
                        || (prefix.is_empty() && uri.is_empty() && inherited.get(prefix).is_none()) { continue; }
                    let attr = if prefix.is_empty() { QualName::new(None, ns!(xmlns), local_name!("xmlns")) }
                        else { QualName::new(Some(Prefix::from("xmlns")), ns!(xmlns), LocalName::from(prefix.as_str())) };
                    attrs.push(Attribute { name:attr, value:uri.clone() });
                }
                for attribute in attributes {
                    attrs.push(Attribute { name:qualified(attribute.name), value:attribute.value });
                }
                let id = tree.new_node(NodeData::Element { name, attrs, template_contents:None,
                    mathml_annotation_xml_integration_point:false });
                tree.append_child(*parent, id);
                stack.push((id, namespace));
                continue;
            }
            XmlEvent::EndElement { .. } => { stack.pop(); continue; }
            XmlEvent::Characters(contents) | XmlEvent::Whitespace(contents) => NodeData::Text { contents },
            XmlEvent::CData(contents) => {
                tree.append_child(*parent, tree.new_cdata(contents));
                continue;
            }
            XmlEvent::Comment(contents) => NodeData::Comment { contents },
            XmlEvent::ProcessingInstruction { name:target, data } => NodeData::ProcessingInstruction { target, data:data.unwrap_or_default() },
            XmlEvent::Doctype { .. } => {
                let ids = reader.doctype_ids().ok_or("Invalid document type declaration")?;
                if ids.public_id().is_some() && ids.system_id().is_none() { return Err("Missing system identifier".into()); }
                let data = NodeData::Doctype { name:ids.name().to_owned(), public_id:ids.public_id().unwrap_or_default().to_owned(),
                    system_id:ids.system_id().unwrap_or_default().to_owned() };
                if ids.public_id().is_some_and(xhtml_entities) && input.contains('&') {
                    let entities = markup5ever::data::NAMED_ENTITIES.entries().filter_map(|(name, &(first, second))| {
                        let name = name.strip_suffix(';')?;
                        let mut value = char::from_u32(first)?.to_string();
                        if second != 0 { value.push(char::from_u32(second)?); }
                        Some((name, value))
                    });
                    let _ = reader.add_entities(entities);
                }
                data
            }
            XmlEvent::StartDocument { .. } => continue,
            XmlEvent::EndDocument => break,
        };
        tree.append_child(*parent, tree.new_node(data));
    }
    Ok(())
}

fn html_element(tree: &DomTree, tag: &str, parent: NodeId, style: Option<&str>) -> NodeId {
    let attrs = style.map(|css| Attribute {
        name: QualName::new(None, ns!(), "style".into()), value: css.into(),
    }).into_iter().collect();
    let node = tree.new_node(NodeData::Element { name: QualName::new(None, ns!(html), tag.into()), attrs,
        template_contents: None, mathml_annotation_xml_integration_point: false });
    tree.append_child(parent, node);
    node
}

fn insert_parser_error(tree: &DomTree, document: NodeId, error: String) {
    let root = tree.find_child(document, |node| node.is_element());
    let parent = root.unwrap_or_else(|| {
        let html = html_element(tree, "html", document, None);
        html_element(tree, "body", html, None)
    });
    let first = tree.with_node(parent, |n| n.first_child).flatten();
    let report = html_element(tree, "parsererror", parent, Some("display: block; white-space: pre; border: 2px solid #c77; padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black"));
    if let Some(first) = first { tree.insert_before(first, report); }
    let heading = html_element(tree, "h3", report, None);
    tree.append_text(heading, "This page contains the following errors:");
    let detail = html_element(tree, "div", report, Some("font-family:monospace;font-size:12px"));
    tree.append_text(detail, &error);
    let footer = html_element(tree, "h3", report, None);
    tree.append_text(footer, "Below is a rendering of the page up to the first error.");
}

pub fn parse_xml(input: &str) -> Result<DomTree, String> {
    let tree = DomTree::new();
    read_xml(&tree, tree.document(), input)?;
    Ok(tree)
}

pub fn parse_xml_for_display_into(tree: &DomTree, document: NodeId, input: &str) {
    if let Err(message) = read_xml(tree, document, input) {
        insert_parser_error(tree, document, message);
    }
}

pub fn parse_xml_for_display(input: &str) -> DomTree {
    let tree = DomTree::new();
    parse_xml_for_display_into(&tree, tree.document(), input);
    tree
}

pub fn parser_error(error: String) -> DomTree {
    let tree = DomTree::new();
    insert_parser_error(&tree, tree.document(), error);
    tree
}
