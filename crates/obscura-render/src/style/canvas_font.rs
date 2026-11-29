use super::{apply_font_shorthand, computed_font_weight, math, LayoutStyle};
use crate::Dimension;

#[derive(serde::Serialize)]
pub struct CanvasFont {
    css: String,
    family: String,
    size: f32,
    italic: bool,
    weight: u16,
}

pub fn canvas_font(value: &str, viewport: (f32, f32), source: impl FnOnce() -> (f32, f32, u16)) -> Option<CanvasFont> {
    let mut style = LayoutStyle::default();
    if !apply_font_shorthand(&mut style, value) { return None; }
    let family = style.font_family?;
    let expr = style.font_size_expression.as_deref().and_then(|v| math::Calculation::parse(v, math::Grammar::LengthPercent));
    let fixed = style.font_size.or_else(|| expr.as_ref()?.absolute().map(|n| n as f32));
    let relative = matches!(style.font_weight.as_deref(), Some("bolder" | "lighter"))
        || fixed.is_none() && !matches!(style.font_size_raw, Some(Dimension::Vw(_) | Dimension::Vh(_) | Dimension::Vmin(_) | Dimension::Vmax(_)));
    let (em, root, parent_weight) = if relative { source() } else { (10., 16., 400) };
    let size = if let Some(n) = fixed { n }
        else if let Some(expr) = expr {
            expr.resolve(math::NumericContext { font: em, root, viewport, container: None, line: None }, Some(f64::from(em)))? as f32
        } else {
            match style.font_size_raw?.resolve(em, root, viewport.0 / 100., viewport.1 / 100.) {
                Dimension::Px(n) => n,
                Dimension::Percent(n) => n * em,
                _ => return None,
            }
        }.max(0.);
    let weight = computed_font_weight(style.font_weight.as_deref(), parent_weight);
    let property = |name: &str| style.font_properties.as_ref().and_then(|fields| fields.get(name)).map(String::as_str);
    let italic = style.font_style_italic.unwrap_or(false);
    let mut css = String::new();
    if matches!(property("font-style"), Some("italic" | "oblique")) { css.push_str("italic "); }
    if weight == 700 { css.push_str("bold "); }
    else if weight != 400 { css.push_str(&format!("{weight} ")); }
    if property("font-variant-caps") == Some("small-caps") { css.push_str("small-caps "); }
    css.push_str(&format!("{}px {}", crate::color::number(size), family_names(&family)?));
    Some(CanvasFont { css, family, size, italic, weight })
}

fn family_names(family: &str) -> Option<String> {
    let mut source = cssparser::ParserInput::new(family);
    let mut parser = cssparser::Parser::new(&mut source);
    parser.parse_comma_separated(|p| {
        let name = if let Ok(s) = p.try_parse(|p| p.expect_string_cloned()) { s.to_string() } else {
            let mut words = Vec::new();
            while !p.is_exhausted() { words.push(p.expect_ident_cloned()?.to_string()); }
            words.join(" ")
        };
        let mut serialized = String::new();
        if !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')) {
            cssparser::serialize_identifier(&name, &mut serialized).unwrap();
        } else { cssparser::serialize_string(&name, &mut serialized).unwrap(); }
        Ok::<_, cssparser::ParseError<'_, ()>>(serialized)
    }).ok().map(|names| names.join(", "))
}
