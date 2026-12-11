pub(super) fn parse(value: &str) -> Option<u8> {
    use crate::{CONTAIN_SIZE, CONTAIN_INLINE_SIZE, CONTAIN_LAYOUT, CONTAIN_STYLE, CONTAIN_PAINT};
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "none" | "initial" | "unset" | "revert" | "revert-layer" => return Some(0),
        "inherit" => return Some(crate::CONTAIN_INHERIT),
        "strict" => return Some(CONTAIN_SIZE | CONTAIN_LAYOUT | CONTAIN_STYLE | CONTAIN_PAINT),
        "content" => return Some(CONTAIN_LAYOUT | CONTAIN_STYLE | CONTAIN_PAINT),
        _ => {}
    }
    let mut flags = 0;
    for token in value.split_ascii_whitespace() {
        let flag = match token {
            "size" => CONTAIN_SIZE,
            "inline-size" => CONTAIN_INLINE_SIZE,
            "layout" => CONTAIN_LAYOUT,
            "style" => CONTAIN_STYLE,
            "paint" => CONTAIN_PAINT,
            _ => return None,
        };
        if flags & flag != 0 { return None; }
        flags |= flag;
    }
    (flags != 0 && flags & (CONTAIN_SIZE | CONTAIN_INLINE_SIZE)
        != (CONTAIN_SIZE | CONTAIN_INLINE_SIZE)).then_some(flags)
}

pub(crate) fn css(flags: u8, compact: bool) -> String {
    use crate::{CONTAIN_INLINE_SIZE, CONTAIN_LAYOUT, CONTAIN_PAINT, CONTAIN_SIZE, CONTAIN_STYLE};
    const CONTENT: u8 = CONTAIN_LAYOUT | CONTAIN_STYLE | CONTAIN_PAINT;
    if flags == 0 { return "none".into(); }
    if compact && flags == CONTENT { return "content".into(); }
    if compact && flags == CONTENT | CONTAIN_SIZE { return "strict".into(); }
    [(CONTAIN_SIZE, "size"), (CONTAIN_INLINE_SIZE, "inline-size"), (CONTAIN_LAYOUT, "layout"),
        (CONTAIN_STYLE, "style"), (CONTAIN_PAINT, "paint")]
        .into_iter().filter_map(|(flag, name)| (flags & flag != 0).then_some(name))
        .collect::<Vec<_>>().join(" ")
}

pub(crate) fn visibility(style: &crate::LayoutStyle) -> &'static str {
    if style.content_hidden {
        "hidden"
    } else if style.containing_block_triggers & crate::CB_TRIGGER_CONTENT_VISIBILITY != 0 {
        "auto"
    } else {
        "visible"
    }
}
