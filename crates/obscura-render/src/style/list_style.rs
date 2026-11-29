use cssparser::{Parser, ParserInput, Token};

pub(super) fn parts(value: &str) -> Option<[String; 3]> {
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let (mut position, mut image, mut kind) = (None, None, None);
    let mut none = 0;
    while !parser.is_exhausted() {
        parser.skip_whitespace();
        let start = parser.position();
        if matches!(parser.next().ok()?, Token::Function(_)) {
            parser.parse_nested_block(|args| {
                while args.next_including_whitespace_and_comments().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
        }
        let part = parser.slice_from(start).trim();
        let lower = part.to_ascii_lowercase();
        if lower == "none" {
            none += 1;
        } else if position.is_none() && matches!(lower.as_str(), "inside" | "outside") {
            position = Some(lower);
        } else if let Some(css) = super::image_values::image(part, None) {
            if image.replace(css).is_some() { return None; }
        } else {
            let css = crate::css::counter_style::type_name(part)?;
            if kind.replace(css).is_some() { return None; }
        }
    }
    if none > usize::from(image.is_none()) + usize::from(kind.is_none())
        || none == 0 && position.is_none() && image.is_none() && kind.is_none() {
        return None;
    }
    Some([position.unwrap_or_else(|| "outside".into()), image.unwrap_or_else(|| "none".into()),
        kind.unwrap_or_else(|| if none > 0 { "none".into() } else { "disc".into() })])
}

pub(super) fn serialize([position, image, kind]: [&str; 3]) -> String {
    let mut values = Vec::with_capacity(3);
    if position != "outside" || matches!(kind, "inside" | "outside") { values.push(position); }
    if image != "none" { values.push(image); }
    if kind != "disc" { values.push(kind); }
    if values.is_empty() { position.into() } else { values.join(" ") }
}
