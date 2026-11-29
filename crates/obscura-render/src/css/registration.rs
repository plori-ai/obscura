use crate::style::math::{Calculation, Grammar, NumericContext};
use cssparser::{Parser, ParserInput, Token};
use obscura_dom::tree::RegisteredCustomProperty;

fn css_wide(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer")
}

pub(super) fn identifier(value: &str) -> Option<String> {
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let name = parser.expect_ident_cloned().ok()?;
    parser.is_exhausted().then(|| name.to_string())
}

fn base_syntax(component: &str) -> (&str, Option<char>) {
    if let Some(base) = component.strip_suffix('#') { (base, Some('#')) }
    else if let Some(base) = component.strip_suffix('+') { (base, Some('+')) }
    else { (component, None) }
}

fn valid_component(component: &str) -> bool {
    let (base, multiplier) = base_syntax(component.trim());
    match base {
        "<length>" | "<number>" | "<percentage>" | "<length-percentage>" | "<color>" | "<image>"
        | "<url>" | "<integer>" | "<angle>" | "<time>" | "<resolution>" | "<transform-function>"
        | "<custom-ident>" | "<string>" => true,
        "<transform-list>" => multiplier.is_none(),
        _ => identifier(base).is_some_and(|name| !base.ends_with(char::is_whitespace)
            && !css_wide(&name) && !name.eq_ignore_ascii_case("default")),
    }
}

fn font_relative(unit: &str) -> bool {
    matches!(unit, "em" | "rem" | "ex" | "rex" | "cap" | "rcap" | "ch" | "rch" | "ic" | "ric" | "lh" | "rlh")
}

fn length_unit(unit: &str) -> bool {
    font_relative(unit) || matches!(unit, "px" | "in" | "cm" | "mm" | "q" | "pt" | "pc")
        || ["v", "sv", "lv", "dv", "cq"].iter().any(|prefix| unit.strip_prefix(prefix)
            .is_some_and(|axis| matches!(axis, "w" | "h" | "i" | "b" | "min" | "max")))
}

fn consume(parser: &mut Parser<'_, '_>, token: &Token<'_>, initial: bool, depth: u8) -> Option<()> {
    if depth == 64 || token.is_parse_error() { return None; }
    match token {
        Token::Semicolon | Token::Delim('!') if depth == 0 => return None,
        Token::Dimension { unit, .. } if initial && (font_relative(&unit.to_ascii_lowercase()) || unit.to_ascii_lowercase().starts_with("cq")) => return None,
        Token::Function(name) if name.eq_ignore_ascii_case("var") || initial && matches!(name.to_ascii_lowercase().as_str(), "env" | "attr" | "sibling-index" | "sibling-count") => return None,
        Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
            parser.parse_nested_block(|p| {
                while let Ok(t) = p.next().cloned() {
                    consume(p, &t, initial, depth + 1).ok_or_else(|| p.new_custom_error::<(), ()>(()))?;
                }
                Ok(())
            }).ok()?;
        }
        _ => {}
    }
    Some(())
}

fn components(value: &str, initial: bool) -> Option<Vec<&str>> {
    let mut source = ParserInput::new(value);
    let mut parser = Parser::new(&mut source);
    let mut parts = Vec::new();
    loop {
        parser.skip_whitespace();
        let start = parser.position();
        let Ok(t) = parser.next().cloned() else { break };
        consume(&mut parser, &t, initial, 0)?;
        parts.push(parser.slice_from(start));
    }
    Some(parts)
}

fn numeric_grammar(syntax: &str) -> Option<Grammar> {
    Some(match syntax {
        "<number>" => Grammar::Number, "<integer>" => Grammar::Integer,
        "<length>" => Grammar::Length, "<length-percentage>" => Grammar::LengthPercent,
        "<percentage>" => Grammar::Percent, "<angle>" => Grammar::Angle,
        "<time>" => Grammar::Time, "<resolution>" => Grammar::Resolution,
        _ => return None,
    })
}

fn scalar(base: &str, text: &str) -> bool {
    let mut source = ParserInput::new(text);
    let mut parser = Parser::new(&mut source);
    let Ok(t) = parser.next() else { return false };
    match (base, t) {
        ("<string>", Token::QuotedString(_)) | ("<url>", Token::UnquotedUrl(_)) => true,
        ("<url>", Token::Function(name)) if name.eq_ignore_ascii_case("url") => {
            parser.parse_nested_block(|p| p.expect_string().map(|_| ()).map_err(cssparser::ParseError::<()>::from))
                .is_ok()
        }
        (_, Token::Function(_)) if numeric_grammar(base).is_some() => Calculation::parse(text, numeric_grammar(base).unwrap()).is_some(),
        ("<integer>", Token::Number {int_value, ..}) => int_value.is_some(),
        ("<number>", Token::Number {value, ..}) => value.is_finite(),
        ("<length>" | "<length-percentage>", Token::Number { value, .. }) => *value == 0.0,
        ("<percentage>" | "<length-percentage>", Token::Percentage {unit_value, ..}) => unit_value.is_finite(),
        ("<length>" | "<length-percentage>", Token::Dimension {value, unit, ..}) => {
            value.is_finite() && length_unit(&unit.to_ascii_lowercase())
        }
        ("<angle>", Token::Dimension {unit, ..}) => matches!(unit.to_ascii_lowercase().as_str(), "deg" | "grad" | "rad" | "turn"),
        ("<time>", Token::Dimension {unit, ..}) => matches!(unit.to_ascii_lowercase().as_str(), "s" | "ms"),
        ("<resolution>", Token::Dimension {unit, value, ..}) => *value >= 0.0
            && matches!(unit.to_ascii_lowercase().as_str(), "dppx" | "x" | "dpi" | "dpcm"),
        ("<color>", _) => crate::style::parse_color(text).is_some(),
        ("<image>", _) => text != "none" && crate::style::supports_declaration("background-image", text),
        ("<transform-function>" | "<transform-list>", Token::Function(_)) => crate::style::supports_declaration("transform", text),
        ("<custom-ident>", Token::Ident(name)) => !css_wide(name) && !name.eq_ignore_ascii_case("default"),
        (_, Token::Ident(name)) if !base.starts_with('<') => identifier(base).as_deref() == Some(name.as_ref()),
        _ => false,
    }
}

fn matches_component(syntax: &str, parts: &[&str]) -> bool {
    let (base, multiplier) = base_syntax(syntax.trim());
    if parts.is_empty() { return false; }
    match multiplier {
        Some('#') => parts.len() % 2 == 1 && parts.iter().enumerate().all(|(i, part)| {
            if i % 2 == 1 { *part == "," } else { scalar(base, part) }
        }),
        Some('+') => parts.iter().all(|part| scalar(base, part)),
        _ if base == "<transform-list>" => parts.iter().all(|part| scalar(base, part)),
        _ => parts.len() == 1 && scalar(base, parts[0]),
    }
}

pub(super) fn value_syntax<'a>(syntax: &'a str, value: &str) -> Option<&'a str> {
    if syntax.trim() == "*" { return Some("*"); }
    let parts = components(value, false)?;
    syntax.split('|').map(str::trim).find(|component| matches_component(component, &parts))
}

pub fn descriptors(source: &str, inherits: bool, initial: Option<&str>) -> Option<RegisteredCustomProperty> {
    let syntax = source.trim();
    if syntax != "*" && (!syntax.split('|').all(valid_component) || initial.is_none()) { return None; }
    if let Some(value) = initial {
        let parts = components(value, syntax != "*")?;
        if css_wide(value.trim())
            || (syntax != "*" && !syntax.split('|').any(|s| matches_component(s, &parts))) { return None; }
    }
    Some(RegisteredCustomProperty { syntax: source.into(), inherits, initial_value: initial.map(String::from) })
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AnimatedList {
    syntax: String,
    comma: bool,
    pub(super) items: Vec<super::AnimationValue>,
}

impl AnimatedList {
    pub(super) fn compatible(&self, other: &Self) -> bool {
        self.syntax == other.syntax && self.comma == other.comma && self.items.len() == other.items.len()
    }

    pub(super) fn combine(&self, other: &Self,
        f: impl Fn(&super::AnimationValue, &super::AnimationValue) -> super::AnimationValue) -> Self {
        Self { syntax: self.syntax.clone(), comma: self.comma,
            items: self.items.iter().zip(&other.items).map(|(a,b)| f(a,b)).collect() }
    }

    pub(super) fn serialize(self, style: &crate::LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
        let values = self.items.into_iter().map(|v| animation_text(&self.syntax, v, style, root, viewport))
            .collect::<Option<Vec<_>>>()?;
        Some(values.join(if self.comma { ", " } else { " " }))
    }
}

pub(super) fn attribute_value(value: &str, node: &obscura_dom::tree::Node, depth: u8) -> Option<String> {
    if depth >= 32 { return None; }
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    parser.expect_function_matching("attr").ok()?;
    let result = parser.parse_nested_block(|p| {
        let name = p.expect_ident_cloned()?;
        let syntax = if p.try_parse(|q| q.expect_function_matching("type")).is_ok() {
            Some(p.parse_nested_block(|q| {
                let start = q.position();
                while q.next().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(q.slice_from(start).trim())
            })?)
        } else { None };
        let unit = if syntax.is_some() { None }
            else if let Ok(ident) = p.try_parse(|q| q.expect_ident_cloned()) {
                let unit = ident.to_ascii_lowercase();
                if unit == "raw-string" { None }
                else if length_unit(&unit) || matches!(unit.as_str(), "number" | "deg" | "grad" | "rad" | "turn" | "s" | "ms" | "dpi" | "dpcm" | "dppx" | "hz" | "khz" | "fr") { Some(unit) }
                else { return Err(p.new_custom_error::<(), ()>(())); }
            } else if p.try_parse(|q| q.expect_delim('%')).is_ok() { Some(String::from("%")) }
            else { None };
        let fallback = if p.is_exhausted() { None } else {
            p.expect_comma()?;
            let start = p.position();
            while p.next().is_ok() {}
            Some(p.slice_from(start).trim())
        };
        let replacement = node.get_attribute(&name).and_then(|text| {
            if let Some(unit) = unit.as_deref() {
                let mut input = ParserInput::new(text);
                let mut parser = Parser::new(&mut input);
                let n = parser.expect_number().ok()?;
                if !n.is_finite() || !parser.is_exhausted() { return None; }
                Some(format!("{n}{}", if unit == "number" { "" } else { unit }))
            } else if let Some(syntax) = syntax {
                value_syntax(syntax, text).map(|_| text.trim().to_owned())
            } else {
                let mut quoted = String::new();
                cssparser::serialize_string(text, &mut quoted).ok()?;
                Some(quoted)
            }
        }).or_else(|| fallback.map(str::to_owned)).or_else(|| (syntax.is_none() && unit.is_none()).then(|| String::from("\"\"")))
          .ok_or_else(|| p.new_custom_error::<(), ()>(()))?;
        if replacement.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("attr(")) {
            attribute_value(&replacement, node, depth + 1).ok_or_else(|| p.new_custom_error(()))
        } else { Ok(replacement) }
    }).ok()?;
    parser.expect_exhausted().ok()?;
    Some(result)
}

fn numeric_context(style: &crate::LayoutStyle, root: f32, viewport: (f32, f32)) -> NumericContext {
    NumericContext { font: style.font_size.unwrap_or(16.), root, viewport, container: None, line: None }
}

pub(super) fn computed(syntax: &str, text: &str, style: &crate::LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    if syntax == "*" { return Some(text.to_owned()); }
    let component = value_syntax(syntax, text)?;
    let (base, multiplier) = base_syntax(component);
    let scalar = |value: &str| {
        if let Some(grammar) = numeric_grammar(base) {
            if matches!(grammar, Grammar::Length | Grammar::LengthPercent) && value.parse::<f32>() == Ok(0.) {
                return Some("0px".into());
            }
            return Calculation::parse(value, grammar)?.css(Some(numeric_context(style, root, viewport)));
        }
        let mut input = ParserInput::new(value);
        let mut parser = Parser::new(&mut input);
        let mut output = String::new();
        match base {
            "<string>" => cssparser::serialize_string(parser.expect_string().ok()?, &mut output).ok()?,
            "<custom-ident>" => cssparser::serialize_identifier(parser.expect_ident().ok()?, &mut output).ok()?,
            _ => return animation_text(base, animation_value(base, value, style, root, viewport)?, style, root, viewport),
        }
        Some(output)
    };
    if let Some(multiplier) = multiplier {
        let list = components(text, false)?.into_iter().filter(|part| *part != ",")
            .map(scalar).collect::<Option<Vec<_>>>()?;
        return Some(list.join(if multiplier == '#' { ", " } else { " " }));
    }
    scalar(text)
}

pub(super) fn animation_text(syntax: &str, value: super::AnimationValue, style: &crate::LayoutStyle,
    root: f32, viewport: (f32, f32)) -> Option<String> {
    use super::AnimationValue;
    match value {
        AnimationValue::RegisteredList(list) => list.serialize(style, root, viewport),
        AnimationValue::Length(length) => super::composition::length_text(&length)
            .and_then(|v| crate::style::computed_animation_length(&v, style, root, viewport)),
        AnimationValue::Number(n) if syntax == "<angle>" => Some(format!("{n}deg")),
        AnimationValue::Number(ms) if syntax == "<time>" => Some(format!("{}s", ms / 1000.0)),
        AnimationValue::Number(n) if syntax == "<resolution>" => Some(format!("{n}dppx")),
        AnimationValue::Number(n) if syntax == "<integer>" => Some((n + 0.5).floor().to_string()),
        value => super::composition::value_css("", value),
    }
}

pub(super) fn animation_value(syntax: &str, text: &str, style: &crate::LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<super::AnimationValue> {
    use super::{AnimatedLength, AnimationValue};
    let component = value_syntax(syntax, text)?;
    if let Some(base) = component.strip_suffix(['+', '#']) {
        let items = components(text, false)?.into_iter().filter(|part| *part != ",")
            .map(|part| animation_value(base, part, style, root, viewport)).collect::<Option<Vec<_>>>()?;
        return Some(AnimationValue::RegisteredList(AnimatedList {
            syntax: base.into(), comma: component.ends_with('#'), items,
        }));
    }
    if let Some(grammar) = numeric_grammar(component) {
        if matches!(grammar, Grammar::Length | Grammar::LengthPercent) && text.parse::<f32>() == Ok(0.) {
            return Some(AnimationValue::Length(AnimatedLength::Dimension(crate::Dimension::Px(0.))));
        }
        let expression = Calculation::parse(text, grammar)?;
        let metrics = numeric_context(style, root, viewport);
        return Some(match grammar {
            Grammar::Length | Grammar::LengthPercent | Grammar::Percent =>
                AnimationValue::Length(AnimatedLength::Expression(expression.css(Some(metrics))?)),
            Grammar::Time => AnimationValue::Number((expression.resolve(metrics, None)? * 1000.) as f32),
            _ => AnimationValue::Number(expression.resolve(metrics, None)? as f32),
        });
    }
    Some(match component {
        "<color>" => AnimationValue::Color(crate::color::CssColor::parse(text, style.color_scheme_dark, style.color.unwrap_or(crate::color::BLACK))?),
        _ => AnimationValue::Keyword(Some(text.to_owned())),
    })
}
