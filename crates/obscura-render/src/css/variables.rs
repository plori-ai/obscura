mod cycles;
mod resolution;
pub(super) use resolution::resolve_declarations;
use cssparser::{Parser, ParserInput, Token};
use std::collections::{HashMap, HashSet};

pub(super) struct Declaration<'a> {
    pub name: std::borrow::Cow<'a, str>,
    pub value: &'a str,
    pub layer: Option<&'a super::LayerOrder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VariableSubstitutionSyntax { None, Valid, Invalid }

pub(crate) fn substitution_syntax(text: &str) -> VariableSubstitutionSyntax {
    if !may_substitute(text) { return VariableSubstitutionSyntax::None; }
    let mut input = ParserInput::new(text);
    let mut found = false;
    if !valid_tokens(&mut Parser::new(&mut input), true, 0, &mut found) { VariableSubstitutionSyntax::Invalid }
    else if found { VariableSubstitutionSyntax::Valid }
    else { VariableSubstitutionSyntax::None }
}

fn valid_tokens(p: &mut Parser, top: bool, depth: u8, found: &mut bool) -> bool {
    if depth >= 64 { return false; }
    while let Ok(token) = p.next().cloned() {
        if token.is_parse_error() || top && matches!(token, Token::Semicolon | Token::Delim('!')) { return false; }
        if matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("var")) {
            *found = true;
            if !p.parse_nested_block(|q| {
                let key = q.expect_ident_cloned()?;
                if !key.starts_with("--") { return Err(q.new_custom_error::<(), ()>(())); }
                if q.is_exhausted() { return Ok(key.len() > 2); }
                q.expect_comma()?;
                Ok(valid_tokens(q, true, depth + 1, found))
            }).unwrap_or(false) { return false; }
        } else if matches!(token, Token::Function(_) | Token::SquareBracketBlock | Token::CurlyBracketBlock | Token::ParenthesisBlock)
            && !p.parse_nested_block(|q| Ok::<_, cssparser::ParseError<'_, ()>>(valid_tokens(q, false, depth + 1, found))).unwrap_or(false) {
            return false;
        }
    }
    true
}

pub(super) fn collect<'a>(css: &'a str, layer: Option<&'a super::LayerOrder>, out: &mut Vec<Declaration<'a>>) {
    for decl in crate::style::split_declarations(css) {
        let Some((name, value)) = crate::style::declaration_parts(decl) else { continue };
        if name.starts_with("--") && name.len() > 2 {
            if value.bytes().any(|c| matches!(c, b'!' | b';' | b'(' | b')' | b']' | b'}')) {
                let mut input = ParserInput::new(value);
                if !valid_tokens(&mut Parser::new(&mut input), true, 0, &mut false) { continue; }
            }
            out.push(Declaration { name, value: value.trim(), layer });
        }
    }
}

pub(super) fn may_substitute(text: &str) -> bool {
    text.contains("var(") || text.contains('(') && (text.contains('\\') ||
        text.as_bytes().windows(4).any(|s| s.eq_ignore_ascii_case(b"var(")))
}

pub(super) fn expand(text: &str, values: &HashMap<String, String>, depth: u8) -> Option<String> {
    expand_value(text, values, depth, &mut HashSet::new(), &mut 1048576)
}

fn expand_value(text: &str, values: &HashMap<String, String>, depth: u8, path: &mut HashSet<String>, budget: &mut usize) -> Option<String> {
    substitute(text, depth, budget, &mut |name, depth, budget| {
        let value = values.get(name)?;
        if !path.insert(name.to_owned()) { return None; }
        let result = expand_value(value, values, depth, path, budget);
        path.remove(name);
        result
    })
}

fn substitute(text: &str, depth: u8, budget: &mut usize,
    lookup: &mut impl FnMut(&str, u8, &mut usize) -> Option<String>) -> Option<String> {
    if depth >= 64 { return None; }
    if !may_substitute(text) { return Some(text.to_owned()); }
    let mut input = ParserInput::new(text);
    tokens(&mut Parser::new(&mut input), depth, budget, lookup)
}

fn tokens(p: &mut Parser, depth: u8, budget: &mut usize,
    lookup: &mut impl FnMut(&str, u8, &mut usize) -> Option<String>) -> Option<String> {
    if depth >= 64 { return None; }
    let mut out = String::new();
    let mut boundary = false;
    loop {
        let start = p.position();
        let Ok(token) = p.next_including_whitespace_and_comments().cloned() else { break };
        *budget = budget.checked_sub(1)?;
        let variable = matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("var"));
        let replacement;
        let text = if variable {
            replacement = p.parse_nested_block(|q| {
                let name = q.expect_ident_cloned()?;
                if !name.starts_with("--") { return Err(q.new_custom_error(())); }
                let fallback = if q.is_exhausted() { None } else {
                    q.expect_comma()?;
                    let start = q.position();
                    while q.next_including_whitespace_and_comments().is_ok() {}
                    Some(q.slice_from(start).trim())
                };
                lookup(&name, depth + 1, budget)
                    .or_else(|| substitute(fallback?, depth + 1, budget, lookup))
                    .ok_or_else(|| q.new_custom_error::<(), ()>(()))
            }).ok()?;
            &replacement
        } else if let Some(close) = match token {
            Token::Function(_) | Token::ParenthesisBlock => Some(')'),
            Token::SquareBracketBlock => Some(']'), Token::CurlyBracketBlock => Some('}'), _ => None,
        } {
            let prefix = p.slice_from(start);
            let inner = p.parse_nested_block(|q| tokens(q, depth + 1, budget, lookup)
                .ok_or_else(|| q.new_custom_error::<(), ()>(()))).ok()?;
            replacement = format!("{prefix}{inner}{close}");
            &replacement
        } else { p.slice_from(start) };
        if (variable || boundary) && out.chars().next_back().zip(text.chars().next())
            .is_some_and(|(l,r)| super::css_substitution_boundary_merges(l,r)) {
            out.push(' ');
        }
        if text.len() > 1048576usize.saturating_sub(out.len()) { return None; }
        out.push_str(text);
        boundary = variable;
    }
    Some(out)
}
