use crate::ContainerType;
use cssparser::{Parser, ParserInput};

impl ContainerType {
    pub(crate) fn css(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::InlineSize => "inline-size",
            Self::Size => "size",
        }
    }
}

fn reset(value: &str) -> bool {
    matches!(value.trim().to_ascii_lowercase().as_str(), "initial" | "unset" | "revert" | "revert-layer")
}

fn kind(input: &mut Parser) -> Option<ContainerType> {
    match input.expect_ident_cloned().ok()?.to_ascii_lowercase().as_str() {
        "normal" => Some(ContainerType::Normal),
        "inline-size" => Some(ContainerType::InlineSize),
        "size" => Some(ContainerType::Size),
        _ => None,
    }
}

fn names(input: &mut Parser) -> Option<Vec<String>> {
    let mut ident = input.expect_ident_cloned().ok()?;
    if ident.eq_ignore_ascii_case("none") { return Some(Vec::new()); }
    let mut result = Vec::new();
    loop {
        if crate::css::is_reserved_container_custom_ident(&ident.to_ascii_lowercase()) { return None; }
        result.push(ident.to_string());
        let Ok(next) = input.try_parse(|p| p.expect_ident_cloned()) else { return Some(result); };
        ident = next;
    }
}

pub(super) fn parse_container_type(value: &str) -> Option<ContainerType> {
    if reset(value) { return Some(ContainerType::Normal); }
    let mut source = ParserInput::new(value);
    let mut input = Parser::new(&mut source);
    let ty = kind(&mut input)?;
    input.is_exhausted().then_some(ty)
}

pub(super) fn parse_container_names(value: &str) -> Option<Vec<String>> {
    if reset(value) { return Some(Vec::new()); }
    let mut source = ParserInput::new(value);
    let mut input = Parser::new(&mut source);
    let ids = names(&mut input)?;
    input.is_exhausted().then_some(ids)
}

pub(super) fn parse_container_shorthand(value: &str) -> Option<(Vec<String>, ContainerType)> {
    if reset(value) { return Some((Vec::new(), ContainerType::Normal)); }
    let mut source = ParserInput::new(value);
    let mut input = Parser::new(&mut source);
    let ids = names(&mut input)?;
    let ty = if input.try_parse(|p| p.expect_delim('/')).is_ok() {
        kind(&mut input)?
    } else {
        ContainerType::Normal
    };
    input.is_exhausted().then_some((ids, ty))
}

pub(crate) fn container_names_css(names: &[String]) -> String {
    if names.is_empty() { return "none".to_owned(); }
    let mut result = String::new();
    for name in names {
        if !result.is_empty() { result.push(' '); }
        cssparser::serialize_identifier(name, &mut result).unwrap();
    }
    result
}
