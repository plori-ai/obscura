use super::{query_feature::{evaluate, Environment}, ContainerQueryTruth as Truth};
use cssparser::{Parser, ParserInput, Token};

struct ResultValue {
    text: String,
    truth: Truth,
}

fn truth(value: Option<bool>) -> Truth {
    match value { Some(true) => Truth::True, Some(false) => Truth::False, None => Truth::Unknown }
}

fn rest<'a>(p: &mut Parser<'a, '_>) -> &'a str {
    p.skip_whitespace();
    let start = p.position();
    while p.next_including_whitespace_and_comments().is_ok() {}
    p.slice_from(start).trim_end()
}

fn in_parens(p: &mut Parser, env: Environment, depth: u8) -> Option<ResultValue> {
    if depth >= 64 { return None; }
    match p.next().ok()?.clone() {
        Token::ParenthesisBlock => p.parse_nested_block(|q| {
            let start = q.state();
            if let Some(value) = condition(q, env, true, depth + 1).filter(|_| q.is_exhausted()) {
                return Ok(ResultValue { text: format!("({})", value.text), truth: value.truth });
            }
            q.reset(&start);
            let text = rest(q);
            let (css, value) = evaluate(text, env).map_or_else(|| (text.into(), None), |feature| (feature.css, feature.truth));
            Ok::<_, cssparser::ParseError<'_, ()>>(ResultValue { text: format!("({css})"), truth: truth(value) })
        }).ok(),
        Token::Function(name) => {
            let mut text = String::new();
            cssparser::serialize_identifier(&name, &mut text).ok()?;
            text.push('(');
            p.parse_nested_block(|q| {
                text.push_str(rest(q));
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
            text.push(')');
            Some(ResultValue { text, truth: Truth::Unknown })
        }
        _ => None,
    }
}

fn condition(p: &mut Parser, env: Environment, allow_or: bool, depth: u8) -> Option<ResultValue> {
    if p.try_parse(|q| q.expect_ident_matching("not")).is_ok() {
        let inner = in_parens(p, env, depth)?;
        return Some(ResultValue { text: format!("not {}", inner.text), truth: inner.truth.not() });
    }
    let mut result = in_parens(p, env, depth)?;
    let mut operator = None;
    while !p.is_exhausted() {
        let name = p.expect_ident().ok()?;
        let disjunction = if name.eq_ignore_ascii_case("and") { false }
            else if allow_or && name.eq_ignore_ascii_case("or") { true } else { return None };
        if operator.replace(disjunction).is_some_and(|old| old != disjunction) { return None; }
        let term = in_parens(p, env, depth)?;
        result.text.push_str(if disjunction { " or " } else { " and " });
        result.text.push_str(&term.text);
        result.truth = if disjunction { result.truth.or(term.truth) } else { result.truth.and(term.truth) };
    }
    Some(result)
}

fn query(p: &mut Parser, env: Environment) -> Option<ResultValue> {
    let start = p.state();
    if let Some(result) = condition(p, env, true, 0).filter(|_| p.is_exhausted()) { return Some(result); }
    p.reset(&start);
    let first = p.expect_ident_cloned().ok()?.to_ascii_lowercase();
    let (qualifier, medium) = if matches!(first.as_str(), "not" | "only") {
        (Some(first), p.expect_ident_cloned().ok()?.to_ascii_lowercase())
    } else { (None, first) };
    if matches!(medium.as_str(), "only" | "not" | "and" | "or" | "layer") { return None; }
    let mut text = String::new();
    if let Some(prefix) = &qualifier { text.push_str(prefix); text.push(' '); }
    cssparser::serialize_identifier(&medium, &mut text).ok()?;
    let mut matched = truth(Some(match medium.as_str() {
        "all" => true, "print" => env.media.is_print(), "screen" => !env.media.is_print(), _ => false,
    }));
    if !p.is_exhausted() {
        p.expect_ident_matching("and").ok()?;
        let condition = condition(p, env, false, 0)?;
        if !p.is_exhausted() { return None; }
        if medium == "all" && qualifier.is_none() { text.clear(); } else { text.push_str(" and "); }
        text.push_str(&condition.text);
        matched = matched.and(condition.truth);
    }
    if qualifier.as_deref() == Some("not") { matched = matched.not(); }
    Some(ResultValue { text, truth: matched })
}

pub(super) fn list(input: &str, env: Environment) -> (Vec<String>, bool) {
    let mut source = ParserInput::new(input);
    let mut parser = Parser::new(&mut source);
    if parser.is_exhausted() { return (Vec::new(), true); }
    let mut matched = false;
    let queries = parser.parse_comma_separated(|p| {
        let result = query(p, env).filter(|_| p.is_exhausted());
        if let Some(value) = result {
            matched |= value.truth == Truth::True;
            Ok(value.text)
        } else {
            rest(p);
            Ok::<_, cssparser::ParseError<'_, ()>>("not all".into())
        }
    }).unwrap_or_default();
    (queries, matched)
}
