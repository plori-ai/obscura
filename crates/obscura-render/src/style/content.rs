use super::gradient::Context;
use cssparser::{Parser, ParserInput, Token};

pub(crate) enum Item {
    Text(String),
    Image(String),
    Attribute(String),
    Quote(String),
    Counter { name: String, separator: Option<String>, style: String },
}

pub(crate) struct List {
    pub(crate) visual: Vec<Item>,
    alt: Vec<Item>,
}

fn quoted(text: &str) -> String {
    let mut css = String::new();
    cssparser::serialize_string(text, &mut css).unwrap();
    css
}

fn arguments<'i>(parser: &mut Parser<'i, '_>) -> Option<&'i str> {
    parser.parse_nested_block(|inner| {
        let start = inner.position();
        while inner.next_including_whitespace_and_comments().is_ok() {}
        Ok::<_, cssparser::ParseError<'_, ()>>(inner.slice_from(start))
    }).ok()
}

impl Item {
    fn counter(fn_name: &str, args: &str) -> Option<Self> {
        let mut input = ParserInput::new(args);
        let mut p = Parser::new(&mut input);
        let name = p.expect_ident_cloned().ok()?.to_string();
        if matches!(name.to_ascii_lowercase().as_str(),
            "none" | "default" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule") {
            return None;
        }
        let separator = if fn_name == "counters" {
            p.expect_comma().ok()?;
            Some(p.expect_string_cloned().ok()?.to_string())
        } else { None };
        let style = if p.is_exhausted() { "decimal".into() } else {
            p.expect_comma().ok()?;
            p.skip_whitespace();
            let start = p.position();
            while p.next().is_ok() {}
            let style = crate::css::counter_style::type_name(p.slice_from(start))?;
            if style.starts_with('"') { return None; }
            style
        };
        Some(Self::Counter { name, separator, style })
    }

    fn parse(p: &mut Parser<'_, '_>, alt: bool, context: Option<Context>) -> Option<Self> {
        p.skip_whitespace();
        let start = p.position();
        match p.next().ok()?.clone() {
            Token::QuotedString(text) => Some(Self::Text(text.to_string())),
            Token::Ident(keyword) if !alt => {
                let name = keyword.to_ascii_lowercase();
                matches!(name.as_str(), "open-quote" | "close-quote" | "no-open-quote" | "no-close-quote")
                    .then_some(Self::Quote(name))
            }
            Token::Function(name) => {
                let args = arguments(p)?;
                match name.to_ascii_lowercase().as_str() {
                    kind @ ("counter" | "counters") => Self::counter(kind, args),
                    "attr" => {
                        let mut input = ParserInput::new(args);
                        Parser::new(&mut input).expect_ident().ok()?;
                        Some(Self::Attribute(p.slice_from(start).into()))
                    }
                    _ if !alt => {
                        let css = format!("{name}({args})");
                        super::image_values::image(&css, context).map(Self::Image)
                    }
                    _ => None,
                }
            }
            Token::UnquotedUrl(_) if !alt => super::image_values::url(p.slice_from(start), context).map(Self::Image),
            _ => None,
        }
    }

    fn css(&self) -> String {
        match self {
            Self::Text(text) => quoted(text),
            Self::Image(css) | Self::Quote(css) | Self::Attribute(css) => css.clone(),
            Self::Counter { name, separator, style } => {
                let mut css = String::from(if separator.is_some() { "counters(" } else { "counter(" });
                cssparser::serialize_identifier(name, &mut css).unwrap();
                if let Some(separator) = separator {
                    css.push_str(", ");
                    css.push_str(&quoted(separator));
                }
                if style != "decimal" {
                    css.push_str(", ");
                    css.push_str(style);
                }
                css.push(')');
                css
            }
        }
    }
}

impl List {
    pub(crate) fn specified(value: &str) -> Option<Self> { Self::parse(value, None) }

    fn parse(value: &str, context: Option<Context>) -> Option<Self> {
        let mut input = ParserInput::new(value);
        let mut p = Parser::new(&mut input);
        let mut visual = vec![Item::parse(&mut p, false, context)?];
        let mut alt = Vec::new();
        while !p.is_exhausted() {
            if p.try_parse(|p| p.expect_delim('/')).is_ok() {
                alt.push(Item::parse(&mut p, true, context)?);
                while !p.is_exhausted() { alt.push(Item::parse(&mut p, true, context)?); }
                break;
            }
            visual.push(Item::parse(&mut p, false, context)?);
        }
        Some(Self { visual, alt })
    }

    pub(super) fn replacement(&self) -> Option<&str> {
        match self.visual.as_slice() {
            [Item::Image(image)] => Some(image),
            _ => None,
        }
    }

    fn css(&self) -> String {
        let list = |items: &[Item]| items.iter().map(Item::css).collect::<Vec<_>>().join(" ");
        let mut css = list(&self.visual);
        if !self.alt.is_empty() {
            css.push_str(" / ");
            css.push_str(&list(&self.alt));
        }
        css
    }
}

pub(super) fn serialize(value: &str, context: Option<Context>) -> Option<String> {
    if value.eq_ignore_ascii_case("normal") || value.eq_ignore_ascii_case("none") {
        return Some(value.to_ascii_lowercase());
    }
    Some(List::parse(value, context)?.css())
}
