use super::{parse_css_angle, split_top_level, split_ws_paren};
use crate::color::{self, ColorSpace, CssColor, HueDirection, InterpolationSpace};

#[derive(Clone, Copy)]
struct Method<'a> {
    name: &'a str,
    space: InterpolationSpace,
    hue: HueDirection,
}

impl<'a> Method<'a> {
    fn parse(words: &mut Vec<&'a str>) -> Option<Option<Self>> {
        let Some(i) = words.iter().position(|w| *w == "in") else {
            return Some(None);
        };
        let name = *words.get(i + 1)?;
        let space = InterpolationSpace::parse(name)?;
        let mut end = i + 2;
        let mut hue = HueDirection::Shorter;
        if words.get(end + 1) == Some(&"hue") {
            if !matches!(name, "hsl" | "hwb" | "oklch" | "lch") {
                return None;
            }
            hue = match words[end] {
                "shorter" => HueDirection::Shorter,
                "longer" => HueDirection::Longer,
                "increasing" => HueDirection::Increasing,
                "decreasing" => HueDirection::Decreasing,
                _ => return None,
            };
            end += 2;
        }
        if i != 0 && end != words.len() {
            return None;
        }
        words.drain(i..end);
        Some(Some(Self {
            name: if name == "xyz" { "xyz-d65" } else { name },
            space,
            hue,
        }))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Context<'a> {
    pub dark: bool,
    pub base: Option<&'a str>,
    pub root: f32,
    pub viewport: (f32, f32),
    pub font: f32,
    pub zero_advance: Option<&'a dyn Fn() -> f32>,
    pub line: &'a dyn Fn() -> f32,
    pub current: CssColor,
}

pub(super) fn length(value: &str, context: Option<Context>) -> Option<String> {
    super::math::length_percentage_css(value, context)
}

pub(super) fn nonnegative_length_percentage(value: &str, context: Option<Context>) -> Option<String> {
    if value.starts_with('-') && length(value, None)?.starts_with('-') {
        return None;
    }
    let css = length(value, context)?;
    if context.is_some() && css.starts_with('-') {
        let mut input = cssparser::ParserInput::new(&css);
        let mut parser = cssparser::Parser::new(&mut input);
        return match parser.next().ok()? {
            cssparser::Token::Dimension { unit, .. } => Some(format!("0{unit}")),
            cssparser::Token::Percentage { .. } => Some("0%".into()),
            _ => None,
        };
    }
    Some(css)
}

pub(super) fn nonnegative_length(value: &str, context: Option<Context>) -> Option<String> {
    if value.contains('%') {
        let (font, root, viewport) = context.map_or((16., 16., (0., 0.)), |c| (c.font, c.root, c.viewport));
        let unit = super::math::query_numeric(value, font, root, viewport, (font, root))?.0;
        if super::math::absolute_length_px(1., &unit).is_none() && !super::math::relative_length_unit(&unit) {
            return None;
        }
    }
    nonnegative_length_percentage(value, context)
}

pub(super) fn position(words: &[&str], context: Option<Context>) -> Option<String> {
    if words.len() == 3 {
        return None;
    }
    background_position(words, context)
}

pub(super) fn background_position(words: &[&str], context: Option<Context>) -> Option<String> {
    position_axes(words, context, context.is_some())
}

pub(crate) fn animation_position(value: &str) -> Option<String> {
    let position = position_axes(&split_ws_paren(value), None, true)?;
    Some(position.strip_prefix("at ").unwrap_or("50% 50%").to_owned())
}

fn position_axes(words: &[&str], context: Option<Context>, computed_keywords: bool) -> Option<String> {
    let (x, y) = position_components(words, context, computed_keywords)?;
    if matches!(x.as_str(), "center" | "50%") && matches!(y.as_str(), "center" | "50%") {
        Some(String::new())
    } else {
        Some(format!("at {x} {y}"))
    }
}

pub(super) fn position_components(words: &[&str], context: Option<Context>, computed_keywords: bool) -> Option<(String, String)> {
    let horizontal = |w: &str| matches!(w, "left" | "right");
    let vertical = |w: &str| matches!(w, "top" | "bottom");
    let axis = |w: &str, horizontal_axis: bool| -> Option<String> {
        if w == "center" || (horizontal_axis && horizontal(w)) || (!horizontal_axis && vertical(w))
        {
            return Some(
                if computed_keywords {
                    match w {
                        "left" | "top" => "0%",
                        "right" | "bottom" => "100%",
                        _ => "50%",
                    }
                } else {
                    w
                }
                .into(),
            );
        }
        length(w, context)
    };
    let edge = |side: &str, offset: &str| -> Option<String> {
        let n = length(offset, context)?;
        if !computed_keywords {
            return Some(format!("{side} {n}"));
        }
        if matches!(side, "left" | "top") {
            return Some(n);
        }
        if let Some(v) = n.strip_suffix('%') {
            return Some(format!("{}%", 100.0 - v.parse::<f32>().ok()?));
        }
        Some(if let Some(abs) = n.strip_prefix('-') {
            format!("calc(100% + {abs})")
        } else {
            format!("calc(100% - {n})")
        })
    };
    let (x, y) = match words {
        [a, b, c] if horizontal(a) && (vertical(c) || *c == "center") => {
            (edge(a, b)?, axis(c, false)?)
        }
        [a, b, c] if vertical(a) && (horizontal(c) || *c == "center") => {
            (axis(c, true)?, edge(a, b)?)
        }
        [a, b, c] if (horizontal(a) || *a == "center") && vertical(b) => {
            (axis(a, true)?, edge(b, c)?)
        }
        [a, b, c] if (vertical(a) || *a == "center") && horizontal(b) => {
            (edge(b, c)?, axis(a, false)?)
        }
        [a, b, c, d] if horizontal(a) && vertical(c) => (edge(a, b)?, edge(c, d)?),
        [a, b, c, d] if vertical(a) && horizontal(c) => (edge(c, d)?, edge(a, b)?),
        [a, b]
            if (vertical(a) && (horizontal(b) || *b == "center"))
                || (*a == "center" && horizontal(b)) =>
        {
            (axis(b, true)?, axis(a, false)?)
        }
        [a, b] => (axis(a, true)?, axis(b, false)?),
        [a] if vertical(a) => (axis("center", true)?, axis(a, false)?),
        [a] => (axis(a, true)?, axis("center", false)?),
        _ => return None,
    };
    Some((x, y))
}

pub(super) fn angle(value: &str, computed: bool) -> Option<String> {
    super::math::angle_css(value, false, computed)
}

fn radial_size(words: &[&str], context: Option<Context>) -> Option<(crate::RadialGradientGeometry, String)> {
    use crate::{RadialGradientGeometry as Geometry, RadialGradientShape as Shape, RadialGradientSize as Size};
    let shape = |word: &str| match word { "circle" => Some(Shape::Circle), "ellipse" => Some(Shape::Ellipse), _ => None };
    let (explicit_shape, words) = match words {
        [first, rest @ ..] if shape(first).is_some() => (shape(first), rest),
        [rest @ .., last] if shape(last).is_some() => (shape(last), rest),
        _ => (None, words),
    };
    let extent = match words {
        [] | ["farthest-corner"] => Some(Size::FarthestCorner),
        ["closest-side"] => Some(Size::ClosestSide),
        ["closest-corner"] => Some(Size::ClosestCorner),
        ["farthest-side"] => Some(Size::FarthestSide),
        _ => None,
    };
    if let Some(size) = extent {
        let shape = explicit_shape.unwrap_or(Shape::Ellipse);
        let mut names = Vec::new();
        if shape == Shape::Circle { names.push("circle"); }
        if size != Size::FarthestCorner { names.push(words[0]); }
        return Some((Geometry { shape, size }, names.join(" ")));
    }
    let (shape, x, y) = match words {
        [x] if explicit_shape != Some(Shape::Ellipse) => (Shape::Circle, *x, *x),
        [x, y] if explicit_shape != Some(Shape::Circle) => (Shape::Ellipse, *x, *y),
        _ => return None,
    };
    let x = if shape == Shape::Circle { nonnegative_length(x, context)? } else { nonnegative_length_percentage(x, context)? };
    let y = if shape == Shape::Circle { x.clone() } else { nonnegative_length_percentage(y, context)? };
    let css = if shape == Shape::Circle { x.clone() } else { format!("{x} {y}") };
    let dimension = |css: &str| if css.contains('(') { crate::Dimension::Auto } else { super::dimension_value(css) };
    let (width, height) = (dimension(&x), dimension(&y));
    let size = if width == crate::Dimension::Auto || height == crate::Dimension::Auto {
        Size::Calculated(std::sync::Arc::new([x, y]))
    } else {
        Size::Explicit(width, height)
    };
    Some((Geometry { shape, size }, css))
}

fn prelude(kind: &str, words: &[&str], context: Option<Context>) -> Option<(String, Option<crate::RadialGradientGeometry>)> {
    if words.is_empty() {
        return Some((String::new(), (kind == "radial").then(Default::default)));
    }
    if kind == "linear" {
        let result = match words {
            ["to", h @ ("left" | "right"), v @ ("top" | "bottom")]
            | ["to", v @ ("top" | "bottom"), h @ ("left" | "right")] => format!("to {h} {v}"),
            ["to", dir @ ("left" | "right" | "top")] => format!("to {dir}"),
            ["to", "bottom"] => String::new(),
            [a] => {
                let a = angle(a, context.is_some())?;
                if a == "180deg" {
                    String::new()
                } else {
                    a
                }
            }
            _ => return None,
        };
        return Some((result, None));
    }
    let at = words.iter().position(|w| *w == "at").unwrap_or(words.len());
    let geometry = &words[..at];
    let pos = if at < words.len() {
        position(&words[at + 1..], context)?
    } else {
        String::new()
    };
    let (shape, radial) = if kind == "conic" {
        (match geometry {
            [] => String::new(),
            ["from", a] => {
                let a = angle(a, context.is_some())?;
                if a == "0deg" {
                    String::new()
                } else {
                    format!("from {a}")
                }
            }
            _ => return None,
        }, None)
    } else {
        let (radial, css) = radial_size(geometry, context)?;
        (css, Some(radial))
    };
    Some(([shape, pos].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "), radial))
}

struct Stop<'a> {
    color: Option<(CssColor, bool)>,
    name: Option<&'a str>,
    positions: Vec<String>,
}

impl Stop<'_> {
    fn legacy(&self) -> bool {
        self.color.is_none_or(|(color, _)| match color {
            CssColor::Legacy(c) => c.flags.missing().is_empty(),
            _ => color.is_legacy(),
        })
    }

    fn resolved(&self, current: CssColor, dark: bool) -> Option<CssColor> {
        let (color, dependent) = self.color?;
        if dependent || dark { CssColor::parse(self.name?, dark, current) } else { Some(color) }
    }

    fn color_css(&self, context: Option<Context>) -> Option<String> {
        let name = self.name?;
        let value = if let Some(c) = context {
            self.resolved(c.current, c.dark).map(CssColor::to_css)
        } else { color::specified(name) };
        Some(value.unwrap_or_else(|| name.into()))
    }

    fn css(&self, context: Option<Context>) -> String {
        let mut values: Vec<_> = self.color_css(context).into_iter().collect();
        values.extend(self.positions.iter().cloned());
        values.join(" ")
    }
}

pub(super) fn color_text(name: &str, context: Option<Context>) -> Option<String> {
    if let Some(c) = context {
        CssColor::parse(name, c.dark, c.current).map(CssColor::to_css)
    } else { color::specified(name) }
}

pub(super) struct Gradient<'a> {
    name: &'a str,
    geometry: String,
    radial: Option<crate::RadialGradientGeometry>,
    stops: Vec<Stop<'a>>,
    method: Option<Method<'a>>,
}

impl<'a> Gradient<'a> {
    pub fn parse(value: &'a str, context: Option<Context>) -> Option<Self> {
        let (name, rest) = value.trim().split_once('(')?;
        let unprefixed = name.strip_prefix("-webkit-").or_else(|| name.strip_prefix("-moz-")).unwrap_or(name);
        let kind = unprefixed
            .strip_prefix("repeating-")
            .unwrap_or(unprefixed)
            .strip_suffix("-gradient")?;
        if !matches!(kind, "linear" | "radial" | "conic") {
            return None;
        }
        let args = split_top_level(rest.strip_suffix(')')?, ',');
        let mut stops = Vec::new();
        let mut geometry = String::new();
        let mut radial = (kind == "radial").then(Default::default);
        let mut method = None;
        for (index, arg) in args.iter().enumerate() {
            let mut words = split_ws_paren(arg.trim());
            let &first = words.first()?;
            let color = CssColor::parse_declaration(first, false, color::BLACK);
            let is_color = color.is_some();
            if index == 0 && !is_color {
                method = Method::parse(&mut words)?;
                let legacy_angle = match words.as_slice() {
                    [angle] if kind == "linear" && name.starts_with("-webkit-") => parse_css_angle(angle),
                    _ => None,
                };
                (geometry, radial) = if let Some(degrees) = legacy_angle {
                    (format!("{}deg", (90.0 - degrees).rem_euclid(360.0)), None)
                } else {
                    prelude(kind, &words, context)?
                };
                continue;
            }
            let positions = &words[usize::from(is_color)..];
            if positions.len() > 2
                || (!is_color
                    && (positions.len() != 1
                        || stops.is_empty()
                        || stops.last().is_some_and(|s: &Stop| s.name.is_none())))
            {
                return None;
            }
            let positions = positions
                .iter()
                .map(|p| {
                    if kind == "conic" {
                        super::math::angle_css(p, true, context.is_some())
                    } else {
                        length(p, context)
                    }
                })
                .collect::<Option<Vec<_>>>()?;
            stops.push(Stop {
                color,
                name: is_color.then_some(first),
                positions,
            });
        }
        if stops.last()?.name.is_none() {
            return None;
        }
        Some(Self {
            name,
            geometry,
            radial,
            stops,
            method,
        })
    }

    pub(super) fn needs_color_ramp(&self) -> bool {
        self.method.map_or_else(|| self.default_space(), |m| m.space) != ColorSpace::Srgb.into()
            || self.stops.iter().any(|s| s.color.is_none() || matches!(s.color, Some((CssColor::Legacy(c), _)) if !c.flags.missing().is_empty()))
    }

    fn default_space(&self) -> InterpolationSpace {
        if self.stops.iter().all(Stop::legacy) {
            ColorSpace::Srgb.into()
        } else {
            ColorSpace::Oklab.into()
        }
    }

    pub fn css(&self, context: Option<Context>) -> String {
        let mut parts = Vec::new();
        let mut first = self.geometry.clone();
        if let Some(m) = self.method {
            if m.space != self.default_space() || m.hue != HueDirection::Shorter {
                if !first.is_empty() {
                    first.push(' ')
                }
                first.push_str("in ");
                first.push_str(m.name);
                first.push_str(match m.hue {
                    HueDirection::Increasing => " increasing hue",
                    HueDirection::Decreasing => " decreasing hue",
                    HueDirection::Longer => " longer hue",
                    _ => "",
                });
            }
        }
        if !first.is_empty() {
            parts.push(first)
        }
        for stop in &self.stops {
            if self.stops.len() == 1 && stop.positions.len() == 2 {
                if let Some(color) = stop.color_css(context) {
                    parts.extend(stop.positions.iter().map(|position| format!("{color} {position}")));
                    continue;
                }
            }
            parts.push(stop.css(context));
        }
        format!("{}({})", self.name, parts.join(", "))
    }
}

pub(crate) fn fraction(position: &str) -> Option<f32> {
    super::math::angle_percentage(position)?.fraction()
}

impl Gradient<'_> {
    pub(super) fn paint_data(
        &self,
        current: CssColor,
        dark: bool,
    ) -> Option<super::image_values::GradientImage> {
        let mut colors = Vec::new();
        let mut positions = Vec::new();
        let mut hints = Vec::new();
        for stop in &self.stops {
            if stop.name.is_none() {
                hints.push((colors.len(), &stop.positions[0]));
                continue;
            }
            let color = stop.resolved(current, dark)?;
            if stop.positions.is_empty() {
                colors.push(color);
                positions.push(None);
            } else {
                for value in &stop.positions {
                    colors.push(color);
                    positions.push(Some(value.clone()));
                }
            }
        }
        if colors.len() == 1 {
            colors.push(colors[0]);
            positions.push(None);
        }
        let space = self
            .method
            .map(|m| m.space)
            .unwrap_or_else(|| self.default_space());
        let hue = self.method.map(|m| m.hue).unwrap_or_default();
        let stops = colors.iter().zip(&positions)
            .map(|(color, pos)| (color.to_rgba8(), pos.as_deref().and_then(fraction))).collect();
        let mut lengths = positions;
        let ramp = self.needs_color_ramp().then(|| super::image_values::ColorRamp {
            colors, hints: hints.into_iter().map(|(index, pos)| (index, pos.clone())).collect(), space, hue,
        });
        let (shape, at) = self
            .geometry
            .split_once("at ")
            .unwrap_or((&self.geometry, ""));
        let center = super::parse_gradient_center(at);
        let repeating = self.name.contains("repeating-");
        let result = if self.name.ends_with("linear-gradient") {
            let angle = match shape.trim() {
                "" | "to bottom" => 180.0,
                "to left" => 270.0,
                "to top" => 0.0,
                "to right" => 90.0,
                "to left top" => 315.0,
                "to left bottom" => 225.0,
                "to right top" => 45.0,
                "to right bottom" => 135.0,
                value => parse_css_angle(value)?,
            };
            (
                crate::BackgroundGradientLayer::Linear {
                    angle,
                    stops,
                    stop_positions: std::mem::take(&mut lengths),
                    repeating,
                },
                None,
            )
        } else if self.name.ends_with("radial-gradient") {
            (
                crate::BackgroundGradientLayer::Radial { center, stops },
                self.radial.clone(),
            )
        } else {
            let angle = shape
                .trim()
                .strip_prefix("from ")
                .and_then(parse_css_angle)
                .unwrap_or(0.0);
            (
                crate::BackgroundGradientLayer::Conic {
                    angle,
                    center,
                    stops,
                },
                None,
            )
        };
        Some(super::image_values::GradientImage {
            layer: result.0,
            ramp,
            radial: result.1,
            repeating,
            positions: lengths,
            center: at.to_string(),
            corner: shape
                .trim()
                .strip_prefix("to ")
                .filter(|v| v.contains(' '))
                .map(str::to_owned),
        })
    }
}
