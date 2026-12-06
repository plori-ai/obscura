use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Base { Light, Dark, Index(u16) }

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct Palette {
    base: Base,
    overrides: Vec<(u16, [u8; 4])>,
}

pub(crate) type Rules = HashMap<(String, String), Arc<Palette>>;

pub(crate) fn rule(rules: &mut Rules, name: &str, body: &str) {
    let mut family = None;
    let mut base = Base::Index(0);
    let mut overrides = Vec::new();
    for declaration in crate::style::split_declarations(body) {
        let Some((key, value)) = declaration.split_once(':') else { continue; };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "font-family" => family = Some(value),
            "base-palette" => match value.to_ascii_lowercase().as_str() {
                "light" => base = Base::Light, "dark" => base = Base::Dark,
                _ => if let Ok(index) = value.parse() { base = Base::Index(index); }
            },
            "override-colors" => {
                let mut input = cssparser::ParserInput::new(value);
                let parsed = cssparser::Parser::new(&mut input).parse_comma_separated::<_, _, ()>(|p| {
                    let index = if let Ok(index) = p.try_parse(|p| p.expect_integer()) {
                        if index < 0 { return Err(p.new_custom_error(())); }
                        u16::try_from(index).ok()
                    } else {
                        let start = p.position();
                        p.expect_function()?;
                        p.parse_nested_block(|p| { while p.next().is_ok() {} Ok(()) })?;
                        let (value, false) = crate::color::numeric_in(p.slice_from(start), Default::default())
                            .ok_or_else(|| p.new_custom_error(()))? else { return Err(p.new_custom_error(())); };
                        let index = (value + 0.5).floor().max(0.0);
                        (index <= f32::from(u16::MAX)).then_some(index as u16)
                    };
                    let start = p.position();
                    while p.next().is_ok() {}
                    let color = crate::color::CssColor::parse(p.slice_from(start), false, crate::color::BLACK)
                        .ok_or_else(|| p.new_custom_error(()))?;
                    Ok(index.map(|index| (index, color.to_rgba8())))
                });
                if let Ok(values) = parsed { overrides = values.into_iter().flatten().collect(); }
            }
            _ => {}
        }
    }
    let Some(family) = family else { return; };
    let palette = Arc::new(Palette { base, overrides });
    for family in family.split(',') {
        rules.insert((name.into(), family.trim().trim_matches(['\'', '"']).to_ascii_lowercase()), palette.clone());
    }
}

pub(crate) fn resolve(style: &crate::LayoutStyle, rules: &Rules) -> Option<Arc<Palette>> {
    let name = style.font_properties.as_ref()?.get("font-palette")?;
    let base = match name.as_str() {
        "light" => Base::Light, "dark" => Base::Dark,
        _ => return style.font_family.as_deref()?.split(',').find_map(|family| rules.get(&(
            name.clone(), family.trim().trim_matches(['\'', '"']).to_ascii_lowercase())).cloned()),
    };
    Some(Arc::new(Palette { base, overrides: Vec::new() }))
}

#[cfg(feature = "paint")]
impl Palette {
    pub(crate) fn index(&self, font: swash::FontRef<'_>) -> u16 {
        font.color_palettes().find(|p| match self.base {
            Base::Index(index) => p.index() == index,
            Base::Light => matches!(p.usability(), Some(swash::Usability::Light | swash::Usability::Both)),
            Base::Dark => matches!(p.usability(), Some(swash::Usability::Dark | swash::Usability::Both)),
        }).map_or(0, |p| p.index())
    }

    pub(crate) fn override_data(&self, font: swash::FontRef<'_>, index: u16) -> Option<Vec<u8>> {
        if self.overrides.is_empty() { return None; }
        fn word(bytes: &[u8], at: usize) -> Option<usize> {
            Some(u16::from_be_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize)
        }
        fn offset(bytes: &[u8], at: usize) -> Option<usize> {
            Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
        }
        let dir = font.offset as usize;
        let count = word(font.data, dir + 4)?;
        let record = (0..count).map(|n| dir + 12 + 16 * n).find(|&i| font.data.get(i..i+4) == Some(b"CPAL"))?;
        let start = offset(font.data, record + 8)?;
        let size = offset(font.data, record + 12)?;
        let table = font.data.get(start..start.checked_add(size)?)?;
        let entries = word(table, 2)?;
        let first = word(table, 12 + usize::from(index) * 2)?;
        let colors = offset(table, 8)?;
        let mut bytes = font.data.to_vec();
        for &(i, [r,g,b,a]) in &self.overrides {
            if usize::from(i) >= entries { continue; }
            let at = colors.checked_add((first + usize::from(i)) * 4)?;
            table.get(at..at.checked_add(4)?)?;
            bytes[start + at..start + at + 4].copy_from_slice(&[b,g,r,a]);
        }
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unaddressable_palette_index_preserves_the_other_overrides() {
        for indices in ["99999 red, 3 magenta", "calc(99999) red, calc(2 + sign(100em - 1px)) magenta"] {
            let mut rules = Rules::new();
            rule(&mut rules, "--p", &format!("font-family:font;override-colors:{indices}"));
            assert_eq!(rules.values().next().unwrap().overrides, [(3, [255, 0, 255, 255])]);
        }
    }
}
