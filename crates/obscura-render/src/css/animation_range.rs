use crate::style::{math::{Calculation, Grammar, NumericContext}, split_top_level, split_ws_paren};

const START: &str = "animation-range-start";
const END: &str = "animation-range-end";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AnimationRange {
    start: String,
    end: String,
}

impl Default for AnimationRange {
    fn default() -> Self { Self { start: "normal".into(), end: "normal".into() } }
}

pub(super) fn named(value: &str) -> bool {
    matches!(value, "cover" | "contain" | "entry" | "exit" | "entry-crossing" | "exit-crossing")
}

fn length(value: &str, context: Option<NumericContext>) -> Option<String> {
    let mut source = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut source);
    match parser.next().ok()?.clone() {
        cssparser::Token::Number { value: 0., .. } if parser.is_exhausted() => return Some("0px".into()),
        cssparser::Token::Dimension { .. } | cssparser::Token::Percentage { .. } if context.is_none() => {
            Calculation::parse(value, Grammar::LengthPercent)?;
            return Some(value.to_owned());
        }
        _ => {}
    }
    Calculation::parse(value, Grammar::LengthPercent)?.css(context)
}

fn endpoint(tokens: &[&str], end: bool, context: Option<NumericContext>) -> Option<(String, usize)> {
    let word = *tokens.first()?;
    if word == "normal" { return Some(("normal".into(), 1)); }
    if !named(word) { return Some((length(word, context)?, 1)); }
    let Some(offset) = tokens.get(1).and_then(|s| length(s, context)) else { return Some((word.into(), 1)); };
    Some((if offset == if end { "100%" } else { "0%" } { word.into() }
        else { format!("{word} {offset}") }, 2))
}

fn combine(start: &str, end: &str) -> String {
    let name = start.split_whitespace().next().unwrap_or("normal");
    if (named(name) && end == name) || (!named(name) && matches!(end, "normal" | "100%")) {
        start.into()
    } else { format!("{start} {end}") }
}

impl AnimationRange {
    pub(crate) fn apply(&mut self, property: &str, value: &str) -> Option<()> {
        let value = value.trim().to_ascii_lowercase();
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        for part in split_top_level(&value, ',') {
            let tokens = split_ws_paren(part);
            let (first,n) = endpoint(&tokens, property == END, None)?;
            if property == "animation-range" {
                let name = first.split_whitespace().next()?;
                let end = if n == tokens.len() { if named(name) { name } else { "normal" }.to_string() }
                else {
                    let (second,count) = endpoint(&tokens[n..],true,None)?;
                    if n+count != tokens.len() { return None; }
                    second
                };
                starts.push(first); ends.push(end);
            } else {
                if n != tokens.len() { return None; }
                if property == START { starts.push(first); } else if property == END { ends.push(first); }
                else { return None; }
            }
        }
        if !starts.is_empty() { self.start = starts.join(", "); }
        if !ends.is_empty() { self.end = ends.join(", "); }
        Some(())
    }

    pub(crate) fn value(&self, property: &str, context: Option<NumericContext>) -> Option<String> {
        let convert = |v: &str, end| -> Option<Vec<String>> {
            split_top_level(v, ',').iter().map(|entry| endpoint(&split_ws_paren(entry), end, context).map(|p| p.0)).collect()
        };
        if property == START { return Some(convert(&self.start,false)?.join(", ")); }
        if property == END { return Some(convert(&self.end,true)?.join(", ")); }
        let starts = convert(&self.start,false)?;
        let ends = convert(&self.end,true)?;
        (starts.len() == ends.len()).then(|| starts.iter().zip(ends).map(|(s,e)| combine(s,&e)).collect::<Vec<_>>().join(", "))
    }
}

pub fn serialize_animation_range(property: &str, value: &str, requested: &str) -> Option<String> {
    let mut range = AnimationRange::default();
    range.apply(property,value)?;
    range.value(requested,None)
}
