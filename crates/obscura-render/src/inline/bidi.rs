use super::*;

pub(super) fn controls(mode: &str, rtl: bool) -> (&'static str, &'static str) {
    match mode {
        "embed" => (if rtl { "\u{202b}" } else { "\u{202a}" }, "\u{202c}"),
        "bidi-override" => (if rtl { "\u{202e}" } else { "\u{202d}" }, "\u{202c}"),
        "isolate" | "plaintext" => (if mode == "plaintext" { "\u{2068}" }
            else if rtl { "\u{2067}" } else { "\u{2066}" }, "\u{2069}"),
        "isolate-override" => (if rtl { "\u{2067}\u{202e}" } else { "\u{2066}\u{202d}" }, "\u{202c}\u{2069}"),
        _ => ("", ""),
    }
}

fn close(control: char) -> char {
    if matches!(control, '\u{2066}' | '\u{2067}' | '\u{2068}') { '\u{2069}' } else { '\u{202c}' }
}

pub(super) fn format(buffer: &mut Buffer, base: &LayoutStyle, events: &[(usize, char)]) {
    let mode = crate::style::longhands::raw(base, "unicode-bidi");
    let rtl = base.direction == Some(taffy::Direction::Rtl);
    let direction = (mode != "plaintext").then_some(rtl);
    let (prefix, suffix) = if matches!(mode, "isolate-override" | "bidi-override") {
        controls("bidi-override", rtl)
    } else { ("", "") };
    let mut open = Vec::new();
    let mut events = events.iter().copied().peekable();
    let mut start = 0;
    for line in &mut buffer.lines {
        let end = start + line.text().len();
        let mut controls: Vec<_> = prefix.chars().chain(open.iter().copied()).map(|ch| (0, ch)).collect();
        while let Some((offset, ch)) = events.next_if(|(offset, _)| *offset <= end) {
            controls.push((offset.saturating_sub(start), ch));
            match ch {
                '\u{2069}' | '\u{202c}' => { open.pop(); }
                _ => open.push(ch),
            }
        }
        controls.extend(open.iter().rev().copied().map(close).chain(suffix.chars()).map(|ch| (end - start, ch)));
        if !controls.is_empty() || rtl || line.shape_opt().map_or_else(|| !line.text().is_ascii(), |s| s.rtl) {
            line.set_bidi_formatting(direction, &controls);
        }
        start = end + line.ending().as_str().len();
    }
}
