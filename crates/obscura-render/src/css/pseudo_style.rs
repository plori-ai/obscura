use crate::LayoutStyle;
use std::borrow::Cow;

pub(crate) enum Query<'a> {
    Computed(&'a str),
    Typographic(&'a str),
    View(&'a super::view_pseudos::Subject<'a>),
}

pub(super) fn split_selector(selector: &str) -> Option<(Cow<'_, str>, String)> {
    if !selector.contains("::") && ![":before", ":after", ":first-line", ":first-letter"].iter().any(|v|
        selector.get(selector.len().saturating_sub(v.len())..).is_some_and(|suffix| suffix.eq_ignore_ascii_case(v))) {
        return None;
    }
    let mut input = cssparser::ParserInput::new(selector);
    let mut parser = cssparser::Parser::new(&mut input);
    let mut colon = None;
    let mut after_colon = false;
    loop {
        let Ok(token) = parser.next_including_whitespace_and_comments() else { break };
        let is_colon = matches!(token, cssparser::Token::Colon);
        if is_colon && !after_colon { colon = Some(parser.position().byte_index() - 1); }
        after_colon = is_colon;
    }
    let pos = colon?;
    let pseudo = obscura_dom::selector::cssom_pseudo(&selector[pos..])?;
    let host = &selector[..pos];
    let base = if host.is_empty() { Cow::Borrowed("*") }
        else if host.ends_with(char::is_whitespace) || host.ends_with(['>', '+', '~']) {
            Cow::Owned(format!("{host}*"))
        } else { Cow::Borrowed(host) };
    Some((base, pseudo))
}

pub(crate) fn restricted(pseudo: &str) -> bool {
    matches!(pseudo, "first-line" | "first-letter" | "marker" | "selection" | "search-text" | "target-text"
        | "grammar-error" | "spelling-error") || pseudo.starts_with("highlight(")
}

pub(super) fn allows(pseudo: &str, name: &str) -> bool {
    if name.starts_with("--") || matches!(name, "all" | "color") { return true; }
    let font = name == "font" || name.starts_with("font-") || name == "line-height";
    match pseudo {
        "marker" => font || matches!(name, "content" | "direction" | "unicode-bidi" | "white-space" |
            "white-space-collapse" | "text-wrap-mode" | "text-combine-upright" | "text-transform" | "animation" |
            "transition" | "cursor" | "hyphens" | "letter-spacing" | "line-break" | "overflow-wrap" |
            "word-wrap" | "word-break" | "word-spacing" | "tab-size" | "text-shadow" | "text-decoration-skip-ink")
            || name.starts_with("text-emphasis") || name.starts_with("animation-") || name.starts_with("transition-"),
        "first-line" | "first-letter" => font || name == "background" || name.starts_with("background-")
            || name.starts_with("text-decoration") || name.starts_with("text-emphasis") || name.starts_with("text-underline")
            || matches!(name, "letter-spacing" | "word-spacing" | "text-transform" | "text-shadow" | "vertical-align" | "opacity"
                | "-webkit-text-fill-color" | "-webkit-text-stroke" | "-webkit-text-stroke-color" | "-webkit-text-stroke-width")
            || (pseudo == "first-letter" && (matches!(name, "box-shadow" | "float" | "initial-letter" | "margin" | "padding" | "border")
                || ["margin-", "padding-", "border-"].iter().any(|prefix| name.starts_with(prefix)))),
        _ => matches!(name, "background-color" | "text-shadow" | "fill" | "stroke" | "stroke-width"
            | "-webkit-text-fill-color" | "-webkit-text-stroke" | "-webkit-text-stroke-color" | "-webkit-text-stroke-width")
            || name.starts_with("text-decoration"),
    }
}

pub(super) fn declarations(pseudo: &str, css: &str) -> String {
    crate::style::split_declarations(css).into_iter().filter(|decl| {
        decl.split_once(':').is_some_and(|(key, _)| allows(pseudo, &key.trim().to_ascii_lowercase()))
    }).collect::<Vec<_>>().join(";")
}

pub(crate) fn inherit(style: &mut LayoutStyle, host: &LayoutStyle, pseudo: &str) {
    style.color = host.color;
    style.font_size = host.font_size;
    style.font_family.clone_from(&host.font_family);
    style.font_weight.clone_from(&host.font_weight);
    style.font_style_italic = host.font_style_italic;
    style.font_optical_sizing = host.font_optical_sizing;
    style.font_variation_settings.clone_from(&host.font_variation_settings);
    style.font_properties.clone_from(&host.font_properties);
    style.line_height = host.line_height;
    style.letter_spacing = host.letter_spacing;
    style.word_spacing = host.word_spacing;
    style.text_align = host.text_align;
    style.white_space = host.white_space;
    style.text_transform = host.text_transform;
    style.direction = host.direction;
    style.word_break = host.word_break;
    style.line_break = host.line_break;
    style.text_shadow.clone_from(&host.text_shadow);
    crate::style::longhands::inherit(style, &host.longhands);
    if pseudo == "marker" {
        crate::style::apply_value(style, "font-variant-numeric", "tabular-nums");
        crate::style::apply_value(style, "white-space", "pre");
        crate::style::apply_value(style, "text-transform", "none");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn functional_pseudo_classes_before_a_pseudo_element_keep_the_split_point() {
        for (selector, host, pseudo) in [
            ("li:nth-child(2)::marker", "li:nth-child(2)", "::marker"),
            ("p:not(#x)::first-line", "p:not(#x)", "::first-line"),
            (":is(a, b)::before", ":is(a, b)", "::before"),
            ("li:where(.a, .b)::after", "li:where(.a, .b)", "::after"),
            ("li:has(> img)::marker", "li:has(> img)", "::marker"),
            ("li:not(:nth-child(2n + 1), :has(:is(b, i)))::marker", "li:not(:nth-child(2n + 1), :has(:is(b, i)))", "::marker"),
            ("a[title=\":x(::\"]::after", "a[title=\":x(::\"]", "::after"),
            ("q:not([data-x=\")\"])::before", "q:not([data-x=\")\"])", "::before"),
            (".a\\:b::before", ".a\\:b", "::before"),
            ("p:not(.x):first-letter", "p:not(.x)", "::first-letter"),
            ("div :is(p)::first-line", "div :is(p)", "::first-line"),
            ("p:nth-of-type(3) ::before", "p:nth-of-type(3) *", "::before"),
        ] {
            let (base, name) = super::split_selector(selector).unwrap_or_else(|| panic!("{selector}"));
            assert_eq!((base.as_ref(), name.as_str()), (host, pseudo), "{selector}");
        }
    }
}
