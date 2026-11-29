use super::{rounded_rect_path_radii, FillRule, PathBuilder, Rect};
use crate::style::shape::{Outline, Shape};

#[derive(Clone, Copy)]
pub(super) struct Rounded {
    pub(super) rect: crate::Rect,
    pub(super) radii: crate::ResolvedBorderRadii,
}

impl Rounded {
    pub(super) fn circular_corners(&self) -> bool {
        let r = self.radii;
        [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
            .into_iter()
            .all(|(x, y)| x == y)
    }

    pub(super) fn outset(self, distance: f32) -> Self {
        let inset = crate::Sides::all(-distance);
        let radii = self.radii.outset(crate::Sides::all(distance));
        Self {
            rect: super::inset_rect(&self.rect, inset),
            radii,
        }
    }
}

pub(crate) fn path(
    shape: &Shape,
    style: &crate::LayoutStyle,
    rect: &crate::Rect,
    rem: f32,
    viewport: (f32, f32),
) -> Option<(tiny_skia::Path, FillRule)> {
    path_in_box(shape, style, style, rect, rem, viewport)
}

pub(crate) fn path_in_box(
    shape: &Shape,
    style: &crate::LayoutStyle,
    box_style: &crate::LayoutStyle,
    rect: &crate::Rect,
    rem: f32,
    viewport: (f32, f32),
) -> Option<(tiny_skia::Path, FillRule)> {
    let (path, rule, _) = geometry(shape, style, box_style, rect, rem, viewport)?;
    Some((path, rule))
}

pub(super) fn geometry(
    shape: &Shape,
    style: &crate::LayoutStyle,
    box_style: &crate::LayoutStyle,
    rect: &crate::Rect,
    rem: f32,
    viewport: (f32, f32),
) -> Option<(tiny_skia::Path, FillRule, Option<Rounded>)> {
    let mut rounded = None;
    let (b, p, m) = (box_style.border, box_style.padding, box_style.margin);
    let reference = match shape.reference.as_str() {
        "half-border-box" => super::inset_rect(rect, crate::Sides {
            top: b.top * 0.5, right: b.right * 0.5, bottom: b.bottom * 0.5, left: b.left * 0.5,
        }),
        "padding-box" => super::inset_rect(
            rect,
            crate::Sides {
                left: b.left,
                top: b.top,
                right: b.right,
                bottom: b.bottom,
            },
        ),
        "content-box" | "fill-box" => super::inset_rect(
            rect,
            crate::Sides {
                left: b.left + p.left,
                top: b.top + p.top,
                right: b.right + p.right,
                bottom: b.bottom + p.bottom,
            },
        ),
        "margin-box" => super::inset_rect(
            rect,
            crate::Sides {
                left: -m.left,
                top: -m.top,
                right: -m.right,
                bottom: -m.bottom,
            },
        ),
        _ => *rect,
    };
    let r = reference;
    let resolve = |s: &str, basis: f32| {
        crate::style::resolve_contextual_length(
            s,
            style.font_size.unwrap_or(16.0),
            rem,
            viewport.0 / 100.0,
            viewport.1 / 100.0,
            basis,
        )
    };
    let mut rule = FillRule::Winding;
    let path = match &shape.outline {
        Outline::Box => {
            let inset = crate::Sides {
                left: r.x - rect.x,
                top: r.y - rect.y,
                right: rect.x + rect.width - r.x - r.width,
                bottom: rect.y + rect.height - r.y - r.height,
            };
            if let Some(path) = super::border_shape::corner_path(box_style, rect, inset) {
                path
            } else {
                let outer = box_style.used_border_radii(rect.width, rect.height).resolve(rect.width, rect.height);
                let radii = if shape.reference == "margin-box" {
                    outer.outset(crate::Sides { left: m.left, right: m.right, top: m.top, bottom: m.bottom })
                } else {
                    outer.inset(inset)
                };
                rounded_rect_path_radii(r.x, r.y, r.width, r.height, radii)?
            }
        }
        Outline::Path { data, evenodd } => {
            if *evenodd { rule = FillRule::EvenOdd; }
            svg_path(data, r)?
        }
        Outline::Commands(commands) => {
            if commands.evenodd { rule = FillRule::EvenOdd; }
            svg_path(&commands.svg(r.width, r.height, resolve)?, r)?
        }
        Outline::Polygon {
            points, evenodd, ..
        } => {
            if *evenodd {
                rule = FillRule::EvenOdd
            }
            let mut builder = PathBuilder::new();
            for (i, (x, y)) in points.iter().enumerate() {
                let (x, y) = (r.x + resolve(x, r.width)?, r.y + resolve(y, r.height)?);
                if i == 0 {
                    builder.move_to(x, y)
                } else {
                    builder.line_to(x, y)
                }
            }
            builder.close();
            builder.finish()?
        }
        Outline::Ellipse {
            circle,
            center,
            radii,
        } => {
            let pos = crate::style::shape::center(center.strip_prefix("at ").unwrap_or(""), style, rem, viewport)?;
            let x = resolve(&pos.0, r.width)?;
            let y = resolve(&pos.1, r.height)?;
            let radius = |i: usize, basis: f32, one: f32, two: f32| match radii
                .get(i)
                .map(String::as_str)
                .unwrap_or("closest-side")
            {
                "closest-side" => Some(one.abs().min(two.abs())),
                "farthest-side" => Some(one.abs().max(two.abs())),
                value => resolve(value, basis),
            };
            let (rx, ry) = if *circle {
                let v = match radii.first().map(String::as_str).unwrap_or("closest-side") {
                    "closest-side" => x
                        .abs()
                        .min((r.width - x).abs())
                        .min(y.abs())
                        .min((r.height - y).abs()),
                    "farthest-side" => x
                        .abs()
                        .max((r.width - x).abs())
                        .max(y.abs())
                        .max((r.height - y).abs()),
                    s => resolve(s, r.width.hypot(r.height) / std::f32::consts::SQRT_2)?,
                };
                (v, v)
            } else {
                (
                    radius(0, r.width, x, r.width - x)?,
                    radius(1, r.height, y, r.height - y)?,
                )
            };
            let bounds = Rect::from_xywh(
                r.x + x - rx,
                r.y + y - ry,
                2.0 * rx,
                2.0 * ry,
            )?;
            let radius = (rx, ry);
            rounded = Some(Rounded {
                rect: crate::Rect {
                    x: bounds.left(), y: bounds.top(),
                    width: bounds.width(), height: bounds.height(),
                },
                radii: crate::ResolvedBorderRadii {
                    top_left: radius, top_right: radius, bottom_left: radius, bottom_right: radius,
                },
            });
            PathBuilder::from_oval(bounds)?
        }
        Outline::Inset { kind, edges, radii } => {
            let bounds = inset_bounds(kind, edges, r.width, r.height, &resolve)?;
            let (left, top, w, h) = (bounds.x, bounds.y, bounds.width, bounds.height);
            let corners = if let Some(horizontal) = radii.first() {
                let corners = |list: &[String], basis: f32| {
                    crate::border::expand_sides(
                        &list
                            .iter()
                            .map(|s| resolve(s, basis))
                            .collect::<Option<Vec<_>>>()?,
                    )
                };
                let x = corners(horizontal, w)?;
                let y = corners(radii.last()?, h)?;
                let mut result = crate::ResolvedBorderRadii {
                    top_left: (x.top, y.top),
                    top_right: (x.right, y.right),
                    bottom_right: (x.bottom, y.bottom),
                    bottom_left: (x.left, y.left),
                };
                let scale = 1_f32
                    .min(w / (x.top + x.right))
                    .min(w / (x.left + x.bottom))
                    .min(h / (y.top + y.left))
                    .min(h / (y.right + y.bottom));
                result = result.scaled(scale);
                result
            } else {
                Default::default()
            };
            let rect = crate::Rect { x: r.x + left, y: r.y + top, width: w, height: h };
            let box_shape = Rounded { rect, radii: corners };
            rounded = box_shape.circular_corners().then_some(box_shape);
            rounded_rect_path_radii(rect.x, rect.y, w, h, corners)?
        }
    };
    Some((path, rule, rounded))
}

pub(super) fn inset_bounds(kind: &str, edges: &[String], width: f32, height: f32,
    resolve: &impl Fn(&str, f32) -> Option<f32>) -> Option<crate::Rect> {
    let edges =
        crate::border::expand_sides(&edges.iter().map(String::as_str).collect::<Vec<_>>())?;
    let v = |s: &str, basis: f32, auto: f32| {
        if s == "auto" {
            Some(auto)
        } else {
            resolve(s, basis)
        }
    };
    let (left, top, right, bottom) = match kind {
        "xywh" => {
            let x = resolve(edges.top, width)?;
            let y = resolve(edges.right, height)?;
            (
                x,
                y,
                x + resolve(edges.bottom, width)?,
                y + resolve(edges.left, height)?,
            )
        }
        "rect" => (
            v(edges.left, width, 0.0)?,
            v(edges.top, height, 0.0)?,
            v(edges.right, width, width)?,
            v(edges.bottom, height, height)?,
        ),
        _ => (
            resolve(edges.left, width)?,
            resolve(edges.top, height)?,
            width - resolve(edges.right, width)?,
            height - resolve(edges.bottom, height)?,
        ),
    };
    Some(crate::Rect { x: left, y: top, width: (right-left).max(0.0), height: (bottom-top).max(0.0) })
}

pub(super) fn load_reference(style: &mut crate::LayoutStyle, base: Option<&str>, cache: &mut super::RenderResourceCache) {
    let Some(reference) = &mut style.clip_reference else { return };
    let Some((source, _)) = reference.url.rsplit_once('#') else { return };
    if source.is_empty() { return; }
    let resolved = base.and_then(|base| url::Url::parse(base).ok()).and_then(|base| {
        let url = base.join(source).ok()?;
        (url.origin() == base.origin() || url.scheme() == "data" ||
            (url.scheme() == "file" && base.scheme() == "file")).then_some(url)
    });
    let document = resolved.and_then(|u| super::fetch_bytes(u.as_str(), base, cache));
    if reference.document.as_ref().zip(document.as_ref()).is_some_and(|(a,b)| std::sync::Arc::ptr_eq(a,b)) { return; }
    if document.is_some() || reference.document.is_some() {
        std::sync::Arc::make_mut(reference).document = document;
    }
}

pub(super) fn reference(
    tree: &super::DomTree,
    reference: &crate::style::shape::ClipReference,
    rect: &crate::Rect,
    width: u32,
    height: u32,
    scale: f32,
) -> Option<tiny_skia::Pixmap> {
    let (source, fragment) = reference.url.rsplit_once('#')?;
    let mut svg = format!("<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='{width}' height='{height}'><defs>");
    if source.is_empty() {
        let id = tree.get_element_by_id(fragment)?;
        if !tree.with_node(id, |n| n.as_element().is_some_and(|el| el.local.as_ref().eq_ignore_ascii_case("clipPath")))? {
            return None;
        }
        let mut pending = vec![id];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) { continue; }
            super::serialize_svg_node(tree, id, false, None, None, None, &mut svg);
            for child in std::iter::once(id).chain(tree.descendants(id)) {
                let Some(node) = tree.get_node(child) else { continue };
                for key in ["clip-path", "href", "xlink:href"] {
                    if let Some(value) = node.get_attribute(key) {
                        let reference = if key == "clip-path" {
                            crate::style::image_values::clip_reference(value).map(|r| r.url)
                        } else { Some(value.to_string()) };
                        if let Some(next) = reference.as_deref().and_then(|s| s.strip_prefix('#')).and_then(|s| tree.get_element_by_id(s)) {
                            if !seen.contains(&next) { pending.push(next); }
                        }
                    }
                }
            }
        }
    } else {
        let text = std::str::from_utf8(reference.document.as_deref()?).ok()?;
        let doc = usvg::roxmltree::Document::parse(text).ok()?;
        if !doc.descendants().any(|n| n.has_tag_name(("http://www.w3.org/2000/svg", "clipPath")) && n.attribute("id") == Some(fragment)) {
            return None;
        }
        svg.push_str(&text[doc.root_element().range()]);
    }
    let id = super::svg_escape_attr_str(fragment);
    svg.push_str(&format!("</defs><g transform='scale({scale}) translate({} {})'><rect width='{}' height='{}' clip-path=\"url(#{id})\"/></g></svg>",rect.x,rect.y,rect.width,rect.height));
    super::render_svg(svg.as_bytes(), width, height)
}

fn svg_path(data: &str, r: crate::Rect) -> Option<tiny_skia::Path> {
    use svgtypes::SimplePathSegment::*;
    let mut builder = PathBuilder::new();
    for piece in svgtypes::SimplifyingPathParser::from(data) {
        match piece.ok()? {
            MoveTo { x, y } => builder.move_to(r.x + x as f32, r.y + y as f32),
            LineTo { x, y } => builder.line_to(r.x + x as f32, r.y + y as f32),
            CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => builder.cubic_to(
                r.x + x1 as f32,
                r.y + y1 as f32,
                r.x + x2 as f32,
                r.y + y2 as f32,
                r.x + x as f32,
                r.y + y as f32,
            ),
            Quadratic { x1, y1, x, y } => builder.quad_to(
                r.x + x1 as f32,
                r.y + y1 as f32,
                r.x + x as f32,
                r.y + y as f32,
            ),
            ClosePath => builder.close(),
        }
    }
    builder.finish()
}
