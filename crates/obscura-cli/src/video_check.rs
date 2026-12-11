use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::Result;
use cssparser::{ParseError, Parser, ParserInput, Token};
use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tokenizer::{
    states::RawKind, BufferQueue, TagKind, Token as HtmlToken, TokenSink, TokenSinkResult, Tokenizer,
};
use html5ever::{ns, Attribute as HtmlAttribute, ParseOpts, QualName};
use obscura_dom::tree_sink::ObscuraElemName;
use obscura_dom::{DomTree, NodeData, NodeId};
use regex::Regex;
use serde_json::{json, Value};
use url::Url;

type Pattern = (&'static str, Regex);
static CSS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    vec![
        (
            "css_transition",
            Regex::new(r"(?i)(?:^|[;{\s])(?:-webkit-)?transition(?:-[\w-]+)?\s*:").unwrap(),
        ),
        (
            "css_animation",
            Regex::new(
                r"(?i)(?:^|[;{\s])(?:-webkit-)?animation(?:-[\w-]+)?\s*:|@(?:-webkit-)?keyframes\b",
            )
            .unwrap(),
        ),
    ]
});
static JS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    vec![
        (
            "timer",
            Regex::new(r"\b(?:setTimeout|setInterval|requestAnimationFrame)\s*\(").unwrap(),
        ),
        (
            "wall_clock",
            Regex::new(r"\b(?:Date|performance)\s*\.\s*now\s*\(|\bnew\s+Date\s*\(\s*\)").unwrap(),
        ),
        (
            "unseeded_random",
            Regex::new(r"\bMath\s*\.\s*random\s*\(").unwrap(),
        ),
    ]
});

pub fn add(found: &mut Vec<Value>, code: &str, message: String, line: Option<u64>) {
    if found.iter().any(|f| f["code"] == code) {
        return;
    }
    let mut finding = json!({"code":code,"message":message});
    if let Some(n) = line {
        finding["line"] = n.into();
    }
    found.push(finding);
}

fn scan(found: &mut Vec<Value>, name: &str, line: u64, text: &str, patterns: &[Pattern]) {
    for (code, regex) in patterns {
        if let Some(m) = regex.find(text) {
            let n = line + text[..m.start()].bytes().filter(|&c| c == b'\n').count() as u64;
            add(
                found,
                code,
                format!("{name} contains {}.", m.as_str().trim()),
                Some(n),
            );
        }
    }
}

struct HtmlScan<'a> {
    found: RefCell<&'a mut Vec<Value>>,
    name: &'a str,
    section: Cell<Option<(bool, u64)>>,
    source: RefCell<String>,
}

impl TokenSink for HtmlScan<'_> {
    type Handle = ();
    fn process_token(&self, token: HtmlToken, line: u64) -> TokenSinkResult<()> {
        let mut found = self.found.borrow_mut();
        match token {
            HtmlToken::TagToken(t) if t.kind == TagKind::StartTag => {
                let tag = t.name.as_ref();
                if tag == "video" {
                    add(
                        &mut found,
                        "video_element",
                        "The page contains a video element.".into(),
                        Some(line),
                    );
                }
                for attr in t.attrs {
                    let key = attr.name.local.as_ref();
                    if key == "style" {
                        scan(&mut found, self.name, line, &attr.value, &CSS);
                    }
                    if key.starts_with("on") {
                        scan(&mut found, self.name, line, &attr.value, &JS);
                    }
                }
                if matches!(tag, "script" | "style") {
                    let script = tag == "script";
                    self.section.set(Some((script, line)));
                    return TokenSinkResult::RawData(if script {
                        RawKind::ScriptData
                    } else {
                        RawKind::Rawtext
                    });
                }
            }
            HtmlToken::CharacterTokens(chars) if self.section.get().is_some() => {
                self.source.borrow_mut().push_str(&chars)
            }
            HtmlToken::TagToken(_) | HtmlToken::EOFToken => {
                if let Some((script, start)) = self.section.take() {
                    let text = self.source.take();
                    scan(
                        &mut found,
                        self.name,
                        start,
                        &text,
                        if script { &JS } else { &CSS },
                    );
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

pub fn static_findings(path: &Path) -> Result<Vec<Value>> {
    let mut found = Vec::new();
    let source = fs::read(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let sink = HtmlScan {
        found: RefCell::new(&mut found),
        name: &name,
        section: Cell::new(None),
        source: RefCell::default(),
    };
    let tokenizer = Tokenizer::new(sink, Default::default());
    let input = BufferQueue::default();
    input.push_back(String::from_utf8_lossy(&source).as_ref().into());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    drop(tokenizer);
    let mut files: Vec<_> = fs::read_dir(path.parent().unwrap_or(Path::new(".")))?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<_>>()?;
    files.sort();
    for file in files {
        let extension = file
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let patterns = match extension.as_str() {
            "css" => &CSS,
            "js" | "mjs" => &JS,
            _ => continue,
        };
        if !file.is_file() {
            continue;
        }
        let bytes = fs::read(&file)?;
        let text = String::from_utf8_lossy(&bytes);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        scan(&mut found, &name, 1, &text, patterns);
    }
    network_references(path, &String::from_utf8_lossy(&source), &mut found);
    Ok(found)
}

/// Whether `url` is absolute with a scheme that reaches the network.
pub fn is_network(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "ws" | "wss" | "ftp"))
}

/// Adds a `network_url` finding for `url` unless a finding already names it.
pub fn add_network(found: &mut Vec<Value>, url: &str, message: String, line: Option<u64>) {
    let tail = format!(" {url}.");
    if found.iter().any(|f| f["code"] == "network_url" && f["message"].as_str().is_some_and(|m| m.ends_with(&tail))) {
        return;
    }
    let mut finding = json!({"code":"network_url","message":message});
    if let Some(n) = line {
        finding["line"] = n.into();
    }
    found.push(finding);
}

/// The DOM tree builder's output with the source line of each element.
struct LineSink {
    tree: DomTree,
    line: Cell<u64>,
    lines: RefCell<HashMap<NodeId, u64>>,
}

impl TreeSink for LineSink {
    type Handle = NodeId;
    type Output = Self;
    type ElemName<'a> = ObscuraElemName<'a>;

    fn finish(self) -> Self {
        self
    }
    fn parse_error(&self, msg: Cow<'static, str>) {
        self.tree.parse_error(msg)
    }
    fn get_document(&self) -> NodeId {
        self.tree.get_document()
    }
    fn elem_name<'a>(&'a self, target: &'a NodeId) -> ObscuraElemName<'a> {
        self.tree.elem_name(target)
    }
    fn create_element(&self, name: QualName, attrs: Vec<HtmlAttribute>, flags: ElementFlags) -> NodeId {
        let id = self.tree.create_element(name, attrs, flags);
        self.lines.borrow_mut().insert(id, self.line.get());
        id
    }
    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.tree.create_comment(text)
    }
    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        self.tree.create_pi(target, data)
    }
    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.tree.append(parent, child)
    }
    fn append_based_on_parent_node(&self, element: &NodeId, prev: &NodeId, child: NodeOrText<NodeId>) {
        self.tree.append_based_on_parent_node(element, prev, child)
    }
    fn append_doctype_to_document(&self, name: StrTendril, public_id: StrTendril, system_id: StrTendril) {
        self.tree.append_doctype_to_document(name, public_id, system_id)
    }
    fn mark_script_already_started(&self, node: &NodeId) {
        self.tree.mark_script_already_started(node)
    }
    fn pop(&self, node: &NodeId) {
        self.tree.pop(node)
    }
    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        self.tree.get_template_contents(target)
    }
    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        self.tree.same_node(x, y)
    }
    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.tree.set_quirks_mode(mode)
    }
    fn append_before_sibling(&self, sibling: &NodeId, node: NodeOrText<NodeId>) {
        self.tree.append_before_sibling(sibling, node)
    }
    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<HtmlAttribute>) {
        self.tree.add_attrs_if_missing(target, attrs)
    }
    fn associate_with_form(&self, target: &NodeId, form: &NodeId, nodes: (&NodeId, Option<&NodeId>)) {
        self.tree.associate_with_form(target, form, nodes)
    }
    fn remove_from_parent(&self, target: &NodeId) {
        self.tree.remove_from_parent(target)
    }
    fn reparent_children(&self, node: &NodeId, parent: &NodeId) {
        self.tree.reparent_children(node, parent)
    }
    fn is_mathml_annotation_xml_integration_point(&self, handle: &NodeId) -> bool {
        self.tree.is_mathml_annotation_xml_integration_point(handle)
    }
    fn set_current_line(&self, line: u64) {
        self.line.set(line)
    }
    fn allow_declarative_shadow_roots(&self, parent: &NodeId) -> bool {
        self.tree.allow_declarative_shadow_roots(parent)
    }
    fn attach_declarative_shadow(&self, location: &NodeId, template: &NodeId, attrs: &[HtmlAttribute]) -> bool {
        self.tree.attach_declarative_shadow(location, template, attrs)
    }
    fn maybe_clone_an_option_into_selectedcontent(&self, option: &NodeId) {
        self.tree.maybe_clone_an_option_into_selectedcontent(option)
    }
}

/// One URL a document or style sheet would fetch, with where it is written.
struct Reference {
    file: String,
    line: u64,
    value: String,
    base: Url,
}

/// The URLs of the comma-separated candidates of a `srcset` value (HTML, "parse a srcset attribute").
fn srcset_urls(value: &str) -> Vec<&str> {
    let mut urls = Vec::new();
    let mut rest = value;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
        if rest.is_empty() {
            return urls;
        }
        let end = rest.find(|c: char| c.is_ascii_whitespace()).unwrap_or(rest.len());
        let (url, tail) = rest.split_at(end);
        urls.push(url.trim_end_matches(','));
        rest = tail;
        if url.ends_with(',') {
            continue;
        }
        let mut depth = 0usize;
        let cut = rest
            .char_indices()
            .find(|&(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    ',' => return depth == 0,
                    _ => {}
                }
                false
            })
            .map_or(rest.len(), |(i, _)| i);
        rest = &rest[cut..];
    }
}

/// URLs in CSS text with their zero-based line and whether `@import` names them:
/// `url()` and `src()` values, the strings of `image-set()`, and `@import` strings.
/// `@namespace` preludes name namespaces, not resources, and are skipped.
fn css_urls(css: &str) -> Vec<(String, u32, bool)> {
    fn walk<'i>(parser: &mut Parser<'i, '_>, strings_are_urls: bool, found: &mut Vec<(String, u32, bool)>) {
        let (mut import, mut namespace) = (false, false);
        loop {
            parser.skip_whitespace();
            let line = parser.current_source_location().line;
            let Ok(token) = parser.next().cloned() else { return };
            let start = found.len();
            match token {
                Token::UnquotedUrl(url) if !namespace => found.push((url.to_string(), line, false)),
                Token::QuotedString(text) if !namespace && (import || strings_are_urls) => {
                    found.push((text.to_string(), line, false))
                }
                Token::AtKeyword(name) => {
                    import = name.eq_ignore_ascii_case("import");
                    namespace = name.eq_ignore_ascii_case("namespace");
                    continue;
                }
                Token::Function(name) => {
                    let urls = !namespace
                        && ["url", "src", "image-set", "-webkit-image-set"].iter().any(|n| name.eq_ignore_ascii_case(n));
                    let _ = parser.parse_nested_block(|p| {
                        walk(p, urls, found);
                        Ok::<(), ParseError<'i, ()>>(())
                    });
                }
                Token::CurlyBracketBlock | Token::ParenthesisBlock | Token::SquareBracketBlock => {
                    let _ = parser.parse_nested_block(|p| {
                        walk(p, false, found);
                        Ok::<(), ParseError<'i, ()>>(())
                    });
                    namespace = false;
                }
                Token::Semicolon => namespace = false,
                _ => {}
            }
            if import {
                found[start..].iter_mut().for_each(|f| f.2 = true);
            }
            import = false;
        }
    }
    let mut input = ParserInput::new(css);
    let mut found = Vec::new();
    walk(&mut Parser::new(&mut input), false, &mut found);
    found
}

/// Collects the URLs of a style sheet and, through `@import`, of the local sheets it loads.
fn sheet_references(css: &str, file: &str, first_line: u64, base: &Url, seen: &mut HashSet<Url>, out: &mut Vec<Reference>) {
    for (value, line, import) in css_urls(css) {
        let line = first_line + u64::from(line);
        if import {
            linked_sheet(&value, base, seen, out);
        }
        out.push(Reference { file: file.into(), line, value, base: base.clone() });
    }
}

/// Reads a local style sheet that the page loads and collects its URLs.
fn linked_sheet(value: &str, base: &Url, seen: &mut HashSet<Url>, out: &mut Vec<Reference>) {
    let Ok(mut url) = base.join(value.trim_matches(|c: char| c <= ' ')) else { return };
    url.set_fragment(None);
    if url.scheme() != "file" || !seen.insert(url.clone()) {
        return;
    }
    let Ok(path) = url.to_file_path() else { return };
    let Ok(bytes) = fs::read(&path) else { return };
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    sheet_references(&String::from_utf8_lossy(&bytes), &file, 1, &url, seen, out);
}

/// HTML link types that make the user agent fetch or connect to the link's URL.
const FETCHING_LINK_TYPES: [&str; 8] =
    ["dns-prefetch", "icon", "manifest", "modulepreload", "preconnect", "prefetch", "preload", "stylesheet"];

/// Reports every URL the parsed page and its local style sheets would load from the network.
fn network_references(path: &Path, source: &str, found: &mut Vec<Value>) {
    let Ok(page) = Url::from_file_path(path) else { return };
    let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let sink = LineSink { tree: DomTree::new(), line: Cell::new(1), lines: RefCell::default() };
    let mut options = ParseOpts::default();
    options.tree_builder.scripting_enabled = true;
    let parsed = html5ever::parse_document(sink, options).one(source);
    let (tree, lines) = (parsed.tree, parsed.lines.into_inner());

    let mut elements = Vec::new();
    let mut pending = vec![tree.document()];
    while let Some(id) = pending.pop() {
        if let Some(node) = tree.borrow_node(id) {
            if let NodeData::Element { name, attrs, template_contents, .. } = &node.data {
                elements.push((id, name.clone(), attrs.clone()));
                let declarative = attrs.iter().any(|a| a.name.ns == ns!() && &*a.name.local == "shadowrootmode");
                pending.extend(template_contents.filter(|_| declarative));
            }
        }
        pending.extend(tree.shadow_root(id));
        pending.extend(tree.children(id).into_iter().rev());
    }
    let attribute = |attrs: &[obscura_dom::Attribute], local: &str| {
        attrs.iter().find(|a| a.name.ns == ns!() && &*a.name.local == local).map(|a| a.value.clone())
    };
    let base = elements
        .iter()
        .filter(|(_, name, _)| name.ns == ns!(html) && &*name.local == "base")
        .find_map(|(_, _, attrs)| attribute(attrs, "href"))
        .and_then(|href| page.join(href.trim_matches(|c: char| c <= ' ')).ok())
        .unwrap_or_else(|| page.clone());

    let mut seen = HashSet::new();
    let mut references = Vec::new();
    for (id, name, attrs) in &elements {
        let line = lines.get(id).copied().unwrap_or(1);
        let mut urls = Vec::new();
        let mut sets = Vec::new();
        let mut css = None;
        let local = &*name.local;
        if name.ns == ns!(html) {
            let get = |key: &str| attribute(attrs, key);
            match local {
                "img" => {
                    urls.extend([get("src"), get("data-clip")]);
                    sets.extend(get("srcset"));
                }
                "script" | "iframe" | "frame" | "embed" | "track" | "audio" => urls.push(get("src")),
                "video" => urls.extend([get("src"), get("poster")]),
                "source" => {
                    urls.push(get("src"));
                    sets.extend(get("srcset"));
                }
                "input" if get("type").is_some_and(|t| t.trim().eq_ignore_ascii_case("image")) => urls.push(get("src")),
                "object" => urls.push(get("data")),
                "body" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" => urls.push(get("background")),
                "link" => {
                    let rel = get("rel").unwrap_or_default().to_ascii_lowercase();
                    let types: Vec<_> = rel.split_ascii_whitespace().collect();
                    if types.iter().any(|t| FETCHING_LINK_TYPES.contains(t)) {
                        urls.push(get("href"));
                        sets.extend(get("imagesrcset"));
                    }
                    if types.contains(&"stylesheet") {
                        if let Some(href) = get("href") {
                            linked_sheet(&href, &base, &mut seen, &mut references);
                        }
                    }
                }
                "style" => css = Some(()),
                _ => {}
            }
        } else if name.ns == ns!(svg) {
            match local {
                "image" | "use" | "feImage" | "script" => urls.push(
                    attrs
                        .iter()
                        .find(|a| &*a.name.local == "href" && (a.name.ns == ns!() || a.name.ns == ns!(xlink)))
                        .map(|a| a.value.clone()),
                ),
                "style" => css = Some(()),
                _ => {}
            }
        }
        for value in urls.into_iter().flatten() {
            references.push(Reference { file: file.clone(), line, value, base: base.clone() });
        }
        for set in sets {
            for value in srcset_urls(&set) {
                references.push(Reference { file: file.clone(), line, value: value.into(), base: base.clone() });
            }
        }
        if let Some(style) = attribute(attrs, "style") {
            for (value, _, _) in css_urls(&style) {
                references.push(Reference { file: file.clone(), line, value, base: base.clone() });
            }
        }
        if css.is_some() {
            let text: String = tree
                .children(*id)
                .into_iter()
                .filter_map(|child| tree.borrow_node(child).and_then(|n| n.text_content_of_text_node().map(str::to_owned)))
                .collect();
            sheet_references(&text, &file, line, &base, &mut seen, &mut references);
        }
    }
    for reference in references {
        let value = reference.value.trim_matches(|c: char| c <= ' ');
        let url = if value.starts_with("//") {
            value.to_owned()
        } else {
            match reference.base.join(value) {
                Ok(mut url) if is_network(url.as_str()) => {
                    url.set_fragment(None);
                    url.into()
                }
                _ => continue,
            }
        };
        add_network(found, &url, format!("{} loads {url}.", reference.file), Some(reference.line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_urls_skip_namespaces_comments_and_plain_strings() {
        let css = "@namespace svg url(http://a.test/ns);\n@import 'b.css' screen;\n/* url(c.png) */\n\
                   p{content:\"d.png\";background:url( \"e.png\" ) , image-set('f.png' 1x type('image/png'))}\n\
                   @font-face{src:local('G'),url(h.woff2)}";
        assert_eq!(
            css_urls(css),
            [
                ("b.css".into(), 1, true),
                ("e.png".into(), 3, false),
                ("f.png".into(), 3, false),
                ("h.woff2".into(), 4, false)
            ]
        );
    }

    #[test]
    fn srcset_urls_follow_the_candidate_grammar() {
        assert_eq!(srcset_urls(" a.png 1x,b,c.png  2x ,, d.png (x, y) 3w, e.png"), ["a.png", "b,c.png", "d.png", "e.png"]);
        assert_eq!(srcset_urls("data:image/png;base64,AAA= 1x"), ["data:image/png;base64,AAA="]);
    }
}
