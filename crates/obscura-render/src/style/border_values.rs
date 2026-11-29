use super::{border_style, gradient, split_ws_paren};
use std::collections::{BTreeMap, HashMap};

const SIDES: [&str; 4] = ["border-top", "border-right", "border-bottom", "border-left"];
const GROUPS: [&str; 3] = ["border-width", "border-style", "border-color"];
const KEYS: [[&str; 3]; 4] = [
    ["border-top-width", "border-top-style", "border-top-color"],
    [
        "border-right-width",
        "border-right-style",
        "border-right-color",
    ],
    [
        "border-bottom-width",
        "border-bottom-style",
        "border-bottom-color",
    ],
    [
        "border-left-width",
        "border-left-style",
        "border-left-color",
    ],
];
const INITIAL: [&str; 3] = ["medium", "none", "currentcolor"];
const IMAGE: [(&str, &str); 5] = [
    ("border-image-source", "none"),
    ("border-image-slice", "100%"),
    ("border-image-width", "1"),
    ("border-image-outset", "0"),
    ("border-image-repeat", "stretch"),
];

fn part(index: usize, word: &str) -> Option<String> {
    match index {
        0 if matches!(word, "thin" | "medium" | "thick") => Some(word.to_owned()),
        0 if !word.contains('%') && !word.starts_with('-') => gradient::length(word, None),
        1 => border_style(word).map(|s| s.css_name().to_owned()),
        2 => gradient::color_text(word, None)
            .or_else(|| super::parse_color(word).map(|_| word.to_owned())),
        _ => None,
    }
}

pub(super) fn expand(name: &str, value: &str) -> Option<BTreeMap<&'static str, String>> {
    let group = GROUPS.iter().position(|s| *s == name);
    let side = SIDES.iter().position(|s| *s == name);
    if group.is_none() && side.is_none() && name != "border" {
        return None;
    }
    let value = value.to_ascii_lowercase();
    let wide = matches!(
        value.as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    );
    let words = split_ws_paren(&value);
    let mut result = BTreeMap::new();
    if let Some(group) = group {
        let sides = crate::border::expand_sides(&words)?;
        for (keys, token) in KEYS.iter().zip(sides.as_array()) {
            result.insert(
                keys[group],
                if wide {
                    value.clone()
                } else {
                    part(group, token)?
                },
            );
        }
    } else {
        let mut triple: [Option<String>; 3] = Default::default();
        if !wide {
            if words.is_empty() {
                return None;
            }
            for word in words {
                let (i, parsed) = triple.iter().enumerate().find_map(|(i, v)| {
                    v.is_none().then(|| part(i, word)).flatten().map(|p| (i, p))
                })?;
                triple[i] = Some(parsed);
            }
        }
        for (index, keys) in KEYS.iter().enumerate() {
            if side.is_some_and(|s| s != index) {
                continue;
            }
            for (i, key) in keys.iter().enumerate() {
                result.insert(
                    *key,
                    if wide {
                        value.clone()
                    } else {
                        triple[i].as_deref().unwrap_or(INITIAL[i]).to_owned()
                    },
                );
            }
        }
        if side.is_none() {
            for (k, v) in IMAGE {
                result.insert(k, if wide { value.clone() } else { v.into() });
            }
        }
    }
    Some(result)
}

pub(crate) fn computed(style: &crate::LayoutStyle, out: &mut HashMap<&'static str, String>) {
    for (i, name) in GROUPS.iter().enumerate() {
        let mut values: Vec<_> = KEYS.iter().map(|keys| out[keys[i]].clone()).collect();
        super::decoration::compress(&mut values);
        out.insert(name, values.join(" "));
    }
    for (name, keys) in SIDES.iter().zip(KEYS) {
        out.insert(name, keys.map(|key| out[key].as_str()).join(" "));
    }
    let logical = [
        ["border-inline-start", "border-inline-start-width", "border-inline-start-style", "border-inline-start-color"],
        ["border-inline-end", "border-inline-end-width", "border-inline-end-style", "border-inline-end-color"],
        ["border-block-start", "border-block-start-width", "border-block-start-style", "border-block-start-color"],
        ["border-block-end", "border-block-end-width", "border-block-end-style", "border-block-end-color"],
    ];
    let sides = super::physical_sides_for_flow(style.writing_mode.unwrap_or_default(), style.direction.unwrap_or(taffy::Direction::Ltr));
    for ([name, width, line, color], side) in logical.into_iter().zip(sides) {
        let index = side as usize;
        out.insert(name, out[SIDES[index]].clone());
        for (key, physical) in [width, line, color].into_iter().zip(KEYS[index]) {
            out.insert(key, out[physical].clone());
        }
    }
    let value = if SIDES[1..].iter().all(|s| out[s] == out[SIDES[0]]) {
        out[SIDES[0]].clone()
    } else {
        String::new()
    };
    out.insert("border", value);
}
