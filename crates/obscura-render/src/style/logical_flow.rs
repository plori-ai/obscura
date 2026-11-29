use crate::{Dimension, Edges, LayoutStyle, WritingMode};
use super::{Side, physical_sides_for_flow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family { ScrollMargin, ScrollPadding, Margin, Padding, Inset, Float, Clear, Radius }

pub(crate) const LOGICAL_CORNERS: [&str; 4] = ["border-start-start-radius", "border-start-end-radius",
    "border-end-start-radius", "border-end-end-radius"];

fn logical_corner(name: &str) -> Option<usize> {
    match name {
        "border-start-start-radius" => Some(0), "border-start-end-radius" => Some(1),
        "border-end-start-radius" => Some(2), "border-end-end-radius" => Some(3), _ => None,
    }
}

fn physical_corner(sides: [Side; 4], corner: usize) -> &'static str {
    let inline = sides[corner % 2];
    let block = sides[2 + corner / 2];
    let top = matches!(inline, Side::Top) || matches!(block, Side::Top);
    let left = matches!(inline, Side::Left) || matches!(block, Side::Left);
    super::decoration::CORNERS[match (top, left) {
        (true, true) => 0, (true, false) => 1, (false, false) => 2, (false, true) => 3,
    }]
}

impl Family {
    fn of(name: &str) -> Option<Self> {
        match name {
            n if n.starts_with("scroll-margin") => Some(Self::ScrollMargin),
            n if n.starts_with("scroll-padding") => Some(Self::ScrollPadding),
            "border-radius" | "border-top-left-radius" | "border-top-right-radius" | "border-bottom-right-radius"
            | "border-bottom-left-radius" | "border-start-start-radius" | "border-start-end-radius"
            | "border-end-start-radius" | "border-end-end-radius" => Some(Self::Radius),
            "float" => Some(Self::Float), "clear" => Some(Self::Clear),
            "margin" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left"
            | "margin-inline" | "margin-block" | "margin-inline-start" | "margin-inline-end" | "margin-block-start" | "margin-block-end" => Some(Self::Margin),
            "padding" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left"
            | "padding-inline" | "padding-block" | "padding-inline-start" | "padding-inline-end" | "padding-block-start" | "padding-block-end" => Some(Self::Padding),
            "inset" | "top" | "right" | "bottom" | "left"
            | "inset-inline" | "inset-block" | "inset-inline-start" | "inset-inline-end" | "inset-block-start" | "inset-block-end" => Some(Self::Inset),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Base {
    Scroll([&'static str; 4], [Option<String>; 4]),
    Radius(crate::BorderRadii, [Option<String>; 4]),
    Float(Option<crate::Float>), Clear(Option<crate::Clear>),
    Margin(Edges, [bool; 4], [Option<f32>; 4], [Option<Dimension>; 4], [Option<String>; 4]),
    Padding(Edges, [Option<f32>; 4], [Option<Dimension>; 4], [Option<String>; 4]),
    Inset([Option<Dimension>; 4], [Option<String>; 4]),
}

impl Base {
    fn capture(s: &LayoutStyle, family: Family) -> Self {
        match family {
            Family::ScrollMargin | Family::ScrollPadding => {
                let names = if family == Family::ScrollMargin { super::scroll_snap::MARGINS } else { super::scroll_snap::PADDINGS };
                Self::Scroll(names, names.map(|name| s.longhands.as_ref().and_then(|m| m.get(name)).cloned()))
            }
            Family::Radius => Self::Radius(s.border_model.radii, super::decoration::CORNERS.map(|name|
                s.image_longhands.as_ref().and_then(|values| values.get(name)).cloned())),
            Family::Float => Self::Float(s.float),Family::Clear => Self::Clear(s.clear),
            Family::Margin => Self::Margin(s.margin,s.margin_auto,s.margin_percent,s.margin_relative,s.margin_expressions.clone()),
            Family::Padding => Self::Padding(s.padding,s.padding_percent,s.padding_relative,s.padding_expressions.clone()),
            Family::Inset => Self::Inset(s.inset,s.inset_expressions.clone()),
        }
    }

    fn restore(&self, s: &mut LayoutStyle) {
        match self {
            Self::Scroll(names, values) => {
                if let Some(map) = s.longhands.as_mut() {
                    let map = std::sync::Arc::make_mut(map);
                    for (&key, value) in names.iter().zip(values) {
                        if let Some(v) = value { map.insert(key, v.clone()); } else { map.remove(key); }
                    }
                }
            }
            Self::Radius(radii, values) => {
                s.border_model.radii = *radii;
                for (name, value) in super::decoration::CORNERS.into_iter().zip(values) {
                    if let Some(value) = value {
                        std::sync::Arc::make_mut(s.image_longhands.get_or_insert_with(Default::default)).insert(name, value.clone());
                    } else if let Some(map) = s.image_longhands.as_mut().filter(|map| map.contains_key(name)) {
                        std::sync::Arc::make_mut(map).remove(name);
                    }
                }
            }
            Self::Float(v) => s.float = *v,Self::Clear(v) => s.clear = *v,
            Self::Margin(px, auto, percent, relative, expr) => {
                s.margin = *px; s.margin_auto = *auto; s.margin_percent = *percent; s.margin_relative = *relative;
                s.margin_expressions.clone_from(expr);
            }
            Self::Padding(px, percent, relative, expr) => {
                s.padding = *px; s.padding_percent = *percent; s.padding_relative = *relative;
                s.padding_expressions.clone_from(expr);
            }
            Self::Inset(dim, expr) => { s.inset = *dim; s.inset_expressions.clone_from(expr); }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FlowCascade {
    bases: Vec<(Family, Base)>,
    declarations: Vec<(String, String)>,
    applied: (WritingMode, bool),
}

fn axes(s: &LayoutStyle) -> (WritingMode, bool) {
    (s.writing_mode.unwrap_or_default(), s.direction == Some(taffy::Direction::Rtl))
}

pub(super) fn apply(s: &mut LayoutStyle, name: &str, value: &str) -> bool {
    let logical = name.contains("inline") || name.contains("block") || logical_corner(name).is_some() || matches!(name,"float"|"clear") && matches!(value,"inline-start"|"inline-end");
    if !logical && s.flow_cascade.is_none() { return false; }
    let Some(family) = Family::of(name) else { return false };
    let mut cascade = s.flow_cascade.take().unwrap_or_default();
    let tracked = cascade.bases.iter().any(|(f, _)| *f == family);
    if !logical && !tracked { s.flow_cascade = Some(cascade); return false; }
    if !tracked { cascade.bases.push((family, Base::capture(s, family))); }
    cascade.declarations.push((name.into(),value.into()));
    cascade.applied = axes(s);
    mapped(s, name, value);
    s.flow_cascade = Some(cascade);
    true
}

fn mapped(s: &mut LayoutStyle, name: &str, value: &str) {
    if super::scroll_snap::edges(name).is_some() { super::scroll_snap::apply_edges(s, name, value); return; }
    if let Some(corner) = logical_corner(name) {
        let sides = physical_sides_for_flow(s.writing_mode.unwrap_or_default(), s.direction.unwrap_or(taffy::Direction::Ltr));
        super::apply_value(s, physical_corner(sides, corner), value);
        return;
    }
    if matches!(name,"float"|"clear") && matches!(value,"inline-start"|"inline-end") {
        let rtl = s.direction == Some(taffy::Direction::Rtl);
        let right = (value == "inline-end") != rtl;
        if name == "clear" { s.clear = Some(if right { crate::Clear::Right } else { crate::Clear::Left }); }
        else { s.float = Some(if right { crate::Float::Right } else { crate::Float::Left }); }
        return;
    }
    let Some((group, logical)) = name.split_once('-') else { super::apply_value(s,name,value); return };
    let sides = physical_sides_for_flow(s.writing_mode.unwrap_or_default(),s.direction.unwrap_or(taffy::Direction::Ltr));
    let physical = |side| match side { Side::Top => 0, Side::Right => 1, Side::Bottom => 2, Side::Left => 3 };
    let indices: &[usize] = match logical {
        "inline" => &[0,1], "block" => &[2,3], "inline-start" => &[0], "inline-end" => &[1],
        "block-start" => &[2], "block-end" => &[3], _ => { super::apply_value(s,name,value); return; }
    };
    let (a,b) = if indices.len() == 2 { super::two(value) } else { (value,value) };
    for (&i, val) in indices.iter().zip([a,b]) {
        let side = physical(sides[i]);
        match group {
            "margin" => super::set_margin_side(s,side,val),
            "padding" => super::set_padding_side(s,side,val),
            "inset" => super::set_inset_side(s,side,val),
            _ => {}
        }
    }
}

pub(crate) fn inherit_axes(style: &mut LayoutStyle, mode: WritingMode, direction: taffy::Direction) -> (WritingMode, taffy::Direction) {
    let mode = *style.writing_mode.get_or_insert(mode);
    let direction = *style.direction.get_or_insert(direction);
    super::flow_size::resolve(style);
    resolve(style);
    (mode, direction)
}

pub(crate) fn resolve(s: &mut LayoutStyle) {
    let flow = axes(s);
    if s.flow_cascade.as_ref().is_none_or(|c| c.applied == flow) { return; }
    let mut cascade = s.flow_cascade.take().unwrap();
    for (_, base) in &cascade.bases { base.restore(s); }
    for (name,value) in &cascade.declarations { mapped(s,name,value); }
    cascade.applied = flow;
    s.flow_cascade = Some(cascade);
}


pub(crate) fn keyframe_precedence(name: &str) -> Option<(bool, bool)> {
    let family = name.split('-').next()?;
    if !matches!(family, "margin" | "padding" | "inset") { return None; }
    let side = name.strip_prefix(family)?.trim_start_matches('-');
    Some(match side {
        "inline" | "block" => (false, false),
        "" => (false, true),
        "inline-start" | "inline-end" | "block-start" | "block-end" => (true, false),
        "left" | "right" | "top" | "bottom" => (true, true),
        _ => return None,
    })
}

fn computed_pair(out: &mut std::collections::HashMap<&'static str, String>, keys: [&'static str; 3]) {
    let (Some(start), Some(end)) = (out.get(keys[1]), out.get(keys[2])) else { return };
    let css = if start == end { start.clone() } else { format!("{start} {end}") };
    out.insert(keys[0], css);
}

fn computed_sides(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>,
    physical: [&'static str; 4], logical: [[&'static str; 3]; 2]) {
    let sides = physical_sides_for_flow(style.writing_mode.unwrap_or_default(), style.direction.unwrap_or(taffy::Direction::Ltr));
    for (keys, sides) in logical.into_iter().zip(sides.chunks_exact(2)) {
        for (i, side) in sides.iter().enumerate() {
            if let Some(value) = out.get(physical[*side as usize]).cloned() {
                out.insert(keys[i + 1], value);
            }
        }
        computed_pair(out, keys);
    }
}

pub(crate) fn computed_insets(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>, values: [String; 4]) {
    let physical = ["top", "right", "bottom", "left"];
    out.extend(physical.into_iter().zip(values));
    computed_sides(style, out, physical, [
        ["inset-inline", "inset-inline-start", "inset-inline-end"],
        ["inset-block", "inset-block-start", "inset-block-end"],
    ]);
}

fn computed_size_limit(value: &str, style: &LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    let font = style.font_size.unwrap_or(16.);
    let context = super::gradient::Context { font, root, viewport, zero_advance: None, line: &|| font * 1.2,
        dark: style.color_scheme_dark, base: None, current: style.color.unwrap_or(crate::color::BLACK) };
    let css = super::gradient::length(value, Some(context))
        .or_else(|| super::computed_animation_length(value, style, root, viewport))?;
    if css.strip_suffix('%').and_then(|n| n.parse::<f32>().ok()).is_some_and(|n| n < 0.) {
        return Some("0%".into());
    }
    Some(css)
}

pub(crate) fn computed_box_values(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>,
    root_font_size: f32, viewport: (f32, f32)) {
    let vertical = usize::from(style.writing_mode.unwrap_or_default() != WritingMode::HorizontalTb);
    let sizes = [
        (["width", "height"], ["inline-size", "block-size"]),
        (["min-width", "min-height"], ["min-inline-size", "min-block-size"]),
        (["max-width", "max-height"], ["max-inline-size", "max-block-size"]),
    ];
    for (group, (physical, logical)) in sizes.into_iter().enumerate() {
        for (i, name) in logical.into_iter().enumerate() {
            let axis = i ^ vertical;
            let computed = style.size_expressions[group * 2 + axis].as_deref()
                .filter(|value| group != 0 && value.contains('%'))
                .and_then(|value| computed_size_limit(value, style, root_font_size, viewport))
                .filter(|value| value.contains('%'));
            out.insert(name, computed.unwrap_or_else(|| out[physical[axis]].clone()));
        }
    }
    for (physical, logical) in [
        (["margin-top", "margin-right", "margin-bottom", "margin-left"],
         [["margin-inline", "margin-inline-start", "margin-inline-end"], ["margin-block", "margin-block-start", "margin-block-end"]]),
        (["padding-top", "padding-right", "padding-bottom", "padding-left"],
         [["padding-inline", "padding-inline-start", "padding-inline-end"], ["padding-block", "padding-block-start", "padding-block-end"]]),
    ] {
        computed_sides(style, out, physical, logical);
    }
}


pub(super) fn computed_corners(style: &LayoutStyle, out: &mut std::collections::HashMap<&'static str, String>) {
    let sides = physical_sides_for_flow(style.writing_mode.unwrap_or_default(), style.direction.unwrap_or(taffy::Direction::Ltr));
    for (i, logical) in LOGICAL_CORNERS.into_iter().enumerate() {
        out.insert(logical, out[physical_corner(sides, i)].clone());
    }
}
