use crate::{Attribute, DomTree, NodeData, NodeId};
use html5ever::QualName;
use std::fmt::Write;
use std::rc::Rc;

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

#[derive(Clone, Default)]
struct Bindings {
    default: String,
    prefixes: Vec<(String, String)>,
}

impl Bindings {
    fn preferred(&self, uri: &str, preferred: Option<&str>) -> Option<String> {
        if uri == XML { return Some("xml".into()); }
        let mut matches = self.prefixes.iter().rev().filter(|(_, bound)| bound == uri);
        let latest = matches.next()?;
        if let Some(p) = preferred {
            if latest.0 == p || matches.any(|(name, _)| name == p) { return Some(p.to_owned()); }
        }
        Some(latest.0.clone())
    }
    fn bind(&mut self, prefix: String, uri: String) {
        self.prefixes.retain(|(bound, _)| bound != &prefix);
        self.prefixes.push((prefix, uri));
    }
    fn generate(&mut self, uri: &str, next: &mut usize) -> String {
        loop {
            let prefix = format!("ns{next}");
            *next += 1;
            if !self.prefixes.iter().any(|(p, _)| p == &prefix) {
                self.prefixes.push((prefix.clone(), uri.to_owned()));
                return prefix;
            }
        }
    }
}

fn escape(out: &mut String, value: &str, attribute: bool) {
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"), '<' => out.push_str("&lt;"), '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#x9;"),
            '\n' if attribute => out.push_str("&#xA;"),
            '\r' if attribute => out.push_str("&#xD;"),
            _ => out.push(c),
        }
    }
}

fn attribute(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(out, value, true);
    out.push('"');
}

fn start(out: &mut String, name: &QualName, attrs: &[Attribute], inherited: Rc<Bindings>,
    next: &mut usize) -> (String, Rc<Bindings>) {
    let mut bindings = inherited.clone();
    let mut local_default = None;
    for attr in attrs {
        if attr.name.ns.as_ref() == XMLNS {
            if attr.name.prefix.is_some() {
                Rc::make_mut(&mut bindings).bind(attr.name.local.to_string(), attr.value.clone());
            } else {
                local_default = Some(attr.value.as_str());
            }
        }
    }
    let uri = name.ns.as_ref();
    let mut declaration = None;
    let mut emit_default = false;
    let local = name.local.as_ref();
    let tag = if inherited.default == uri {
        local.to_owned()
    } else if let Some(prefix) = bindings.preferred(uri, name.prefix.as_ref().map(|p| p.as_ref())) {
        emit_default = true;
        format!("{prefix}:{local}")
    } else if let Some(prefix) = &name.prefix {
        let bound_here = attrs.iter().any(|a| a.name.ns.as_ref() == XMLNS && a.name.prefix.is_some() && a.name.local.as_ref() == prefix.as_ref());
        let map = Rc::make_mut(&mut bindings);
        let chosen = if bound_here { map.generate(uri, next) } else {
            let prefix = prefix.to_string();
            map.bind(prefix.clone(), uri.to_owned());
            prefix
        };
        declaration = Some(format!("xmlns:{chosen}"));
        emit_default = true;
        format!("{chosen}:{local}")
    } else {
        Rc::make_mut(&mut bindings).default = uri.to_owned();
        emit_default = local_default == Some(uri);
        if !emit_default { declaration = Some("xmlns".to_owned()); }
        local.to_owned()
    };
    out.push('<');
    out.push_str(&tag);
    if let Some(declaration) = declaration { attribute(out, &declaration, uri); }
    for attr in attrs {
        let uri = attr.name.ns.as_ref();
        let local = attr.name.local.as_ref();
        if attr.name.prefix.is_none() && local == "xmlns" {
            if emit_default && uri == XMLNS {
                attribute(out, "xmlns", &attr.value);
                Rc::make_mut(&mut bindings).default.clone_from(&attr.value);
            }
        } else if uri == XMLNS {
            if attr.value != XML && attr.value != XMLNS && !attr.value.is_empty() {
                attribute(out, &format!("xmlns:{local}"), &attr.value);
            }
        } else if uri.is_empty() {
            attribute(out, local, &attr.value);
        } else {
            let prefix = bindings.preferred(uri, attr.name.prefix.as_ref().map(|p| p.as_ref())).unwrap_or_else(|| {
                let map = Rc::make_mut(&mut bindings);
                let prefix = match attr.name.prefix.as_ref().map(|p| p.as_ref()) {
                    Some(name) if name != "xmlns" && !map.prefixes.iter().any(|(p, _)| p == name) => {
                        map.bind(name.to_owned(), uri.to_owned());
                        name.to_owned()
                    }
                    _ => map.generate(uri, next),
                };
                attribute(out, &format!("xmlns:{prefix}"), uri);
                prefix
            });
            attribute(out, &format!("{prefix}:{local}"), &attr.value);
        }
    }
    (tag, bindings)
}

pub fn serialize_xml(tree: &DomTree, root: NodeId) -> String {
    enum Step { Node(NodeId, Rc<Bindings>), End(String) }
    let mut out = String::new();
    let mut next = 1;
    let mut steps = vec![Step::Node(root, Rc::default())];
    while let Some(step) = steps.pop() {
        let (id, scope) = match step {
            Step::Node(id, scope) => (id, scope),
            Step::End(tag) => { let _ = write!(out, "</{tag}>"); continue; }
        };
        let Some(node) = tree.get_node(id) else { continue; };
        match node.data {
            NodeData::Element { name, attrs, template_contents, .. } => {
                let (tag, scope) = start(&mut out, &name, &attrs, scope, &mut next);
                let children = tree.children(template_contents.unwrap_or(id));
                let html = name.ns == ns!(html);
                if children.is_empty() && !html { out.push_str("/>"); continue; }
                if children.is_empty() && crate::serialize::serializes_as_void(&name) {
                    out.push_str(" />");
                    continue;
                }
                out.push('>');
                steps.push(Step::End(tag));
                steps.extend(children.into_iter().rev().map(|child| Step::Node(child, scope.clone())));
            }
            NodeData::Document => steps.extend(tree.children(id).into_iter().rev().map(|child| Step::Node(child, scope.clone()))),
            NodeData::Text { contents } if tree.is_cdata(id) => { let _ = write!(out, "<![CDATA[{contents}]]>"); }
            NodeData::Text { contents } => escape(&mut out, &contents, false),
            NodeData::ProcessingInstruction { target, data } => { let _ = write!(out, "<?{target} {data}?>"); }
            NodeData::Comment { contents } => { let _ = write!(out, "<!--{contents}-->"); }
            NodeData::Doctype { name, public_id, system_id } => {
                let _ = write!(out, "<!DOCTYPE {name}");
                if !public_id.is_empty() { let _ = write!(out, " PUBLIC \"{public_id}\""); }
                if !system_id.is_empty() {
                    if public_id.is_empty() { out.push_str(" SYSTEM"); }
                    let _ = write!(out, " \"{system_id}\"");
                }
                out.push('>');
            }
        }
    }
    out
}
