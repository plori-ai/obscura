use super::{add_length, dimension_to_css};
use crate::color::{CssColor, BLACK};
use crate::{BoxShadow, Dimension, LayoutStyle, TransformLength};

#[derive(Clone, Debug, PartialEq)]
pub(in crate::css) struct Shadow {
    lengths: [TransformLength; 4],
    color: CssColor,
    inset: bool,
}

impl Shadow {
    fn pixels(values: [f32; 4], color: CssColor, inset: bool) -> Self {
        Self { lengths: values.map(TransformLength::px), color, inset }
    }

    fn used(&self) -> Option<BoxShadow> {
        let px = |length: &TransformLength| match (&length.expression, length.value) {
            (None, Dimension::Px(px)) => Some(px),
            _ => None,
        };
        let [x, y, blur, spread] = &self.lengths;
        Some(BoxShadow { offset_x: px(x)?, offset_y: px(y)?, blur: px(blur)?.max(0.),
            spread: px(spread)?, color: self.color, inset: self.inset })
    }

    fn css(&self) -> String {
        let [x, y, blur, spread] = self.lengths.each_ref().map(|length| {
            length.expression.clone().unwrap_or_else(|| dimension_to_css(length.value))
        });
        let blur = if let Some(px) = blur.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) {
            format!("{}px", px.max(0.))
        } else { format!("max(0px, {blur})") };
        format!("{} {x} {y} {blur} {spread}{}", self.color.to_css(), if self.inset { " inset" } else { "" })
    }
}

pub(in crate::css) fn read(style: &LayoutStyle) -> Vec<Shadow> {
    if let Some(raw) = style.box_shadow_css.as_deref() {
        let current = style.color.unwrap_or(BLACK);
        return crate::style::split_top_level(raw, ',').into_iter().filter_map(|layer| {
            let mut layer = crate::style::shadow::parse(layer, crate::style::shadow::animation_length,
                |v| CssColor::parse(v, style.color_scheme_dark, current))?;
            layer.lengths.resize_with(4, || TransformLength::px(0.));
            Some(Shadow { lengths: layer.lengths.try_into().ok()?, color: layer.color.unwrap_or(current), inset: layer.inset })
        }).collect();
    }
    style.box_shadows().map(|s| Shadow::pixels([s.offset_x, s.offset_y, s.blur, s.spread], s.color, s.inset)).collect()
}

pub(in crate::css) fn apply(style: &mut LayoutStyle, list: &[Shadow]) {
    if let Some(shadows) = list.iter().map(Shadow::used).collect::<Option<Vec<_>>>() {
        style.set_box_shadows(&shadows);
        style.box_shadow_css = None;
    } else {
        let css = list.iter().map(Shadow::css).collect::<Vec<_>>().join(", ");
        crate::style::apply_animation_property_value(style, "box-shadow", &css);
    }
}

pub(in crate::css) fn compatible(a: &[Shadow], b: &[Shadow]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.inset == b.inset)
}

pub(in crate::css) fn combine(a: &[Shadow], b: &[Shadow], weight: f32, accumulate: bool) -> Option<Vec<Shadow>> {
    if !compatible(a, b) { return None; }
    (0..a.len().max(b.len())).map(|i| {
        let clear = Shadow::pixels([0.; 4], CssColor::Rgba([0; 4]), a.get(i).or(b.get(i))?.inset);
        let a = a.get(i).unwrap_or(&clear);
        let b = b.get(i).unwrap_or(&clear);
        let lengths = std::array::from_fn(|i| {
            if accumulate { add_length(&a.lengths[i], &b.lengths[i], weight) }
            else { super::super::interpolate_transform_length(&a.lengths[i], &b.lengths[i], weight) }
        });
        let color = if accumulate { a.color.add_scaled(b.color, weight) }
            else { a.color.interpolate_default(b.color, weight) };
        Some(Shadow { lengths, color, inset: a.inset })
    }).collect()
}
