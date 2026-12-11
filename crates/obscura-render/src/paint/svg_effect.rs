use super::*;
use crate::style::image_values::ImageSource;
use std::fmt::Write;

pub(super) struct Effect {
    pub node: NodeId,
    pub id: String,
    pub offset: usize,
}

pub(super) fn free_id(tree: &DomTree, node: NodeId, suffix: &str) -> String {
    let mut id = format!("obscura-svg-{}-{suffix}", node.raw());
    while tree.get_element_by_id(&id).is_some() {
        id.push('_')
    }
    id
}

fn path_text(path: &tiny_skia::Path) -> String {
    use tiny_skia::PathSegment::*;
    let mut d = String::new();
    for s in path.segments() {
        match s {
            MoveTo(p) => write!(d, "M{} {}", p.x, p.y),
            LineTo(p) => write!(d, "L{} {}", p.x, p.y),
            QuadTo(a, b) => write!(d, "Q{} {} {} {}", a.x, a.y, b.x, b.y),
            CubicTo(a, b, c) => write!(d, "C{} {} {} {} {} {}", a.x, a.y, b.x, b.y, c.x, c.y),
            Close => write!(d, "Z"),
        }
        .unwrap()
    }
    d
}

fn linear_mask(
    style: &crate::LayoutStyle,
    rect: crate::Rect,
    id: &str,
    gradient: &str,
    rem: f32,
    viewport: (f32, f32),
) -> Option<String> {
    let [ImageSource::Gradient(image)] = style.mask_images.as_deref()? else {
        return None;
    };
    let crate::BackgroundGradientLayer::Linear {
        angle,
        stops,
        stop_positions,
        repeating,
    } = &image.layer
    else {
        return None;
    };
    let prop = |name| {
        style
            .image_longhands
            .as_ref()
            .and_then(|m| m.get(name))
            .map(String::as_str)
    };
    let components = split_background_size_components(prop("mask-size").unwrap_or("auto"));
    let em = style.font_size.unwrap_or(16.0);
    let length = |s: &str, basis: f32| {
        crate::style::resolve_contextual_length(
            s,
            em,
            rem,
            viewport.0 / 100.0,
            viewport.1 / 100.0,
            basis,
        )
    };
    let w = components
        .first()
        .and_then(|s| length(s, rect.width))
        .unwrap_or(rect.width);
    let h = components
        .get(1)
        .and_then(|s| length(s, rect.height))
        .unwrap_or(rect.height);
    let pos = crate::style::parse_background_position(prop("mask-position").unwrap_or("0% 0%"));
    let tx = rect.x + pos.x.resolve(rect.width - w);
    let ty = rect.y + pos.y.resolve(rect.height - h);
    let (dx, dy) = (angle.to_radians().sin(), -angle.to_radians().cos());
    let line = dx.abs() * w + dy.abs() * h;
    if line <= 0.0 {
        return None;
    }
    let mut positions = stops.to_vec();
    for (stop, text) in positions.iter_mut().zip(stop_positions) {
        if let Some(pos) = text.as_deref().and_then(|p| length(p, line)) {
            stop.1 = Some(pos / line)
        }
    }
    let spread = if *repeating { "repeat" } else { "pad" };
    let mut defs=format!("<linearGradient id='{gradient}' gradientUnits='userSpaceOnUse' x1='{}' y1='{}' x2='{}' y2='{}' spreadMethod='{spread}'>",tx+(w-dx*line)*0.5,ty+(h-dy*line)*0.5,tx+(w+dx*line)*0.5,ty+(h+dy*line)*0.5);
    let luminance = prop("mask-mode") == Some("luminance");
    for (offset, [r, g, b, a]) in normalized_stops(&positions) {
        let color = if luminance {
            format!("rgb({r},{g},{b})")
        } else {
            "white".into()
        };
        write!(
            defs,
            "<stop offset='{offset}' stop-color='{color}' stop-opacity='{}'/>",
            a as f32 / 255.0
        )
        .unwrap();
    }
    let (x, y, w, h) = (rect.x, rect.y, rect.width, rect.height);
    write!(defs,"</linearGradient><mask id='{id}' maskUnits='userSpaceOnUse' x='{x}' y='{y}' width='{w}' height='{h}'><rect x='{x}' y='{y}' width='{w}' height='{h}' fill='url(#{gradient})'/></mask>").unwrap();
    Some(defs)
}

pub(super) fn apply(
    markup: &mut String,
    tree: &DomTree,
    styles: &HashMap<NodeId, crate::LayoutStyle>,
    effects: Vec<Effect>,
    rem: f32,
    viewport: (f32, f32),
) {
    if effects.is_empty() {
        return;
    }
    let Ok(parsed) = usvg::Tree::from_data(markup.as_bytes(), &svg_metadata_options()) else {
        return;
    };
    let mut defs = String::new();
    let mut result = String::with_capacity(markup.len());
    let mut prev = 0;
    for effect in effects {
        let Some(node) = parsed.node_by_id(&effect.id) else {
            continue;
        };
        let Some(style) = styles.get(&effect.node) else {
            continue;
        };
        let bounds = node.bounding_box();
        let rect = crate::Rect {
            x: bounds.x(),
            y: bounds.y(),
            width: bounds.width(),
            height: bounds.height(),
        };
        result.push_str(&markup[prev..effect.offset]);
        prev = effect.offset;
        if let Some(shape) = &style.clip_shape {
            if let Some((path, rule)) = super::shape::path(shape, style, &rect, rem, viewport) {
                let id = free_id(tree, effect.node, "clip");
                let rule = if rule == FillRule::EvenOdd {
                    "evenodd"
                } else {
                    "nonzero"
                };
                write!(
                    defs,
                    "<clipPath id='{id}'><path d='{}' clip-rule='{rule}'/></clipPath>",
                    path_text(&path)
                )
                .unwrap();
                write!(result, "clip-path:url(#{id})!important;").unwrap();
            }
        }
        if style.mask_images.is_some() {
            let id = free_id(tree, effect.node, "mask");
            if let Some(mask) = linear_mask(
                style,
                rect,
                &id,
                &free_id(tree, effect.node, "gradient"),
                rem,
                viewport,
            ) {
                defs.push_str(&mask);
                write!(result, "mask:url(#{id})!important;").unwrap();
            }
        }
    }
    if defs.is_empty() {
        return;
    }
    result.push_str(&markup[prev..]);
    if let Some(root) = result.find('>') {
        result.insert_str(root + 1, &format!("<defs>{defs}</defs>"))
    }
    *markup = result;
}
