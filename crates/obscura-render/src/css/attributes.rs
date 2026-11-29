use cssparser::{Parser, ParserInput, Token};
use obscura_dom::tree::Node;

pub(super) fn referenced(value: &str) -> bool {
    value.contains('(') && value.as_bytes().windows(5).any(|part| part.eq_ignore_ascii_case(b"attr("))
}

pub(super) fn resolve(value: &str, node: &Node) -> Option<String> {
    let mut input = ParserInput::new(value);
    let mut tainted = false;
    let expanded = sequence(&mut Parser::new(&mut input), node, 0, &mut tainted)?;
    (!tainted || !contains_resource(&expanded)).then_some(expanded)
}

fn sequence(parser: &mut Parser, node: &Node, depth: u8, tainted: &mut bool) -> Option<String> {
    if depth >= 48 { return None; }
    let mut output = String::new();
    let mut boundary = false;
    loop {
        let start = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else { break };
        let attribute = matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("attr"));
        let storage;
        let part = if attribute {
            *tainted = true;
            parser.parse_nested_block(|p| {
                while p.next_including_whitespace_and_comments().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
            storage = super::registration::attribute_value(parser.slice_from(start), node, depth)?;
            storage.as_str()
        } else if let Some(close) = match &token {
            Token::Function(_) | Token::ParenthesisBlock => Some(')'),
            Token::SquareBracketBlock => Some(']'), Token::CurlyBracketBlock => Some('}'), _ => None,
        } {
            let prefix = parser.slice_from(start);
            let contents = parser.parse_nested_block(|p| sequence(p, node, depth + 1, tainted)
                .ok_or_else(|| p.new_custom_error::<(), ()>(()))).ok()?;
            storage = format!("{prefix}{contents}{close}");
            storage.as_str()
        } else { parser.slice_from(start) };
        if (attribute || boundary) && output.chars().next_back().zip(part.chars().next())
            .is_some_and(|(a, b)| super::css_substitution_boundary_merges(a, b)) {
            output.push(' ');
        }
        if output.len().checked_add(part.len())? > 1048576 { return None; }
        output.push_str(part);
        boundary = attribute;
    }
    Some(output)
}

fn contains_resource(text: &str) -> bool {
    fn nested(p: &mut Parser, depth: u8) -> bool {
        if depth >= 48 { return true; }
        while let Ok(token) = p.next().cloned() {
            match token {
                Token::UnquotedUrl(_) | Token::BadUrl(_) => return true,
                Token::Function(ref name) if matches!(name.to_ascii_lowercase().as_str(),
                    "url" | "src" | "image" | "image-set" | "-webkit-image-set") => return true,
                Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                    if p.parse_nested_block(|q| Ok::<_, cssparser::ParseError<'_, ()>>(nested(q, depth + 1))).unwrap_or(true) {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
    let mut input = ParserInput::new(text);
    nested(&mut Parser::new(&mut input), 0)
}
