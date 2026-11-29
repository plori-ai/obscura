use super::{animation_length, computed_animation_length, split_top_level};
use crate::{color::{CssColor, BLACK}, LayoutStyle};
use std::{collections::{BTreeMap, HashMap}, sync::Arc};

pub(crate) type Values = Option<Arc<BTreeMap<&'static str, String>>>;

macro_rules! properties {
    ($(($name:literal, $initial:literal, $inherited:literal)),+ $(,)?) => {
        pub(crate) const INITIAL: &[(&str, &str, bool)] = &[$(($name, $initial, $inherited)),+];
        pub(crate) fn property(name: &str) -> Option<(&'static str, &'static str, bool)> {
            match name { $($name => Some(($name, $initial, $inherited)),)+ _ => None }
        }
    }
}

properties! {
    ("accent-color", "auto", true),
    ("anchor-name", "none", false), ("anchor-scope", "none", false),
    ("appearance", "none", false),
    ("buffered-rendering", "auto", false),
    ("content", "normal", false), ("quotes", "auto", true), ("overflow-clip-margin", "0px", false),
    ("caption-side", "top", true), ("caret-color", "auto", true),
    ("text-orientation", "mixed", true), ("text-combine-upright", "none", true),
    ("text-emphasis-style", "none", true), ("text-emphasis-color", "currentcolor", true),
    ("text-underline-position", "auto", true), ("text-emphasis-position", "auto", true), ("text-decoration-skip-ink", "auto", true),
    ("text-decoration-line", "none", false), ("text-decoration-color", "currentcolor", false),
    ("text-decoration-style", "solid", false),
    ("text-decoration-thickness", "auto", false), ("text-underline-offset", "auto", true),
    ("break-before", "auto", false), ("break-after", "auto", false), ("column-span", "none", false),
    ("column-fill", "balance", false), ("column-height", "auto", false),
    ("column-rule-color", "currentcolor", false), ("column-rule-style", "none", false),
    ("column-rule-width", "medium", false), ("column-width", "auto", false),
    ("column-wrap", "auto", false), ("cursor", "auto", true), ("empty-cells", "show", true),
    ("scroll-margin-top", "0px", false), ("scroll-margin-right", "0px", false), ("scroll-margin-bottom", "0px", false), ("scroll-margin-left", "0px", false),
    ("scroll-padding-top", "auto", false), ("scroll-padding-right", "auto", false), ("scroll-padding-bottom", "auto", false), ("scroll-padding-left", "auto", false),
    ("scroll-snap-type", "none", false), ("scroll-snap-align", "none", false), ("scroll-snap-stop", "normal", false),
    ("field-sizing", "fixed", false), ("hyphens", "manual", true), ("hyphenate-character", "auto", true), ("hyphenate-limit-chars", "auto", true),
    ("ruby-align", "space-around", true), ("ruby-position", "over", true),
    ("text-align", "start", true), ("text-justify", "auto", true),
    ("unicode-bidi", "normal", false),
    ("list-style-position", "outside", true), ("list-style-image", "none", true),
    ("initial-letter", "normal", false), ("view-transition-class", "none", false),
    ("view-transition-name", "none", false),
    ("view-transition-scope", "none", false),
    ("interactivity", "auto", true), ("interpolate-size", "numeric-only", true),
    ("math-shift", "normal", true), ("math-style", "normal", true),
    ("orphans", "2", true), ("widows", "2", true), ("overflow-anchor", "auto", false),
    ("overscroll-behavior-block", "auto", false), ("overscroll-behavior-inline", "auto", false),
    ("overscroll-behavior-x", "auto", false), ("overscroll-behavior-y", "auto", false),
    ("print-color-adjust", "economy", true), ("resize", "none", false), ("scroll-behavior", "auto", false),
    ("speak", "normal", true),
    ("touch-action", "auto", false), ("user-select", "auto", true),
    ("forced-color-adjust", "auto", true), ("scrollbar-width", "auto", false),
    ("caret-shape", "auto", true), ("caret-animation", "auto", true), ("app-region", "none", false),
}

fn ident_list(value: &str, name: &str) -> Option<String> {
    let dashed = matches!(name, "anchor-name" | "anchor-scope");
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let mut names = Vec::new();
    loop {
        let ident = parser.expect_ident_cloned().ok()?;
        if dashed && !ident.starts_with("--") || matches!(ident.to_ascii_lowercase().as_str(),
            "default" | "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule") {
            return None;
        }
        let mut css = String::new();
        cssparser::serialize_identifier(&ident, &mut css).ok()?;
        names.push(css);
        if parser.is_exhausted() { break; }
        if dashed { parser.expect_comma().ok()?; }
        else if name != "view-transition-class" { return None; }
    }
    Some(names.join(if dashed { ", " } else { " " }))
}

fn cursor(text: &str) -> Option<String> {
    let keywords = "auto default none context-menu help pointer progress wait cell crosshair text vertical-text alias copy move no-drop not-allowed grab grabbing all-scroll col-resize row-resize n-resize e-resize s-resize w-resize ne-resize nw-resize se-resize sw-resize ew-resize ns-resize nesw-resize nwse-resize zoom-in zoom-out";
    let parts = split_top_level(text, ',');
    let (fallback, images) = parts.split_last()?;
    let fallback = fallback.trim().to_ascii_lowercase();
    if !keywords.split_whitespace().any(|word| word == fallback) { return None; }
    let mut values = Vec::new();
    for image in images {
        let mut input = cssparser::ParserInput::new(image);
        let mut parser = cssparser::Parser::new(&mut input);
        let url = parser.expect_url().ok()?;
        let mut css = String::from("url(");
        cssparser::serialize_string(&url, &mut css).ok()?;
        css.push(')');
        if !parser.is_exhausted() {
            let x = parser.expect_number().ok()?;
            let y = parser.expect_number().ok()?;
            parser.expect_exhausted().ok()?;
            css.push_str(&format!(" {x} {y}"));
        }
        values.push(css);
    }
    values.push(fallback);
    Some(values.join(", "))
}

fn hyphenation_limits(value: &str, lengths: Option<&super::LengthContext>) -> Option<String> {
    let mut input = cssparser::ParserInput::new(value);
    let mut p = cssparser::Parser::new(&mut input);
    let mut parts = Vec::with_capacity(3);
    while !p.is_exhausted() {
        if parts.len() == 3 { return None; }
        parts.push(if p.try_parse(|p| p.expect_ident_matching("auto")).is_ok() {
            String::from("auto")
        } else {
            super::math::positive_integer_component(&mut p, lengths)?
        });
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(crate) fn specified(name: &str, value: &str) -> Option<String> {
    let lower = value.trim().to_ascii_lowercase();
    let words = match name {
        "content" => return super::content::serialize(value, None),
        _ if super::scroll_snap::edges(name).is_some() => return super::scroll_snap::expand(name, value)?.pop(),
        "scroll-snap-type" | "scroll-snap-align" | "scroll-snap-stop" => return super::scroll_snap::specified(name, value),
        "overflow-clip-margin" => return super::overflow_clip_margin::specified(value),
        "list-style-image" => return super::image_values::image(value.trim(), None),
        "anchor-scope" if lower == "all" => return Some(lower),
        "anchor-name" | "anchor-scope" if lower != "none" => return ident_list(value, name),
        "anchor-name" | "anchor-scope" => "none",
        "view-transition-name" if matches!(lower.as_str(), "none" | "match-element" | "auto") => return Some(lower),
        "view-transition-class" if lower == "none" => return Some(lower),
        "view-transition-name" | "view-transition-class" => return ident_list(value, name),
        "view-transition-scope" => "none auto all",
        "appearance" => "none auto base base-select menulist-button textfield button checkbox listbox menulist meter progress-bar push-button radio searchfield slider-horizontal square-button textarea",
        "buffered-rendering" => "auto dynamic static",
        "caption-side" => "top bottom",
        "accent-color" | "caret-color" if lower == "auto" => "auto",
        "accent-color" | "caret-color" | "column-rule-color" | "text-emphasis-color" | "text-decoration-color" => return crate::color::specified(value),
        "text-orientation" => "mixed upright sideways",
        "text-combine-upright" => "none all",
        "text-emphasis-style" => return super::text_decoration::emphasis_style(value),
        "text-emphasis-position" => return super::text_decoration::position(&lower),
        "text-underline-position" => return super::text_decoration::underline_position(&lower),
        "quotes" => return super::quotes::specified(value),
        "text-decoration-line" => return super::text_decoration::line(&lower),
        "text-decoration-style" => "solid double dotted dashed wavy",
        "text-decoration-skip-ink" => "auto none all",
        "text-decoration-thickness" if lower == "from-font" => return Some(lower),
        "text-decoration-thickness" | "text-underline-offset" if lower == "auto" => return Some(lower),
        "text-decoration-thickness" | "text-underline-offset" => {
            if lower.contains('(') {
                super::resolve_contextual_length(&lower, 16., 16., 1., 1., 100.)?;
            }
            return animation_length(&lower);
        }
        "break-before" | "break-after" => "auto avoid always all avoid-page page left right recto verso avoid-column column avoid-region region",
        "column-span" => "none all",
        "column-fill" => "auto balance balance-all",
        "column-rule-style" => "none hidden dotted dashed solid double groove ridge inset outset",
        "column-rule-width" if matches!(lower.as_str(), "thin" | "medium" | "thick") => return Some(lower),
        "column-height" | "column-width" if lower == "auto" => return Some(lower),
        "column-rule-width" | "column-height" | "column-width" => {
            let parsed = animation_length(value)?;
            if parsed.starts_with('-') || parsed.contains('%') { return None; }
            return Some(parsed);
        }
        "column-wrap" => "auto nowrap wrap",
        "cursor" => return cursor(value),
        "empty-cells" => "show hide",
        "field-sizing" => "fixed content",
        "ruby-align" => "start center space-between space-around",
        "ruby-position" => "over under alternate",
        "text-align" => "start end left right center justify -webkit-match-parent -webkit-left -webkit-right -webkit-center",
        "text-justify" if lower == "distribute" => return Some("inter-character".into()),
        "text-justify" => "auto none inter-word inter-character",
        "unicode-bidi" => "normal embed isolate bidi-override isolate-override plaintext",
        "hyphenate-character" if lower == "auto" => "auto",
        "hyphenate-character" => {
            let mut input = cssparser::ParserInput::new(value);
            let mut parser = cssparser::Parser::new(&mut input);
            let text = parser.expect_string_cloned().ok()?;
            parser.expect_exhausted().ok()?;
            let mut output = String::new();
            cssparser::serialize_string(&text, &mut output).ok()?;
            return Some(output);
        }
        "list-style-position" => "inside outside",
        "hyphens" => "none manual auto",
        "hyphenate-limit-chars" => return hyphenation_limits(value, None),
        "interactivity" => "auto inert",
        "interpolate-size" => "numeric-only allow-keywords",
        "math-shift" | "math-style" => "normal compact",
        "orphans" | "widows" => {
            let count = lower.parse::<i32>().ok().filter(|&n| n >= 1)?;
            return Some(count.to_string());
        }
        "overflow-anchor" => "auto none",
        "overscroll-behavior-block" | "overscroll-behavior-inline" | "overscroll-behavior-x"
            | "overscroll-behavior-y" => "auto contain none",
        "print-color-adjust" => "economy exact",
        "resize" => "none both horizontal vertical block inline",
        "scroll-behavior" => "auto smooth",
        "speak" => "none normal spell-out digits literal-punctuation no-punctuation",
        "touch-action" => return touch_action(&lower),
        "user-select" => "auto text none contain all",
        "forced-color-adjust" => "auto none preserve-parent-color",
        "scrollbar-width" => "auto thin none",
        "caret-shape" => "auto bar block underscore",
        "caret-animation" => "auto manual",
        "app-region" => "none drag no-drag",
        "initial-letter" if lower == "normal" => "normal",
        "initial-letter" => {
            let mut tokens = value.split_whitespace();
            let size = tokens.next()?.parse::<f32>().ok()?;
            if !size.is_finite() || size < 1.0 { return None; }
            let mut result = size.to_string();
            if let Some(sink) = tokens.next() {
                if tokens.next().is_some() { return None; }
                let sink = match sink.to_ascii_lowercase().as_str() {
                    "drop" => "drop".into(), "raise" => "raise".into(),
                    number => number.parse::<u32>().ok().filter(|&n| n > 0)?.to_string(),
                };
                result.push(' ');
                result.push_str(&sink);
            }
            return Some(result);
        }
        _ => return None,
    };
    words.split_whitespace().any(|word| word == lower).then_some(lower)
}

fn store(style: &mut LayoutStyle, key: &'static str, css: String) {
    match key {
        "text-decoration-line" => super::text_decoration::apply_lines(style, &css),
        "content" => {
            let image = super::image_values::replacement_image(&css, style.image_device_scale);
            style.content_image_density = super::image_values::Resolution(image.as_ref().map_or(1., |(_, density)| *density));
            style.content_image = image.map(|(url, _)| url);
        }
        _ => {}
    }
    Arc::make_mut(style.longhands.get_or_insert_with(Default::default)).insert(key, css);
}

fn touch_action(value: &str) -> Option<String> {
    let words: Vec<&str> = value.split_ascii_whitespace().collect();
    if let [word] = words.as_slice() {
        if matches!(*word, "auto" | "none" | "manipulation") { return Some((*word).into()); }
    }
    let groups: [&[&str]; 3] = [&["pan-x", "pan-left", "pan-right"], &["pan-y", "pan-up", "pan-down"], &["pinch-zoom"]];
    let mut chosen: [Option<&str>; 3] = [None; 3];
    for word in &words {
        let group = groups.iter().position(|group| group.contains(word))?;
        if chosen[group].replace(word).is_some() { return None; }
    }
    (!words.is_empty()).then(|| chosen.iter().flatten().copied().collect::<Vec<_>>().join(" "))
}

pub(crate) fn apply(style: &mut LayoutStyle, property: (&'static str, &str, bool), value: &str) {
    let (key, initial, inherited) = property;
    if matches!(key, "caret-color" | "column-rule-color") {
        crate::color::set_line_ink(style, key, value);
        return;
    }
    let normalized = match value.trim().to_ascii_lowercase().as_str() {
        "inherit" => "inherit".into(),
        "unset" if inherited => "inherit".into(),
        "initial" | "unset" | "revert" | "revert-layer" | "revert-rule" => initial.into(),
        _ => match specified(key, value) { Some(css) => css, None => return },
    };
    if key == "text-align" {
        style.legacy_center = normalized == "-webkit-center";
        style.text_align = match normalized.as_str() {
            "inherit" | "-webkit-match-parent" => None,
            "center" | "-webkit-center" => Some(taffy::AlignItems::CENTER),
            "right" | "end" | "-webkit-right" => Some(taffy::AlignItems::FLEX_END),
            _ => Some(taffy::AlignItems::FLEX_START),
        };
    }
    store(style, key, normalized);
}

pub(crate) fn inherit(style: &mut LayoutStyle, parent: &Values) {
    if style.longhands.is_none() && parent.is_none() { return; }
    for &(key, initial, inherited) in INITIAL {
        let current = style.longhands.as_ref().and_then(|map| map.get(key)).map(String::as_str);
        let parent_value = parent.as_ref().and_then(|map| map.get(key));
        if current == Some("inherit") || current.is_none() && inherited && parent_value.is_some() {
            let css = parent_value.map_or(initial, String::as_str);
            store(style, key, css.into());
        }
    }
}

pub(crate) fn resolve_lengths(style: &mut LayoutStyle, root: f32, viewport: (f32, f32)) {
    if style.longhands.is_none() { return; }
    for key in ["text-underline-offset", "text-decoration-thickness", "overflow-clip-margin", "column-height", "column-width"].into_iter()
        .chain(super::scroll_snap::PADDINGS).chain(super::scroll_snap::MARGINS) {
        let Some(value) = style.longhands.as_ref().and_then(|map| map.get(key)) else { continue };
        if matches!(value.as_str(), "auto" | "from-font") { continue; }
        let css = if key == "overflow-clip-margin" { super::overflow_clip_margin::computed(value, style, root, viewport) }
            else { computed_animation_length(value, style, root, viewport) };
        if let Some(css) = css {
            if css != *value {
                Arc::make_mut(style.longhands.as_mut().unwrap()).insert(key, css);
            }
        }
    }
}

pub(crate) fn raw<'a>(style: &'a LayoutStyle, name: &str) -> &'a str {
    style.longhands.as_ref().and_then(|map| map.get(name)).map(String::as_str)
        .or_else(|| property(name).map(|(_, initial, _)| initial)).unwrap_or("")
}

pub(crate) fn accent_color(style: &LayoutStyle) -> Option<CssColor> {
    let text = style.longhands.as_ref()?.get("accent-color")?;
    CssColor::parse(text, style.color_scheme_dark, style.color.unwrap_or(BLACK))
}

pub(crate) fn length_keyword(value: &str) -> &str {
    match value { "thin" => "1px", "medium" => "3px", "thick" => "5px", text => text }
}

pub(crate) fn computed(style: &LayoutStyle, root: f32, viewport: (f32, f32), out: &mut HashMap<&'static str, String>) {
    for &(key, _, _) in INITIAL {
        let text = raw(style, key);
        let css = match key {
            "hyphenate-limit-chars" if text.contains('(') => {
                let em = style.font_size.unwrap_or(16.0);
                hyphenation_limits(text, Some(&super::LengthContext { em_px: em, rem_px: root, ch_px: em * 0.5,
                    vw: viewport.0 / 100.0, vh: viewport.1 / 100.0, percent_base: 0.0 }))
                    .map(|values| values.trim_end_matches(" auto").to_owned())
            }
            "hyphenate-limit-chars" => Some(text.trim_end_matches(" auto").to_owned()),
            "accent-color" => accent_color(style).map(CssColor::to_css),
            "caret-color" => Some(crate::color::line_ink(style, 0).to_css()),
            "column-rule-color" => Some(crate::color::line_ink(style, 1).to_css()),
            "text-emphasis-style" => Some(super::text_decoration::computed_emphasis(text, style.writing_mode.unwrap_or_default() != crate::WritingMode::HorizontalTb)),
            "text-emphasis-color" | "text-decoration-color" => CssColor::parse(text, style.color_scheme_dark, style.color.unwrap_or(BLACK)).map(CssColor::to_css),
            "column-width" | "column-height" | "column-rule-width" => computed_animation_length(length_keyword(text), style, root, viewport),
            _ => None,
        };
        out.insert(key, css.unwrap_or_else(|| text.into()));
    }
}
