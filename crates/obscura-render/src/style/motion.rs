use super::{
    angle_degrees, animation_position, computed_animation_length, gradient, image_values,
    shape::{Outline, Shape},
    split_ws_paren,
};
use crate::{Affine2, LayoutStyle, Matrix4, Rect};
use kurbo::{BezPath, ParamCurve, ParamCurveArclen};
use obscura_dom::tree::{DomTree, NodeId};
use std::collections::HashMap;
use std::sync::Arc;

pub(crate) const PROPERTIES: [(&str, &str); 5] = [
    ("offset-path", "none"),
    ("offset-distance", "0px"),
    ("offset-rotate", "auto"),
    ("offset-anchor", "auto"),
    ("offset-position", "normal"),
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Path {
    Shape(Arc<Shape>, Option<Arc<MeasuredPath>>),
    Reference(String),
    Ray(Ray),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ray {
    angle: f32,
    size: String,
    contain: bool,
    position: Option<String>,
}

impl Ray {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let words = split_ws_paren(raw.strip_prefix("ray(")?.strip_suffix(')')?);
        let at = words.iter().position(|&s| s == "at").unwrap_or(words.len());
        let position = if at < words.len() {
            Some(animation_position(&words[at + 1..].join(" "))?)
        } else {
            None
        };
        let (mut angle, mut size, mut contain) = (None, None, false);
        for &word in &words[..at] {
            match word {
                "closest-side" | "farthest-side" | "closest-corner" | "farthest-corner"
                | "sides"
                    if size.is_none() =>
                {
                    size = Some(word)
                }
                "contain" if !contain => contain = true,
                _ if angle.is_none() => angle = Some(angle_degrees(word)?),
                _ => return None,
            }
        }
        Some(Self {
            angle: angle?,
            size: size.unwrap_or("closest-side").to_owned(),
            contain,
            position,
        })
    }

    pub(crate) fn combine(
        self,
        other: Self,
        x: f32,
        y: f32,
        position: impl Fn(&str, &str) -> Option<String>,
    ) -> Option<String> {
        if self.size != other.size || self.contain != other.contain {
            return None;
        }
        let origin = match (self.position.as_deref(), other.position.as_deref()) {
            (Some(a), Some(b)) => Some(position(a, b)?),
            (None, None) => None,
            _ => return None,
        };
        Some(
            Self {
                angle: self.angle * x + other.angle * y,
                position: origin,
                ..self
            }
            .css(),
        )
    }

    fn css(&self) -> String {
        let mut css = format!("ray({}deg", self.angle);
        if self.size != "closest-side" {
            css.push(' ');
            css.push_str(&self.size);
        }
        if self.contain {
            css.push_str(" contain");
        }
        if let Some(p) = &self.position {
            css.push_str(" at ");
            css.push_str(p);
        }
        css.push(')');
        css
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Motion {
    pub path: Option<Path>,
    distance: Option<String>,
    rotate: Rotation,
    anchor: Option<String>,
    position: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rotation {
    auto: bool,
    angle: f32,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            auto: true,
            angle: 0.0,
        }
    }
}

impl Rotation {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let mut keyword = None;
        let mut angle = None;
        for word in split_ws_paren(raw) {
            if matches!(word, "auto" | "reverse") && keyword.is_none() {
                keyword = Some(word);
            } else if angle.is_none() {
                angle = Some(angle_degrees(word)?);
            } else {
                return None;
            }
        }
        if keyword.is_none() && angle.is_none() {
            return None;
        }
        Some(Self {
            auto: keyword.is_some(),
            angle: angle.unwrap_or(0.0)
                + if keyword == Some("reverse") {
                    180.0
                } else {
                    0.0
                },
        })
    }

    pub(crate) fn combine(self, other: Self, x: f32, y: f32) -> Option<String> {
        (self.auto == other.auto).then(|| {
            Self {
                auto: self.auto,
                angle: self.angle * x + other.angle * y,
            }
            .css()
        })
    }

    fn css(self) -> String {
        if self.auto && self.angle == 0.0 {
            "auto".into()
        } else {
            format!("{}{}deg", if self.auto { "auto " } else { "" }, self.angle)
        }
    }
}

impl Motion {
    pub(crate) fn shape(&self) -> Option<Arc<Shape>> {
        if let Some(Path::Shape(s, _)) = &self.path {
            Some(s.clone())
        } else {
            None
        }
    }

    pub(crate) fn value(&self, name: &str) -> String {
        match name {
            "offset-path" => match &self.path {
                Some(Path::Shape(shape, _)) => shape.css(),
                Some(Path::Reference(id)) => format!("url(\"#{id}\")"),
                Some(Path::Ray(ray)) => ray.css(),
                None => "none".into(),
            },
            "offset-rotate" => self.rotate.css(),
            "offset-distance" => self.distance.as_deref().unwrap_or("0px").into(),
            "offset-position" => self.position.as_deref().unwrap_or("normal").into(),
            _ => self.anchor.as_deref().unwrap_or("auto").into(),
        }
    }

    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        match name {
            "offset-distance" => self.distance = Some(gradient::length(value, None)?),
            "offset-anchor" => {
                self.anchor = if value == "auto" {
                    None
                } else {
                    Some(animation_position(value)?)
                }
            }
            "offset-position" => {
                self.position = match value {
                    "normal" => None,
                    "auto" => Some(value.into()),
                    _ => Some(animation_position(value)?),
                }
            }
            "offset-rotate" => self.rotate = Rotation::parse(value)?,
            "offset-path" => {
                self.path = if value == "none" {
                    None
                } else if let Some(id) = image_values::clip_reference(value).and_then(|r| r.url.strip_prefix('#').map(str::to_owned)) {
                    Some(Path::Reference(id))
                } else if let Some(ray) = Ray::parse(value) {
                    Some(Path::Ray(ray))
                } else {
                    let shape = Shape::parse(value, None)?;
                    let measured = match &shape.outline {
                        Outline::Path { data, .. } => {
                            Some(Arc::new(MeasuredPath::new(&BezPath::from_svg(data).ok()?)))
                        }
                        _ => None,
                    };
                    Some(Path::Shape(Arc::new(shape), measured))
                }
            }
            _ => return None,
        }
        Some(())
    }
}

pub(crate) fn supports(name: &str, value: &str) -> bool {
    Motion::default().set(name, value).is_some()
}

pub(crate) fn apply(style: &mut LayoutStyle, name: &str, value: &str) {
    let Some((_, initial)) = PROPERTIES.iter().find(|p| p.0 == name) else {
        return;
    };
    let value = if matches!(value, "unset" | "initial" | "revert" | "revert-layer") {
        initial
    } else {
        value
    };
    let motion = style.motion.get_or_insert_with(Default::default);
    if Arc::make_mut(motion).set(name, value).is_some() && name == "offset-path" {
        let active = motion.path.is_some();
        super::set_containing_block_trigger(style, crate::CB_TRIGGER_MOTION, active);
    }
}

pub(crate) fn computed(
    style: &LayoutStyle,
    root: f32,
    viewport: (f32, f32),
    out: &mut HashMap<&'static str, String>,
) {
    for (name, initial) in PROPERTIES {
        let mut value = style
            .motion
            .as_ref()
            .map_or_else(|| initial.into(), |m| m.value(name));
        match name {
            "offset-distance" => {
                value = computed_animation_length(&value, style, root, viewport).unwrap_or(value)
            }
            "offset-position" | "offset-anchor" => {
                value = split_ws_paren(&value)
                    .into_iter()
                    .map(|s| {
                        computed_animation_length(s, style, root, viewport)
                            .unwrap_or_else(|| s.into())
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            _ => {}
        }
        out.insert(name, value);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MeasuredPath {
    segments: Vec<(kurbo::PathSeg, f64)>,
    length: f64,
    closed: bool,
}

impl MeasuredPath {
    fn new(path: &BezPath) -> Self {
        let mut length = 0.0;
        let segments = path
            .segments()
            .map(|segment| {
                length += segment.arclen(0.01);
                (segment, length)
            })
            .collect();
        Self {
            segments,
            length,
            closed: matches!(path.elements().last(), Some(kurbo::PathEl::ClosePath)),
        }
    }

    fn sample(&self, distance: impl Fn(f32) -> f32) -> Option<(kurbo::Point, f32)> {
        if self.length == 0.0 {
            return Some((self.segments.first()?.0.start(), 0.0));
        }
        let mut d = f64::from(distance(self.length as f32));
        if self.closed {
            d = d.rem_euclid(self.length);
        }
        d = d.clamp(0.0, self.length);
        let i = self
            .segments
            .partition_point(|&(_, end)| end < d || end == 0.0);
        let (segment, _) = self.segments.get(i)?;
        let start = i.checked_sub(1).map_or(0.0, |j| self.segments[j].1);
        let t = segment.inv_arclen(d - start, 0.001);
        let tangent = segment.eval((t + 0.00001).min(1.0)) - segment.eval((t - 0.00001).max(0.0));
        Some((segment.eval(t), tangent.atan2().to_degrees() as f32))
    }
}

pub(crate) fn matrix(
    tree: &DomTree,
    id: NodeId,
    style: &LayoutStyle,
    rect: &Rect,
    rects: &HashMap<NodeId, Rect>,
    styles: &HashMap<NodeId, LayoutStyle>,
    root: f32,
    viewport: (f32, f32),
) -> Option<Matrix4> {
    let motion = style.motion.as_deref()?;
    let path = motion.path.as_ref()?;
    let mut parent = crate::dom::rendered_parent(tree, id);
    let mut reference = Rect {
        x: 0.0,
        y: 0.0,
        width: viewport.0,
        height: viewport.1,
    };
    let mut reference_style = None;
    while let Some(node) = parent {
        if let (Some(s), Some(r)) = (styles.get(&node), rects.get(&node)) {
            let positioned = s.position.is_some() || s.position_sticky || s.position_fixed;
            if s.establishes_positioning_containing_block()
                || (!style.position_fixed
                    && (if style.position == Some(taffy::Position::Absolute) {
                        positioned
                    } else {
                        !s.ignores_used_box_sizes()
                    }))
            {
                reference = *r;
                reference_style = Some(s);
                break;
            }
        }
        parent = crate::dom::rendered_parent(tree, node);
    }
    let resolve = |v: &str, basis| {
        super::resolve_contextual_length(
            v,
            style.font_size.unwrap_or(16.0),
            root,
            viewport.0 / 100.0,
            viewport.1 / 100.0,
            basis,
        )
    };
    let coords = |v: &str, r: &Rect| {
        let words = split_ws_paren(v);
        Some([
            resolve(words.first()?, r.width)?,
            resolve(words.get(1)?, r.height)?,
        ])
    };
    let distance =
        |length| resolve(motion.distance.as_deref().unwrap_or("0px"), length).unwrap_or(0.0);
    let start = match motion.position.as_deref() {
        Some("auto") => [rect.x - reference.x, rect.y - reference.y],
        Some(v) => coords(v, &reference)?,
        None => [0.0; 2],
    };
    let (point, tangent) = match path {
        Path::Ray(ray) => {
            let [x, y] = match &ray.position {
                Some(v) => coords(v, &reference)?,
                None if motion.position.is_none() => {
                    [reference.width / 2.0, reference.height / 2.0]
                }
                None => start,
            };
            let (dx, dy) = ray.angle.to_radians().sin_cos();
            let dy = -dy;
            let horizontal = [x.abs(), (reference.width - x).abs()];
            let vertical = [y.abs(), (reference.height - y).abs()];
            let mut length = match ray.size.as_str() {
                "sides" => {
                    let side = |v: f32, extent: f32, dir: f32| {
                        if dir > 0.0 {
                            (extent - v) / dir
                        } else if dir < 0.0 {
                            -v / dir
                        } else {
                            f32::INFINITY
                        }
                    };
                    side(x, reference.width, dx)
                        .min(side(y, reference.height, dy))
                        .max(0.0)
                }
                "closest-corner" => horizontal[0]
                    .min(horizontal[1])
                    .hypot(vertical[0].min(vertical[1])),
                "farthest-corner" => horizontal[0]
                    .max(horizontal[1])
                    .hypot(vertical[0].max(vertical[1])),
                "farthest-side" => horizontal.into_iter().chain(vertical).fold(0.0, f32::max),
                _ => horizontal
                    .into_iter()
                    .chain(vertical)
                    .fold(f32::INFINITY, f32::min),
            };
            if ray.contain {
                length = (length - rect.width.max(rect.height) / 2.0).max(0.0);
            }
            let d = distance(length);
            ([x + dx * d, y + dy * d], ray.angle - 90.0)
        }
        Path::Shape(_, Some(curve)) => {
            let (p, angle) = curve.sample(distance)?;
            ([p.x as f32 + start[0], p.y as f32 + start[1]], angle)
        }
        _ => {
            let (curve, origin) = match path {
                Path::Reference(id) => {
                    let node = tree.borrow_node(tree.get_element_by_id(id)?)?;
                    (BezPath::from_svg(node.get_attribute("d")?).ok()?, start)
                }
                Path::Shape(shape, _) => {
                    #[cfg(feature = "paint")]
                    {
                        let r = Rect {
                            x: 0.0,
                            y: 0.0,
                            ..reference
                        };
                        let p = crate::paint::shape::path_in_box(
                            shape,
                            style,
                            reference_style.unwrap_or(style),
                            &r,
                            root,
                            viewport,
                        )?
                        .0;
                        let mut curve = BezPath::new();
                        let point = |p: tiny_skia::Point| (f64::from(p.x), f64::from(p.y));
                        for seg in p.segments() {
                            use tiny_skia::PathSegment::*;
                            match seg {
                                MoveTo(p) => curve.move_to(point(p)),
                                LineTo(p) => curve.line_to(point(p)),
                                QuadTo(a, b) => curve.quad_to(point(a), point(b)),
                                CubicTo(a, b, c) => curve.curve_to(point(a), point(b), point(c)),
                                Close => curve.close_path(),
                            }
                        }
                        (curve, [0.0; 2])
                    }
                    #[cfg(not(feature = "paint"))]
                    {
                        let _ = reference_style;
                        return None;
                    }
                }
                Path::Ray(_) => return None,
            };
            let (p, angle) = MeasuredPath::new(&curve).sample(distance)?;
            ([p.x as f32 + origin[0], p.y as f32 + origin[1]], angle)
        }
    };
    let origin = crate::dom::resolved_origin(style, rect, root, viewport, false);
    let anchor = motion
        .anchor
        .as_deref()
        .and_then(|v| coords(v, rect))
        .unwrap_or(origin);
    let angle = motion.rotate.angle + if motion.rotate.auto { tangent } else { 0.0 };
    Some(
        Matrix4::translate(
            reference.x + point[0] - rect.x - origin[0],
            reference.y + point[1] - rect.y - origin[1],
            0.0,
        )
        .then(Affine2::rotate(angle).into())
        .then(Matrix4::translate(
            origin[0] - anchor[0],
            origin[1] - anchor[1],
            0.0,
        )),
    )
}
