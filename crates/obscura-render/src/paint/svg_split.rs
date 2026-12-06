use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use cssparser::{Delimiter, ParseError, Parser, ParserInput, Token};
use usvg::roxmltree::{self, Node};

use super::super::svg_view;
use super::MAX_HISTORY_BYTES;

const SVG: &str = "http://www.w3.org/2000/svg";

#[derive(Clone, Copy, Default)]
struct Properties {
    root_effect: bool,
    isolated_effect: bool,
    compositing: bool,
    viewport_or_background: bool,
}

impl Properties {
    fn add(&mut self, name: &str) {
        match name {
            "opacity" | "mix-blend-mode" | "isolation" => self.compositing = true,
            "filter" | "mask" | "clip-path" => self.isolated_effect = true,
            "width" | "height" | "background-color" => self.viewport_or_background = true,
            _ => {}
        }
        self.root_effect = self.compositing || self.isolated_effect;
    }
}

#[derive(Clone)]
pub(super) struct Child {
    pub markup: Arc<Vec<u8>>,
    pub alone: bool,
}

#[derive(PartialEq)]
pub(super) struct Context {
    prefix: String,
    suffix: String,
}

impl Context {
    pub fn bytes(&self) -> usize {
        self.prefix.capacity() + self.suffix.capacity()
    }
}

#[derive(Clone)]
pub(super) struct Scene {
    pub context: Arc<Context>,
    pub children: Vec<Child>,
}

impl Scene {
    pub fn markup(&self, range: Range<usize>) -> Vec<u8> {
        let children = &self.children[range];
        let len = self.context.prefix.len() + self.context.suffix.len()
            + children.iter().map(|child| child.markup.len()).sum::<usize>();
        let mut markup = Vec::with_capacity(len);
        markup.extend_from_slice(self.context.prefix.as_bytes());
        for child in children {
            markup.extend_from_slice(&child.markup);
        }
        markup.extend_from_slice(self.context.suffix.as_bytes());
        markup
    }

    pub fn priming_boundary(&self) -> usize {
        self.children.iter().rposition(|child| child.alone)
            .map_or(0, |index| (index + 1).min(self.children.len() - 1))
    }
}

pub(super) struct Document<'a> {
    source: &'a str,
    xml: roxmltree::Document<'a>,
}

impl<'a> Document<'a> {
    pub fn parse(source: &'a str) -> Option<Self> {
        let xml = svg_view::parse(source)?;
        let root = xml.root_element();
        if !root.has_tag_name((SVG, "svg")) || root.range().start != 0 {
            return None;
        }
        Some(Self { source, xml })
    }

    fn root(&self) -> Node<'_, 'a> {
        self.xml.root_element()
    }

    fn children(&self) -> impl Iterator<Item = Node<'_, 'a>> {
        self.root().children().filter(Node::is_element)
    }

    pub fn child_count(&self) -> usize {
        self.children().filter(|n| !context(*n)).count()
    }

    pub fn root_independent(&self) -> bool {
        properties(self.root()).is_some_and(|p| !p.root_effect)
    }

    pub fn fixed_viewport_without_background(&self) -> bool {
        let root = self.root();
        if root.attributes().any(|a| {
            a.name() == "background-color" || a.namespace().is_some() && matches!(a.name(), "width" | "height")
        }) {
            return false;
        }
        let Some(style) = inline_style(root) else { return false; };
        !style.viewport_or_background && ["width", "height"].iter().all(|&name| {
            root.attribute(name).and_then(|value| value.parse::<f32>().ok()).is_some_and(|n| n.is_finite() && n > 0.)
        })
    }

    pub fn references_independent(&self) -> bool {
        let mut ids = HashMap::new();
        if !add_ids(self.root(), false, &mut ids) {
            return false;
        }
        for child in self.children() {
            let in_context = context(child);
            if !child.descendants().filter(Node::is_element).all(|node| add_ids(node, in_context, &mut ids)) {
                return false;
            }
        }
        let in_context = |id: &str| ids.get(id).copied().unwrap_or(false);
        self.root().descendants().filter(Node::is_element).all(|node| {
            node.attributes().all(|attr| {
                let value = attr.value();
                if attr.name() == "href" && value.trim_start().starts_with('#') {
                    return svgtypes::IRI::from_str(value).ok().is_some_and(|link| in_context(link.0));
                }
                references_in_context(value, &in_context)
            }) && (node.tag_name().name() != "style" || node.text().is_none_or(|css| references_in_context(css, &in_context)))
        })
    }

    pub fn context_independent(&self) -> bool {
        let root = self.root();
        if !without_links(root, false) {
            return false;
        }
        for child in self.children() {
            if context(child) && !child.descendants().filter(Node::is_element).all(|node| {
                without_links(node, false)
                    && (node.tag_name().name() != "style"
                        || node.text().is_none_or(|css| references_in_context(css, &|_| false)))
            }) {
                return false;
            }
            for node in child.descendants().filter(Node::is_element) {
                if node.has_tag_name((SVG, "svg")) {
                    return false;
                }
                if node.has_tag_name((SVG, "use"))
                    && !node.ancestors().take_while(|n| *n != root).all(|n| without_links(n, n == node))
                {
                    return false;
                }
            }
        }
        true
    }

    pub fn styles_independent(&self) -> bool {
        for child in self.children() {
            if !context(child) && child.descendants().any(context) {
                return false;
            }
            if !child.descendants().filter(|n| n.has_tag_name("style")).all(|node| {
                node.text().is_none_or(independent_stylesheet)
            }) {
                return false;
            }
        }
        true
    }

    pub fn scene(&self) -> Option<Scene> {
        let root = self.root();
        let root_end = root.range().end;
        let end_start = self.source[..root_end].rfind("</")?;
        let root_open = &self.source[..self.children().next()?.range().start];
        let mut prefix = String::from(root_open);
        for node in self.children().filter(|n| context(*n)) {
            prefix.push_str(&self.source[node.range()]);
        }
        let suffix = self.source[end_start..root_end].to_owned();
        let mut children = Vec::new();
        let mut bytes = prefix.capacity() + suffix.capacity();
        for node in self.children().filter(|n| !context(*n)) {
            bytes += node.range().len() + size_of::<Child>();
            if bytes > MAX_HISTORY_BYTES {
                return None;
            }
            let alone = node.has_tag_name((SVG, "g"))
                && properties(node).is_some_and(|p| p.isolated_effect && !p.compositing);
            let markup = self.source.as_bytes()[node.range()].to_vec();
            children.push(Child { markup: Arc::new(markup), alone });
        }
        Some(Scene { context: Arc::new(Context { prefix, suffix }), children })
    }
}

fn context(node: Node<'_, '_>) -> bool {
    node.is_element() && matches!(node.tag_name().name(), "defs" | "style")
}

fn without_links(node: Node<'_, '_>, allow_href: bool) -> bool {
    node.attributes().all(|attr| {
        if attr.name() == "href" && attr.value().trim_start().starts_with('#') {
            return allow_href;
        }
        references_in_context(attr.value(), &|_| false)
    })
}

fn add_ids<'a>(node: Node<'a, '_>, in_context: bool, ids: &mut HashMap<&'a str, bool>) -> bool {
    node.attributes().filter(|attr| attr.name() == "id").all(|attr| {
        let id = attr.value();
        !id.chars().any(char::is_whitespace) && ids.insert(id, in_context).is_none()
    })
}

fn inline_style(node: Node<'_, '_>) -> Option<Properties> {
    let Some(css) = node.attribute("style") else { return Some(Properties::default()); };
    let mut input = ParserInput::new(css);
    declarations(&mut Parser::new(&mut input)).ok()
}

fn properties(node: Node<'_, '_>) -> Option<Properties> {
    let mut props = inline_style(node)?;
    for attr in node.attributes() {
        props.add(attr.name());
    }
    Some(props)
}

fn declarations<'i>(parser: &mut Parser<'i, '_>) -> Result<Properties, ParseError<'i, ()>> {
    let mut props = Properties::default();
    while !parser.is_exhausted() {
        if parser.try_parse(Parser::expect_semicolon).is_ok() {
            continue;
        }
        let name = parser.expect_ident()?.to_ascii_lowercase();
        parser.expect_colon()?;
        props.add(&name);
        parser.parse_until_before(Delimiter::Semicolon, |value| {
            scan(value, &mut |token| !matches!(token, Token::CurlyBracketBlock | Token::AtKeyword(_)), 0)
        })?;
    }
    Ok(props)
}

fn independent_stylesheet(css: &str) -> bool {
    if css.contains('\\') {
        return false;
    }
    let mut input = ParserInput::new(css);
    let mut parser = Parser::new(&mut input);
    let selector = |token: &Token<'_>| match token {
        Token::AtKeyword(_) | Token::Delim('+' | '~') => false,
        Token::Ident(name) | Token::Function(name) => {
            let name = name.to_ascii_lowercase();
            name != "has" && name != "empty"
                && !["nth-", "first-", "last-", "only-"].iter().any(|prefix| name.starts_with(prefix))
        }
        _ => true,
    };
    while !parser.is_exhausted() {
        if parser.parse_until_before(Delimiter::CurlyBracketBlock,
            |prelude| scan(prelude, &mut |token| selector(token), 0)).is_err()
            || parser.expect_curly_bracket_block().is_err()
            || !parser.parse_nested_block(declarations).ok().is_some_and(|p| !p.root_effect && !p.viewport_or_background)
        {
            return false;
        }
    }
    true
}

fn references_in_context(value: &str, in_context: &impl Fn(&str) -> bool) -> bool {
    if !value.as_bytes().windows(3).any(|bytes| bytes.eq_ignore_ascii_case(b"url")) && !value.contains('\\') {
        return true;
    }
    if value.contains('\\') {
        return false;
    }
    for (index, _) in value.match_indices("url") {
        if let Some(Ok(svgtypes::FilterValue::Url(id))) = svgtypes::FilterValueListParser::from(&value[index..]).next() {
            if !in_context(id) {
                return false;
            }
        }
    }
    let mut input = ParserInput::new(value);
    scan(&mut Parser::new(&mut input), &mut |token| match token {
        Token::UnquotedUrl(link) | Token::QuotedString(link) => link.trim().strip_prefix('#').is_none_or(in_context),
        _ => true,
    }, 0).is_ok()
}

fn scan<'i>(
    parser: &mut Parser<'i, '_>,
    accepts: &mut impl FnMut(&Token<'i>) -> bool,
    depth: u8,
) -> Result<(), ParseError<'i, ()>> {
    if depth >= 32 {
        return Err(parser.new_custom_error(()));
    }
    while !parser.is_exhausted() {
        let token = parser.next()?.clone();
        if token.is_parse_error() || !accepts(&token) {
            return Err(parser.new_custom_error(()));
        }
        if matches!(token, Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) {
            parser.parse_nested_block(|nested| scan(nested, accepts, depth + 1))?;
        }
    }
    Ok(())
}
