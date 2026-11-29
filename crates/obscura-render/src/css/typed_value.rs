use cssparser::{Parser, ParserInput, Token};

#[derive(serde::Serialize)]
pub enum Component {
    Keyword(String, String),
    Unit(f32, String, String),
    Function(String, String, Vec<Component>),
    Text(String),
}

fn components(parser: &mut Parser<'_, '_>, depth: u8) -> Option<Vec<Component>> {
    if depth >= 64 { return None; }
    let mut values = Vec::new();
    loop {
        let start = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else { break };
        let value = match token {
            Token::Ident(name) => Component::Keyword(name.to_string(), parser.slice_from(start).into()),
            Token::Number { value, .. } => Component::Unit(value, "number".into(), parser.slice_from(start).into()),
            Token::Dimension { value, unit, .. } => Component::Unit(value, unit.to_string(), parser.slice_from(start).into()),
            Token::Percentage { unit_value, .. } => Component::Unit(unit_value * 100.0, "percent".into(), parser.slice_from(start).into()),
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                let name = match token {
                    Token::Function(name) => name.to_ascii_lowercase(),
                    Token::ParenthesisBlock => "(".into(),
                    Token::SquareBracketBlock => "[".into(),
                    _ => "{".into(),
                };
                let children = parser.parse_nested_block(|p| {
                    components(p, depth + 1).ok_or_else(|| p.new_custom_error::<(), ()>(()))
                }).ok()?;
                Component::Function(name, parser.slice_from(start).into(), children)
            }
            _ => Component::Text(parser.slice_from(start).into()),
        };
        values.push(value);
    }
    Some(values)
}

pub fn parse(text: &str) -> Option<Vec<Component>> {
    let mut input = ParserInput::new(text);
    components(&mut Parser::new(&mut input), 0)
}
