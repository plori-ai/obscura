use super::{content_alignment_value, self_alignment_value};
use crate::LayoutStyle;

pub(crate) const LONGHANDS: [&str; 6] = ["align-content", "justify-content", "align-items", "justify-items", "align-self", "justify-self"];
const SHORTHANDS: [&str; 3] = ["place-content", "place-items", "place-self"];
const KEYWORDS: [&str; 20] = ["", "normal", "start", "end", "center", "flex-start", "flex-end", "self-start",
    "self-end", "left", "right", "stretch", "space-around", "space-between", "space-evenly", "baseline",
    "last baseline", "auto", "legacy", "inherit"];
const PREFIXES: [&str; 4] = ["", "safe", "unsafe", "legacy"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct Value(u8);

impl Value {
    pub(crate) fn keyword(self) -> &'static str { KEYWORDS[usize::from(self.0 % 32)] }

    pub(super) fn default_overflow(self) -> bool { self.0 < 32 }

    pub(super) fn css(self) -> String {
        let keyword = KEYWORDS[usize::from(self.0 % 32)];
        let prefix = PREFIXES[usize::from(self.0 / 32)];
        if prefix.is_empty() { keyword.into() } else { format!("{prefix} {keyword}") }
    }
    fn parse(axis: usize, input: &[&str]) -> Option<Self> {
        let (prefix, word) = match input {
            ["first", "baseline"] => ("", "baseline"),
            ["last", "baseline"] => ("", "last baseline"),
            [word, "legacy"] => ("legacy", *word),
            [prefix, word] => (*prefix, *word),
            [word] => ("", *word),
            _ => return None,
        };
        let justified = axis % 2 != 0;
        let position = matches!(word, "start" | "end" | "center" | "flex-start" | "flex-end")
            || (axis >= 2 && matches!(word, "self-start" | "self-end"))
            || (justified && matches!(word, "left" | "right"));
        let valid = match prefix {
            "legacy" => axis == 3 && matches!(word, "center" | "left" | "right"),
            "safe" | "unsafe" => position,
            "" => position || matches!(word, "normal" | "stretch")
                || (axis != 1 && matches!(word, "baseline" | "last baseline"))
                || (axis < 2 && matches!(word, "space-between" | "space-around" | "space-evenly"))
                || (axis >= 4 && word == "auto") || (axis == 3 && word == "legacy"),
            _ => false,
        };
        if !valid { return None; }
        Some(Self((PREFIXES.iter().position(|p| *p == prefix)? * 32
            + KEYWORDS.iter().position(|k| *k == word)?) as u8))
    }
}

pub(crate) fn property(name: &str) -> bool { LONGHANDS.contains(&name) || SHORTHANDS.contains(&name) }

fn values(name: &str, value: &str) -> Option<(usize, Value, Option<Value>)> {
    let lower = value.to_ascii_lowercase();
    let tokens: Vec<_> = lower.split_ascii_whitespace().collect();
    if let Some(i) = LONGHANDS.iter().position(|k| *k == name) { return Some((i, Value::parse(i, &tokens)?, None)); }
    let i = 2 * SHORTHANDS.iter().position(|k| *k == name)?;
    for n in (1..=2.min(tokens.len())).rev() {
        let Some(a) = Value::parse(i, &tokens[..n]) else { continue; };
        let b = if n < tokens.len() { Value::parse(i+1, &tokens[n..]) }
            else if i == 0 && matches!(a.0, 15 | 16) { Value::parse(1, &["start"]) } else { Some(a) };
        if let Some(b) = b { return Some((i, a, Some(b))); }
    }
    None
}

pub(crate) fn expand(name: &str, value: &str) -> Option<Vec<String>> {
    let (_, a, b) = values(name, value)?;
    let mut result = vec![a.css()];
    if let Some(b) = b { result.push(b.css()); }
    Some(result)
}

fn set(style: &mut LayoutStyle, i: usize, val: Value) {
    style.alignment_values[i] = val;
    let css = val.css();
    let css = if i < 2 { css.replace("last baseline", "baseline") } else { css };
    let fallback = css.replace("legacy ", "").replace("left", "start").replace("right", "end");
    match i {
        0 => style.align_content = content_alignment_value(&fallback),
        1 => style.justify_content = content_alignment_value(&fallback),
        2 => style.align_items = self_alignment_value(&fallback).flatten(),
        3 => style.justify_items = self_alignment_value(&fallback).flatten(),
        4 => style.align_self = self_alignment_value(&fallback).flatten(),
        _ => style.justify_self = self_alignment_value(&fallback).flatten(),
    }
}

pub(crate) fn apply(style: &mut LayoutStyle, name: &str, value: &str) {
    if value == "inherit" { style.inherited_layout_properties |= super::INHERITED_ALIGNMENT_OR_SIZE; }
    if matches!(value, "inherit" | "initial" | "unset" | "revert" | "revert-layer") {
        let val = if value == "inherit" { Value(19) } else { Value::default() };
        if let Some(i) = LONGHANDS.iter().position(|k| *k == name) { set(style,i,val); }
        if let Some(i) = SHORTHANDS.iter().position(|k| *k == name) { set(style,2*i,val); set(style,2*i+1,val); }
    } else if let Some((i, a, b)) = values(name, value) {
        set(style,i,a);
        if let Some(b) = b { set(style,i+1,b); }
    }
}

pub(crate) fn inherit(style: &mut LayoutStyle, parent: Option<&LayoutStyle>) {
    for i in 0..6 {
        if style.alignment_values[i] == Value(19) {
            set(style,i,parent.map_or(Value::default(), |p| p.alignment_values[i]));
        }
    }
}

pub(crate) fn computed(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>) {
    for (i, key) in LONGHANDS.iter().enumerate() {
        if style.alignment_values[i].0 != 0 { out.insert(key, style.alignment_values[i].css()); }
    }
    for (i,key) in SHORTHANDS.iter().enumerate() {
        if let (Some(a), Some(b)) = (out.get(LONGHANDS[2*i]), out.get(LONGHANDS[2*i+1])) {
            out.insert(key, if a == b { a.clone() } else { format!("{a} {b}") });
        }
    }
}
