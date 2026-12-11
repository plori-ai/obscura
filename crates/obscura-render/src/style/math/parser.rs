use cssparser::{Parser, ParserInput, Token};

use super::{Expr, Function};

#[derive(Clone, Copy)]
pub(super) enum Mode<'a> { Calculation, Fallback, Size, Channels(&'a dyn Fn(&str) -> Option<Expr>) }


pub(super) fn parse(value: &str, fallback: bool) -> Option<Expr> {
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    let mode = if fallback { Mode::Fallback } else { Mode::Calculation };
    let expr = atom(&mut p, 0, mode)?;
    p.expect_exhausted().ok()?;
    Some(expr)
}

pub(super) fn numeric_token(token: &Token, spelling: &str) -> Option<(f64, String)> {
    let (unit, fallback) = match token {
        Token::Number { value, .. } => ("", f64::from(*value)),
        Token::Percentage { unit_value, .. } => ("%", f64::from(*unit_value) * 100.),
        Token::Dimension { value, unit, .. } => (unit.as_ref(), f64::from(*value)),
        _ => return None,
    };
    let number = spelling.strip_suffix(unit).and_then(|text| text.parse().ok()).unwrap_or(fallback);
    Some((super::clamp_numeric(number, f64::from(f32::MAX)), unit.to_ascii_lowercase()))
}

pub(super) fn numeric_literal(text: &str) -> Option<(f64, String)> {
    let mut input = ParserInput::new(text);
    let mut p = Parser::new(&mut input);
    p.skip_whitespace();
    let start = p.position();
    let token = p.next().ok()?.clone();
    let literal = numeric_token(&token, p.slice_from(start))?;
    p.expect_exhausted().ok()?;
    Some(literal)
}

pub(super) fn atom(p: &mut Parser, depth: usize, mode: Mode<'_>) -> Option<Expr> {
    if depth >= super::super::MAX_CSS_MATH_NESTING { return None; }
    p.skip_whitespace();
    let start = p.position();
    match p.next().ok()?.clone() {
        ref token @ (Token::Number { .. } | Token::Percentage { .. } | Token::Dimension { .. }) => {
            let (n, unit) = numeric_token(token, p.slice_from(start))?;
            Expr::literal(n, &unit)
        }
        Token::Ident(name) if matches!(mode, Mode::Size) && name.eq_ignore_ascii_case("size") => Some(Expr::Size),
        Token::Ident(name) => {
            if let Mode::Channels(channel) = mode {
                if let Some(expr) = channel(&name) { return Some(expr); }
            }
            Expr::literal(match name.to_ascii_lowercase().as_str() {
                "pi" => std::f64::consts::PI, "e" => std::f64::consts::E,
                "nan" => f64::NAN, "infinity" => f64::INFINITY, "-infinity" => f64::NEG_INFINITY,
                _ => return None,
            }, "")
        }
        t @ (Token::Function(_) | Token::ParenthesisBlock) => {
            let name = if let Token::Function(s) = t { s.to_ascii_lowercase() } else { "calc".into() };
            p.parse_nested_block(|q| {
                call(q, &name, depth + 1, mode).ok_or_else(|| q.new_custom_error::<(), ()>(()))
            }).ok()
        }
        _ => None,
    }
}

pub(super) fn call(p: &mut Parser, name: &str, depth: usize, mode: Mode<'_>) -> Option<Expr> {
    if name == "sibling-index" || name == "sibling-count" {
        p.expect_exhausted().ok()?;
        return Some(if name == "sibling-index" { Expr::SiblingIndex } else { Expr::SiblingCount });
    }
    if name == "calc" { return sum(p, depth, mode); }
    if name == "var" && matches!(mode, Mode::Fallback) {
        if !p.expect_ident().ok()?.starts_with("--") { return None; }
        p.expect_comma().ok()?;
        return atom(p, depth, mode);
    }
    let mut f = Function::parse(name)?;
    if let Function::Round(_) = f {
        if let Ok(mode) = p.try_parse(|q| {
            let mode = match q.expect_ident()?.to_ascii_lowercase().as_str() {
                "nearest" => "nearest", "up" => "up", "down" => "down", "to-zero" => "to-zero",
                _ => return Err(q.new_custom_error::<(), ()>(())),
            };
            q.expect_comma()?;
            Ok(mode)
        }) { f = Function::Round(mode); }
    }
    let args = p.parse_comma_separated(|q| {
        if f == Function::Clamp && q.try_parse(|q| q.expect_ident_matching("none")).is_ok() {
            return Ok(Expr::None);
        }
        sum(q, depth, mode).ok_or_else(|| q.new_custom_error::<(), ()>(()))
    }).ok()?;
    Some(Expr::Call(f, args))
}

pub(super) fn sum(p: &mut Parser, depth: usize, mode: Mode<'_>) -> Option<Expr> {
    let first = product(p, depth, mode)?;
    let mut terms = Vec::new();
    while let Ok(subtract) = p.try_parse(|q| {
        q.expect_whitespace()?;
        let subtract = match q.next()? {
            Token::Delim('+') => false,
            Token::Delim('-') => true,
            _ => return Err(q.new_custom_error::<(), ()>(())),
        };
        q.expect_whitespace()?;
        Ok(subtract)
    }) {
        terms.push((subtract, product(p, depth, mode)?));
    }
    if terms.is_empty() { Some(first) } else {
        terms.insert(0, (false, first));
        Some(Expr::Sum(terms))
    }
}

fn product(p: &mut Parser, depth: usize, mode: Mode<'_>) -> Option<Expr> {
    let first = atom(p, depth, mode)?;
    let mut factors = Vec::new();
    while let Ok(inverse) = p.try_parse(|q| match q.next()? {
        Token::Delim('*') => Ok(false),
        Token::Delim('/') => Ok(true),
        _ => Err(q.new_custom_error::<(), ()>(())),
    }) {
        factors.push((inverse, atom(p, depth, mode)?));
    }
    if factors.is_empty() { Some(first) } else {
        factors.insert(0, (false, first));
        Some(Expr::Product(factors))
    }
}
