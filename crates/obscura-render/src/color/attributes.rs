use cssparser::{Parser, ParserInput, Token};

use super::{CssColor, ResultAt, BLACK};

pub(crate) fn consumes_color(name: &str) -> bool {
    ["color", "background-color", "-webkit-text-fill-color", "caret-color", "column-rule-color"]
        .iter().any(|property| name.eq_ignore_ascii_case(property))
}

pub(crate) fn contains(value: &str) -> bool {
    value.as_bytes().windows(5).any(|part| part.eq_ignore_ascii_case(b"attr("))
}

pub(crate) fn substitute(value: &str, attribute: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut input = ParserInput::new(value);
    Parser::new(&mut input).parse_entirely(|p| tokens(p, &attribute, 0)).ok()
}

fn tokens<'i>(p: &mut Parser<'i, '_>, attribute: &impl Fn(&str) -> Option<String>, depth: u8) -> ResultAt<'i, String> {
    if depth > 48 { return Err(p.new_custom_error(())); }
    let mut text = String::new();
    while !p.is_exhausted() {
        let start = p.position();
        let token = p.next_including_whitespace_and_comments()?.clone();
        if matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("attr")) {
            let replacement = p.parse_nested_block(|p| {
                let name = p.expect_ident_cloned()?;
                let typed = if p.try_parse(|p| p.expect_function_matching("type")).is_ok() {
                    p.parse_nested_block(|p| {
                        p.expect_delim('<')?;
                        p.expect_ident_matching("color")?;
                        p.expect_delim('>')?;
                        Ok::<_, cssparser::ParseError<'_, ()>>(())
                    })?;
                    true
                } else {
                    let _ = p.try_parse(|p| p.expect_ident_matching("raw-string"));
                    false
                };
                let has_fallback = p.try_parse(|p| p.expect_comma()).is_ok();
                if !has_fallback { p.expect_exhausted()?; }
                let result = match attribute(&name) {
                    Some(value) if !typed => {
                        let mut quoted = String::new();
                        cssparser::serialize_string(&value, &mut quoted).unwrap();
                        Ok(quoted)
                    }
                    Some(value) if CssColor::parse(&value, false, BLACK).is_some() => Ok(value),
                    _ if has_fallback => return tokens(p, attribute, depth + 1),
                    _ => return Err(p.new_custom_error(())),
                };
                while p.next_including_whitespace_and_comments().is_ok() {}
                result
            })?;
            text.push(' ');
            text.push_str(&replacement);
            text.push(' ');
        } else {
            text.push_str(p.slice_from(start));
            let close = match token {
                Token::Function(_) | Token::ParenthesisBlock => ')',
                Token::SquareBracketBlock => ']',
                Token::CurlyBracketBlock => '}',
                _ => continue,
            };
            text.push_str(&p.parse_nested_block(|p| tokens(p, attribute, depth + 1))?);
            text.push(close);
        }
    }
    Ok(text)
}
