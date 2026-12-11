use crate::{Justification, LayoutGlyph};
use unicode_linebreak::{break_property, BreakClass};
use unicode_script::{Script, UnicodeScript};

fn ideographic(ch: char) -> bool {
    if ch.is_ascii() { return false; }
    matches!(break_property(ch as u32), BreakClass::Ideographic) ||
        ch.script_extension().iter().any(|s| matches!(s, Script::Han | Script::Hiragana | Script::Katakana | Script::Bopomofo))
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Edge { Before, After }

pub(crate) fn opportunity(left: char, right: char, method: Justification) -> Option<Edge> {
    let space = matches!(left, ' ' | '\u{a0}' | '\n');
    let cursive = |c: char| super::is_cursive_script(c.script());
    match method {
        Justification::None => None,
        Justification::InterWord => space.then_some(Edge::After),
        Justification::Auto => {
            if space || ideographic(left) { Some(Edge::After) }
            else { ideographic(right).then_some(Edge::Before) }
        }
        Justification::InterCharacter => {
            if left != '\u{fffc}' && !cursive(left) { Some(Edge::After) }
            else { (left != right && !(cursive(left) && cursive(right))).then_some(Edge::Before) }
        }
    }
}

pub(crate) fn distribute(glyphs: &mut [LayoutGlyph], gaps: &[(usize, Edge)], free: f32, around: bool, rtl: bool) {
    let count = gaps.len() + usize::from(around);
    if count == 0 { return; }
    let step = free / count as f32;
    let mut boundary = gaps.iter().peekable();
    let mut shift = if around { step * 0.5 } else { 0. };
    for (i, glyph) in glyphs.iter_mut().enumerate() {
        let before = if boundary.next_if(|&&v| v == (i, Edge::Before)).is_some() { step } else { 0. };
        let after = if boundary.next_if(|&&v| v == (i, Edge::After)).is_some() { step } else { 0. };
        glyph.x += if rtl { -shift - before - after } else { shift };
        if glyph.font_size > 0. {
            glyph.x_offset += (if rtl { after } else { before }) / glyph.font_size;
        }
        glyph.w += before + after;
        shift += before + after;
    }
}
