use super::gradient::{length, nonnegative_length_percentage, nonnegative_length, position, Context};
use super::{split_top_level, split_ws_paren};

macro_rules! image_properties {
    ($(($name:literal, $initial:literal)),+ $(,)?) => {
        pub(super) const INITIAL: &[(&str, &str)] = &[$(($name, $initial)),+];

        pub(crate) fn property(name: &str) -> Option<(&'static str, &'static str)> {
            match name {
                $($name => Some(($name, $initial)),)+
                "-webkit-box-decoration-break" => Some(("box-decoration-break", "slice")),
                _ => None,
            }
        }
    };
}

image_properties! {
    ("background-size", "auto"),
    ("mask-size", "auto"),
    ("background-repeat", "repeat"),
    ("mask-repeat", "repeat"),
    ("background-attachment", "scroll"),
    ("background-blend-mode", "normal"),
    ("background-position", "0% 0%"),
    ("mask-position", "0% 0%"),
    ("background-position-x", "0%"),
    ("background-position-y", "0%"),
    ("mask-origin", "border-box"),
    ("mask-clip", "border-box"),
    ("mask-composite", "add"),
    ("mask-mode", "match-source"),
    ("mask-type", "luminance"),
    ("box-decoration-break", "slice"),
    ("clip-rule", "nonzero"),
    ("clip", "auto"),
    ("object-position", "50% 50%"),
    ("object-view-box", "none"),
    ("shape-outside", "none"),
    ("border-shape", "none"),
    ("corner-shape", "superellipse(1)"),
    ("corner-start-start-shape", "superellipse(1)"),
    ("corner-start-end-shape", "superellipse(1)"),
    ("corner-end-end-shape", "superellipse(1)"),
    ("corner-end-start-shape", "superellipse(1)"),
    ("corner-block-start-shape", "superellipse(1)"),
    ("corner-block-end-shape", "superellipse(1)"),
    ("corner-inline-start-shape", "superellipse(1)"),
    ("corner-inline-end-shape", "superellipse(1)"),
    ("corner-top-left-shape", "superellipse(1)"),
    ("corner-top-right-shape", "superellipse(1)"),
    ("corner-bottom-right-shape", "superellipse(1)"),
    ("corner-bottom-left-shape", "superellipse(1)"),
    ("corner-top-shape", "superellipse(1)"),
    ("corner-right-shape", "superellipse(1)"),
    ("corner-bottom-shape", "superellipse(1)"),
    ("corner-left-shape", "superellipse(1)"),
    ("shape-margin", "0px"),
    ("shape-image-threshold", "0"),
    ("image-rendering", "auto"),
    ("image-orientation", "from-image"),
    ("border-image-slice", "100%"),
    ("border-image-repeat", "stretch"),
    ("border-image-width", "1"),
    ("border-image-outset", "0"),
    ("background-clip", "border-box"),
    ("background-origin", "padding-box"),
    ("object-fit", "fill"),
}

fn size(words: &[&str], context: Option<Context>) -> Option<String> {
    let component = |v: &str| {
        if v == "auto" {
            return Some(v.to_owned());
        }
        nonnegative_length_percentage(v, context)
    };
    match words {
        [v @ ("cover" | "contain")] => Some((*v).into()),
        [v] | [v, "auto"] => {
            let w = component(v)?;
            Some(if w == "auto" { w } else { format!("{w} auto") })
        }
        [a, b] => Some(format!("{} {}", component(a)?, component(b)?)),
        _ => None,
    }
}

fn repeat(words: &[&str]) -> Option<String> {
    let valid = |v: &str| matches!(v, "repeat" | "space" | "round" | "no-repeat");
    match words {
        [v] if valid(v) || matches!(*v, "repeat-x" | "repeat-y") => Some((*v).into()),
        ["repeat", "no-repeat"] => Some("repeat-x".into()),
        ["no-repeat", "repeat"] => Some("repeat-y".into()),
        [a, b] if valid(a) && valid(b) => Some(if a == b { (*a).into() } else { words.join(" ") }),
        _ => None,
    }
}

pub(super) fn compress(values: &mut Vec<String>) {
    if values.len() == 4 && values[1] == values[3] {
        values.pop();
    }
    if values.len() == 3 && values[0] == values[2] {
        values.pop();
    }
    if values.len() == 2 && values[0] == values[1] {
        values.pop();
    }
}

pub(crate) fn border_image_number(value: &str) -> Option<f32> {
    if value.contains('(') { super::math::number(value) }
    else { value.parse::<f32>().ok().filter(|n| n.is_finite()) }
}

fn border_components(name: &str, words: &[&str], context: Option<Context>) -> Option<String> {
    let mut values = Vec::new();
    let mut fill = false;
    for (index, &word) in words.iter().enumerate() {
        if word == "fill" && name == "border-image-slice" {
            if fill || (index != 0 && index + 1 != words.len()) {
                return None;
            }
            fill = true;
            continue;
        }
        let value = if let Some(n) = border_image_number(word) {
            if !word.contains('(') && n < 0.0 {
                return None;
            }
            if context.is_none() && word.contains('(') {
                super::math::specified_channel_math(word, false)?
            } else {
                n.max(0.0).to_string()
            }
        } else if name == "border-image-width" && word == "auto" {
            word.into()
        } else if name == "border-image-outset" {
            nonnegative_length(word, context)?
        } else {
            if name == "border-image-slice" {
                super::math::number_percentage(word)?;
            }
            nonnegative_length_percentage(word, context)?
        };
        values.push(value);
    }
    if values.is_empty() || values.len() > 4 {
        return None;
    }
    compress(&mut values);
    if fill {
        values.push("fill".into());
    }
    Some(values.join(" "))
}

pub(crate) fn animation_axis_position(name: &str, value: &str) -> Option<String> {
    axis_position(name, &split_ws_paren(value), None, true)
}

pub(super) fn apply_position(style: &mut crate::LayoutStyle, name: &str, value: &str) {
    let initial = matches!(value.trim(), "initial" | "unset" | "revert" | "revert-layer");
    if name != "background-position" {
        let css = if initial { "0%" } else { split_top_level(value, ',')[0].trim() };
        if let Some(css) = animation_axis_position(name, css) {
            let axis = super::parse_background_position(&css).x;
            if name.ends_with("-x") { style.background_position.x = axis; }
            else { style.background_position.y = axis; }
        }
        return;
    }
    let value = if initial { "0% 0%" } else { value };
    let mut axes = [Vec::new(), Vec::new()];
    for layer in split_top_level(value, ',') {
        let (x, y) = if layer.trim() == "inherit" { ("inherit".into(), "inherit".into()) }
            else if let Some(pair) = super::gradient::position_components(&split_ws_paren(layer.trim()), None, false) { pair }
            else { return };
        axes[0].push(x);
        axes[1].push(y);
    }
    style.background_position = super::parse_background_position(value);
    for (axis, name) in axes.into_iter().zip(["background-position-x", "background-position-y"]) {
        if axis.len() == 1 && axis[0] == "0%" {
            if let Some(map) = &mut style.image_longhands { std::sync::Arc::make_mut(map).remove(name); }
        } else {
            std::sync::Arc::make_mut(style.image_longhands.get_or_insert_with(Default::default)).insert(name, axis.join(", "));
        }
    }
}

fn axis_position(name: &str, words: &[&str], context: Option<Context>, computed_keywords: bool) -> Option<String> {
    let (start, end) = if name.ends_with("-x") {
        ("left", "right")
    } else {
        ("top", "bottom")
    };
    match words {
        [w] if *w == start || *w == end || *w == "center" => Some(
            if !computed_keywords {
                *w
            } else if *w == start {
                "0%"
            } else if *w == end {
                "100%"
            } else {
                "50%"
            }
            .into(),
        ),
        [w] => length(w, context),
        [edge, offset] if *edge == start || *edge == end => {
            let n = length(offset, context)?;
            if !computed_keywords {
                return Some(format!("{edge} {n}"));
            }
            if *edge == start {
                return Some(n);
            }
            if let Some(p) = n.strip_suffix('%') {
                return Some(format!("{}%", 100.0 - p.parse::<f32>().ok()?));
            }
            if let Some(abs) = n.strip_prefix('-') {
                return Some(format!("calc(100% + {abs})"));
            }
            Some(format!("calc(100% - {n})"))
        }
        _ => None,
    }
}

fn clip_edges(value: &str) -> Option<[&str; 4]> {
    let inner = value.strip_prefix("rect(")?.strip_suffix(')')?;
    let comma = split_top_level(inner, ',');
    let words = if comma.len() == 1 { split_ws_paren(inner) } else { comma };
    words.try_into().ok()
}

pub(super) fn serialize(name: &str, value: &str, context: Option<Context>) -> Option<String> {
    match name {
        _ if name.starts_with("corner-") => return super::border_shape::serialize_corners(name, value, context.is_some()),
        "border-shape" if value == "none" => return Some("none".into()),
        "border-shape" => return super::border_shape::BorderShape::serialize(value, context),
        "shape-outside" => return super::shape::Shape::outside(value, context).map(|s| s.outside_css())
            .or_else(|| super::image_values::image(value, context)),
        "shape-margin" => return nonnegative_length_percentage(value, context),
        "shape-image-threshold" => {
            let fonts = context.map_or([16.; 2], |c| [c.font, c.root]);
            let (number, _) = crate::color::numeric(value, fonts)?;
            return Some(if context.is_some() { number.clamp(0., 1.) } else { number }.to_string());
        }
        _ => {}
    }
    let mut layers = Vec::new();
    for layer in split_top_level(value, ',') {
        let words = split_ws_paren(layer.trim());
        let s = match name {
            "object-view-box" if value.trim() == "none" => return Some("none".into()),
            "object-view-box" => {
                if words.len() != 1 || layer != value { return None; }
                let shape = super::shape::Shape::parse(layer, context)?;
                if !matches!(shape.outline, super::shape::Outline::Inset { .. }) { return None; }
                shape.css()
            }
            "clip" if layer.trim() == "auto" => "auto".into(),
            "clip" => {
                let mut sides = Vec::new();
                for edge in clip_edges(layer.trim())? {
                    let edge = edge.trim();
                    let component = if edge == "auto" { "auto".into() }
                        else if edge.contains('%') { return None }
                        else { length(edge, context)? };
                    sides.push(component);
                }
                format!("rect({})", sides.join(", "))
            }
            "background-clip" if matches!(words.as_slice(), ["border-area","text"] | ["text","border-area"]) => "border-area text".into(),
            "mask-size" | "background-size" => size(&words, context)?,
            "mask-repeat" | "background-repeat" => repeat(&words)?,
            "background-position-x" | "background-position-y" => {
                axis_position(name, &words, context, context.is_some())?
            }
            "background-position" | "mask-position" | "object-position" => {
                let s = if name == "background-position" {
                    super::gradient::background_position(&words, context)
                } else {
                    position(&words, context)
                }?;
                if s.is_empty() {
                    if context.is_some() {
                        "50% 50%".into()
                    } else {
                        "center center".into()
                    }
                } else {
                    s.strip_prefix("at ")?.into()
                }
            }
            "border-image-slice" | "border-image-width" | "border-image-outset" => {
                border_components(name, &words, context)?
            }
            "border-image-repeat"
                if (1..=2).contains(&words.len())
                    && words
                        .iter()
                        .all(|s| matches!(*s, "repeat" | "stretch" | "round" | "space")) =>
            {
                if words.len() == 2 && words[0] == words[1] {
                    words[0].into()
                } else {
                    words.join(" ")
                }
            }
            _ => {
                let [v] = words.as_slice() else { return None };
                let valid = match name {
                    "background-origin" => {
                        matches!(*v, "border-box" | "padding-box" | "content-box")
                    }
                    "background-clip" => {
                        matches!(*v, "border-box" | "padding-box" | "content-box" | "text" | "border-area")
                    }
                    "object-fit" => {
                        matches!(*v, "contain" | "cover" | "fill" | "none" | "scale-down")
                    }
                    "background-blend-mode" => super::blend_keyword(v).is_some_and(|mode| mode != "plus-lighter"),
                    "background-attachment" => matches!(*v, "scroll" | "local" | "fixed"),
                    "mask-clip" | "mask-origin" => {
                        matches!(
                            *v,
                            "border-box"
                                | "padding-box"
                                | "content-box"
                                | "fill-box"
                                | "stroke-box"
                                | "view-box"
                        ) || (name == "mask-clip" && *v == "no-clip")
                    }
                    "mask-mode" => matches!(*v, "alpha" | "luminance" | "match-source"),
                    "mask-composite" => matches!(*v, "add" | "subtract" | "intersect" | "exclude"),
                    "box-decoration-break" | "-webkit-box-decoration-break" => matches!(*v, "slice" | "clone"),
                    "clip-rule" => matches!(*v, "nonzero" | "evenodd"),
                    "mask-type" => matches!(*v, "alpha" | "luminance"),
                    "image-orientation" => matches!(*v, "none" | "from-image"),
                    "image-rendering" => matches!(
                        *v,
                        "auto" | "pixelated" | "crisp-edges" | "-webkit-optimize-contrast"
                    ),
                    _ => false,
                };
                if !valid {
                    return None;
                }
                (*v).into()
            }
        };
        layers.push(s);
    }
    if layers.len() > 1
        && !(name.starts_with("background-") || name.starts_with("mask-") && name != "mask-type")
    {
        return None;
    }
    Some(layers.join(", "))
}

fn radius_axes(name: &str, value: &str, context: Option<Context>) -> Option<Vec<Vec<String>>> {
    let shorthand = name == "border-radius" || name == "-webkit-border-radius";
    let mut parts = split_top_level(value, '/');
    if name == "-webkit-border-radius" && parts.len() == 1 {
        let pair = split_ws_paren(value);
        if pair.len() == 2 { parts = pair; }
    }
    if parts.len() > if shorthand { 2 } else { 1 } { return None; }
    let limit = if shorthand { 4 } else { 2 };
    parts.into_iter().map(|part| {
        let words = split_ws_paren(part);
        if !(1..=limit).contains(&words.len()) { return None; }
        let mut sizes = words.into_iter().map(|w| nonnegative_length_percentage(w, context))
            .collect::<Option<Vec<_>>>()?;
        compress(&mut sizes);
        Some(sizes)
    }).collect()
}

pub(super) fn radius(name: &str, value: &str, context: Option<Context>) -> Option<String> {
    let mut axes = radius_axes(name, value, context)?;
    axes.dedup();
    Some(axes.into_iter().map(|axis| axis.join(" ")).collect::<Vec<_>>().join(" / "))
}

pub(super) const CORNERS: [&str; 4] = [
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
];

pub(super) fn is_radius(name: &str) -> bool {
    matches!(name, "border-radius" | "-webkit-border-radius") || CORNERS.contains(&name)
}

pub(super) fn apply_radius(style: &mut crate::LayoutStyle, name: &str, value: &str) {
    let value = value.trim();
    let shorthand = name == "border-radius" || name == "-webkit-border-radius";
    if value.eq_ignore_ascii_case("inherit") {
        let values = std::sync::Arc::make_mut(style.image_longhands.get_or_insert_with(Default::default));
        for key in CORNERS {
            if shorthand || key == name { values.insert(key, "inherit".into()); }
        }
        return;
    }
    let value = if matches!(value, "initial" | "unset" | "revert" | "revert-layer") { "0" } else { value };
    let Some(axes) = radius_axes(name, value, None) else { return };
    let mut store = |index: usize, x: &str, y: &str| {
        let key = CORNERS[index];
        let direct = |axis: &str| {
            if let Some(n) = axis.strip_suffix('%') {
                return Some(crate::RadiusValue::percentage(n.parse::<f32>().ok()? / 100.));
            }
            Some(crate::RadiusValue::pixels(axis.strip_suffix("px")?.parse().ok()?))
        };
        let (rx, ry) = (direct(x), direct(y));
        *style.border_model.radii.corners_mut()[index] = crate::CornerRadius {
            x: rx.unwrap_or_default(), y: ry.unwrap_or_default(),
        };
        if rx.is_some() && ry.is_some() && x != "0%" && y != "0%" {
            if let Some(map) = &mut style.image_longhands { std::sync::Arc::make_mut(map).remove(key); }
        } else {
            std::sync::Arc::make_mut(style.image_longhands.get_or_insert_with(Default::default))
                .insert(key, format!("{x} {y}"));
        }
    };
    if shorthand {
        fn expand(axis: &[String]) -> Option<[&str; 4]> {
            crate::border::expand_sides(&axis.iter().collect::<Vec<_>>()).map(|s| s.as_array().map(String::as_str))
        }
        let (Some(x), Some(y)) = (expand(&axes[0]), expand(axes.last().unwrap())) else { return };
        for index in 0..4 { store(index, x[index], y[index]); }
    } else if let Some(index) = CORNERS.iter().position(|&key| key == name) {
        store(index, &axes[0][0], axes[0].last().unwrap());
    }
}

pub(crate) fn radius_lengths(style: &crate::LayoutStyle) -> impl Iterator<Item = &str> {
    style.image_longhands.iter().flat_map(|map| CORNERS.iter().filter_map(|name| map.get(name).map(String::as_str)))
}

pub(crate) fn inherits_radii(style: &crate::LayoutStyle) -> bool {
    style.image_longhands.as_ref().is_some_and(|m|
        CORNERS.iter().any(|name| m.get(name).is_some_and(|v| v == "inherit")))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ComputedCorner {
    pub(crate) index: usize,
    pub(crate) css: [String; 2],
    pub(crate) needs_basis: [bool; 2],
}

pub(crate) type CornerValues = Option<std::sync::Arc<[ComputedCorner]>>;

pub(crate) fn resolve_lengths(
    style: &mut crate::LayoutStyle, inherited: Option<(crate::BorderRadii, &CornerValues)>,
    [em, rem, ch]: [f32; 3], vw: f32, vh: f32,
) {
    style.computed_corners = None;
    let Some(values) = &style.image_longhands else {
        return;
    };
    style.legacy_clip = values.get("clip").and_then(|v| clip_edges(v)).and_then(|edges| {
        let mut sides = [None; 4];
        for (i, edge) in edges.iter().enumerate() {
            if edge.trim() != "auto" {
                sides[i] = Some(super::resolve_contextual_length(edge.trim(), em, rem, vw, vh, 0.0)?);
            }
        }
        Some(sides)
    });
    let mut retained = Vec::new();
    let line = || crate::inline::used_line_height(style);
    let context = Some(Context { font: em, root: rem, zero_advance: Some(&|| ch), viewport: (vw * 100., vh * 100.),
        line: &line, current: style.color.unwrap_or(crate::color::BLACK), dark: style.color_scheme_dark, base: None });
    let mut radii = style.border_model.radii;
    for (index, (key, corner)) in CORNERS.iter().zip(radii.corners_mut()).enumerate() {
        let Some(value) = values.get(key) else { continue };
        if value == "inherit" {
            if let Some((parent, extra)) = inherited {
                *corner = parent.corners()[index];
                retained.extend(extra.iter().flat_map(|list| list.iter()).find(|c| c.index == index).cloned());
            } else {
                *corner = crate::CornerRadius::default();
            }
            continue;
        }
        let words = split_ws_paren(value);
        let [x, y] = words.as_slice() else { continue };
        let axis = |text| {
            let css = nonnegative_length_percentage(text, context)?;
            let linear = super::math::pixel_percentage(&css);
            let (px, percent) = linear.unwrap_or_default();
            let radius = crate::RadiusValue { length: px.unwrap_or(0.), percentage: percent.unwrap_or(0.) / 100. };
            Some((css, radius, linear.is_none()))
        };
        let (Some((x, rx, late_x)), Some((y, ry, late_y))) = (axis(x), axis(y)) else { continue };
        *corner = crate::CornerRadius { x: rx, y: ry };
        if late_x || late_y || x.contains('%') || y.contains('%') {
            retained.push(ComputedCorner { index, css: [x, y], needs_basis: [late_x, late_y] });
        }
    }
    style.border_model.radii = radii;
    if !retained.is_empty() {
        style.computed_corners = Some(retained.into());
    }
}

pub(super) fn computed_radii(
    style: &crate::LayoutStyle,
    out: &mut std::collections::HashMap<&'static str, String>,
) {
    let css = |r: crate::RadiusValue| super::math::pixel_percentage_css(
        (r.length != 0. || r.percentage == 0.).then_some(r.length),
        (r.percentage != 0.).then_some(r.percentage * 100.),
        true,
    );
    let r = style.border_model.radii;
    let mut x = Vec::new();
    let mut y = Vec::new();
    for (index, (name, corner)) in
        CORNERS
            .iter()
            .copied()
            .zip(r.corners()).enumerate()
    {
        let [a, b] = style.computed_corners.iter().flat_map(|v| v.iter()).find(|c| c.index == index)
            .map(|c| c.css.clone()).unwrap_or_else(|| [css(corner.x), css(corner.y)]);
        out.insert(
            name,
            if a == b {
                a.clone()
            } else {
                format!("{a} {b}")
            },
        );
        x.push(a);
        y.push(b);
    }
    super::logical_flow::computed_corners(style, out);
    compress(&mut x);
    compress(&mut y);
    let a = x.join(" ");
    let b = y.join(" ");
    out.insert(
        "border-radius",
        if a == b { a } else { format!("{a} / {b}") },
    );
}
