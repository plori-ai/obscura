use std::collections::BTreeMap;

pub(crate) type Declarations = BTreeMap<&'static str, String>;

pub(crate) struct Property {
    pub name: &'static str,
    pub initial: &'static str,
    pub inherited: bool,
    syntax: Syntax,
}

enum Syntax {
    Keywords(&'static [&'static str]),
    Opacity,
    Color,
    Reference,
    Miter,
    Length,
    Shift,
    Path,
    DashList,
    PaintOrder,
}

use Syntax::*;
const RULE: Syntax = Keywords(&["nonzero", "evenodd"]);
const SPACE: Syntax = Keywords(&["auto", "sRGB", "linearRGB"]);

macro_rules! properties {
    ($(($name:literal, $default:literal, $inherits:literal, $syntax:expr)),+ $(,)?) => {
        pub(crate) static PROPERTIES: &[Property] = &[
            $(Property {name: $name, initial: $default, inherited: $inherits, syntax: $syntax}),+
        ];
    };
}

properties![
    ("alignment-baseline", "auto", false, Keywords(&["auto", "baseline", "before-edge", "text-before-edge", "middle", "central", "after-edge", "text-after-edge", "ideographic", "alphabetic", "hanging", "mathematical"])),
    ("baseline-shift", "0px", false, Shift),
    ("clip-rule", "nonzero", true, RULE),
    ("color-interpolation", "sRGB", true, SPACE),
    ("color-interpolation-filters", "linearRGB", true, SPACE),
    ("cx", "0px", false, Length),
    ("cy", "0px", false, Length),
    ("d", "none", false, Path),
    ("dominant-baseline", "auto", true, Keywords(&["auto", "text-bottom", "alphabetic", "ideographic", "middle", "central", "mathematical", "hanging", "text-top", "text-before-edge", "text-after-edge", "use-script", "no-change", "reset-size"])),
    ("fill-opacity", "1", true, Opacity),
    ("fill-rule", "nonzero", true, RULE),
    ("flood-color", "rgb(0, 0, 0)", false, Color),
    ("flood-opacity", "1", false, Opacity),
    ("image-rendering", "auto", true, Keywords(&["auto", "optimizeSpeed", "optimizeQuality", "crisp-edges", "pixelated"])),
    ("lighting-color", "rgb(255, 255, 255)", false, Color),
    ("marker-end", "none", true, Reference),
    ("marker-mid", "none", true, Reference),
    ("marker-start", "none", true, Reference),
    (
        "mask-type",
        "luminance",
        false,
        Keywords(&["luminance", "alpha"])
    ),
    ("paint-order", "normal", true, PaintOrder),
    ("r", "0px", false, Length),
    ("rx", "auto", false, Length),
    ("ry", "auto", false, Length),
    (
        "shape-rendering",
        "auto",
        true,
        Keywords(&["auto", "optimizeSpeed", "crispEdges", "geometricPrecision"])
    ),
    ("stop-color", "rgb(0, 0, 0)", false, Color),
    ("stop-opacity", "1", false, Opacity),
    ("stroke-dasharray", "none", true, DashList),
    ("stroke-dashoffset", "0px", true, Length),
    (
        "stroke-linecap",
        "butt",
        true,
        Keywords(&["butt", "round", "square"])
    ),
    (
        "stroke-linejoin",
        "miter",
        true,
        Keywords(&["miter", "round", "bevel"])
    ),
    ("stroke-miterlimit", "4", true, Miter),
    ("stroke-opacity", "1", true, Opacity),
    (
        "text-anchor",
        "start",
        true,
        Keywords(&["start", "middle", "end"])
    ),
    ("text-rendering", "auto", true, Keywords(&["auto", "optimizeSpeed", "optimizeLegibility", "geometricPrecision"])),
    ("unicode-bidi", "normal", false, Keywords(&["normal", "embed", "isolate", "bidi-override", "isolate-override", "plaintext"])),
    (
        "vector-effect",
        "none",
        false,
        Keywords(&["none", "non-scaling-stroke"])
    ),
    ("x", "0px", false, Length),
    ("y", "0px", false, Length),
];

pub(crate) fn property(name: &str) -> Option<&'static Property> {
    PROPERTIES
        .binary_search_by_key(&name, |property| property.name)
        .ok()
        .map(|index| &PROPERTIES[index])
}

impl Property {
    pub fn parse(&self, value: &str) -> Option<String> {
        let value = value.trim();
        for keyword in ["initial", "inherit", "unset", "revert", "revert-layer"] {
            if keyword.eq_ignore_ascii_case(value) {
                return Some(keyword.to_owned());
            }
        }
        match self.syntax {
            Keywords(values) => values
                .iter()
                .find(|option| option.eq_ignore_ascii_case(value))
                .map(|s| s.to_string()),
            Path => css_path(value, true),
            Shift => ["baseline", "sub", "super"].iter().find(|k| value.eq_ignore_ascii_case(k))
                .map(|k| k.to_string()).or_else(|| GeometryLength::parse(value).map(GeometryLength::css)).or_else(|| crate::style::animation_length(value)),
            DashList if value.eq_ignore_ascii_case("none") => Some("none".into()),
            DashList => {
                let mut lengths = Vec::new();
                for group in value.split(',') {
                    if group.trim().is_empty() { return None; }
                    for token in crate::style::split_ws_paren(group) {
                        let css = if let Some(length) = GeometryLength::parse(token) {
                            if length.px < 0. || length.percent < 0. { return None; }
                            length.css()
                        } else {
                            if token.starts_with('-') { return None; }
                            crate::style::animation_length(token)?
                        };
                        lengths.push(css);
                    }
                }
                Some(lengths.join(", "))
            }
            PaintOrder if value.eq_ignore_ascii_case("normal") => Some("normal".into()),
            PaintOrder => {
                let mut order = Vec::new();
                for token in value.split_ascii_whitespace() {
                    let part = ["fill", "stroke", "markers"].into_iter().find(|p| token.eq_ignore_ascii_case(p))?;
                    if order.contains(&part) { return None; }
                    order.push(part);
                }
                (!order.is_empty()).then(|| order.join(" "))
            }
            Length if self.initial == "auto" && value.eq_ignore_ascii_case("auto") => Some("auto".into()),
            Length => {
                let length = GeometryLength::parse(value)?;
                if matches!(self.name, "r" | "rx" | "ry") && (length.px < 0. || length.percent < 0.) {
                    return None;
                }
                Some(length.css())
            }
            Opacity => crate::style::css_opacity(value).map(|n| n.clamp(0., 1.).to_string()),
            Miter => value
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite() && *n >= 1.)
                .map(|n| n.to_string()),
            Color if value.eq_ignore_ascii_case("currentcolor") => Some("currentColor".into()),
            Color => crate::color::specified(value),
            Reference if value.eq_ignore_ascii_case("none") => Some("none".into()),
            Reference if crate::style::supports_single_url(value) => {
                let url = value[4..value.len() - 1].trim().trim_matches(['"', '\'']);
                Some(format!(
                    "url(\"{}\")",
                    url.replace('\\', "\\\\").replace('"', "\\\"")
                ))
            }
            Reference => None,
        }
    }
}

pub(crate) const GEOMETRY: [&str; 7] = ["cx", "cy", "r", "rx", "ry", "x", "y"];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GeometryLength {
    px: f32,
    percent: f32,
}

impl GeometryLength {
    pub fn parse(value: &str) -> Option<Self> {
        let mut input = cssparser::ParserInput::new(value);
        let mut parser = cssparser::Parser::new(&mut input);
        let (px, percent) = match parser.next().ok()? {
            cssparser::Token::Number { value, .. } => (*value, 0.),
            cssparser::Token::Percentage { unit_value, .. } => (0., *unit_value * 100.),
            cssparser::Token::Dimension { value, unit, .. } => {
                let factor = match unit.to_ascii_lowercase().as_str() {
                    "px" => 1., "in" => 96., "cm" => 96. / 2.54, "mm" => 96. / 25.4,
                    "q" => 96. / 101.6, "pt" => 96. / 72., "pc" => 16., _ => return None,
                };
                (*value * factor, 0.)
            }
            _ => return None,
        };
        (parser.is_exhausted() && px.is_finite() && percent.is_finite()).then_some(Self { px, percent })
    }

    pub fn add(self, rhs: Self) -> Self {
        Self { px: self.px + rhs.px, percent: self.percent + rhs.percent }
    }

    pub fn is_mixed(self) -> bool {
        self.px != 0. && self.percent != 0.
    }

    pub fn resolve(self, basis: f32) -> f32 {
        self.px + self.percent * basis / 100.
    }

    pub fn mix(self, rhs: Self, progress: f32) -> Self {
        Self { px: self.px + (rhs.px - self.px) * progress, percent: self.percent + (rhs.percent - self.percent) * progress }
    }

    pub fn css(self) -> String {
        if self.percent == 0. { format!("{}px", self.px) }
        else if self.px == 0. { format!("{}%", self.percent) }
        else { format!("calc({}% {} {}px)", self.percent, if self.px < 0. { "-" } else { "+" }, self.px.abs()) }
    }
}

pub(crate) fn underlying_length(style: &crate::LayoutStyle, name: &str) -> Option<GeometryLength> {
    let prop = property(name)?;
    GeometryLength::parse(style.svg_paint.as_ref().and_then(|m| m.get(name)).map_or(prop.initial, String::as_str))
}

pub(crate) fn set_geometry(style: &mut crate::LayoutStyle, name: &'static str, mut value: GeometryLength) {
    if matches!(name, "rx" | "ry" | "r") && value.px <= 0. && value.percent <= 0. {
        value = GeometryLength::default();
    }
    style.svg_paint.get_or_insert_with(Default::default).insert(name, value.css());
}

pub(crate) fn resolve_rect_size_hints(
    node: &obscura_dom::tree::Node,
    style: &mut crate::LayoutStyle,
    properties: &std::collections::HashMap<String, String>,
) {
    if !node.as_element().is_some_and(|name| name.ns.as_ref() == "http://www.w3.org/2000/svg") {
        return;
    }
    for name in ["width", "height"] {
        let Some(value) = node.get_attribute(name).filter(|value| value.contains("var(")) else {
            continue;
        };
        let resolved = crate::css::substitute_var_value(value, properties, 0);
        let value = resolved.as_deref().unwrap_or("auto").trim();
        if let Some(units) = value.parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0) {
            crate::style::apply_value(style, name, &format!("{units}px"));
        } else {
            crate::style::apply_value(style, name, value);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TransformReference {
    pub rect: crate::Rect,
    pub matrix: Option<crate::Affine2>,
}

pub(crate) fn resolve_transform(tree: &obscura_dom::DomTree, id: obscura_dom::tree::NodeId,
    style: &mut crate::LayoutStyle, bounds: crate::Rect, rem: f32, viewport: (f32, f32)) {
    let rect = crate::Rect::default();
    style.svg_transform_reference.get_or_insert_with(Default::default).rect = bounds;
    let property = if style.transform_declared || !style.transform_ops.is_empty() {
        crate::dom::resolved_transform_property_matrix(style, &rect, rem, viewport)
    } else {
        tree.borrow_node(id)
            .and_then(|node| style.svg_animated.as_deref().and_then(|m| m.get("transform")).cloned()
                .or_else(|| node.get_attribute("transform").map(str::to_owned)))
            .and_then(|s| s.parse::<svgtypes::Transform>().ok())
            .map_or(crate::Matrix4::IDENTITY, |value| crate::Affine2 { a: value.a as f32, b: value.b as f32,
                c: value.c as f32, d: value.d as f32, e: value.e as f32, f: value.f as f32 }.into())
    };
    let matrix = crate::dom::transform_matrix_with_property(style, &rect, rem, viewport, None, property);
    style.svg_transform_reference.as_mut().unwrap().matrix = matrix.planar_affine();
}

pub(crate) fn absolute_length(value: &str) -> Option<f32> {
    absolute_length_px(value).filter(|v| *v > 0.)
}

pub(crate) fn absolute_length_px(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.is_empty() || value.ends_with('%') || value.eq_ignore_ascii_case("auto") {
        return None;
    }
    let split = value
        .find(|ch: char| !(ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.' | 'e' | 'E')))
        .unwrap_or(value.len());
    let number = value[..split].parse::<f32>().ok()?;
    let factor = match value[split..].trim().to_ascii_lowercase().as_str() {
        "" | "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "q" => 96.0 / 101.6,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        _ => return None,
    };
    let result = number * factor;
    result.is_finite().then_some(result)
}

pub(crate) fn path_property(data: &str) -> Option<String> {
    let data = crate::style::shape::path_data(svgtypes::PathParser::from(data), true)?;
    Some(format!("path(\"{data}\")"))
}

pub(crate) fn css_path(value: &str, absolute: bool) -> Option<String> {
    if value.eq_ignore_ascii_case("none") { return Some("none".into()); }
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    parser.expect_function_matching("path").ok()?;
    let data = parser.parse_nested_block(|p| {
        let value = p.expect_string_cloned()?;
        p.expect_exhausted()?;
        Ok::<_, cssparser::ParseError<()>>(value)
    }).ok()?;
    parser.expect_exhausted().ok()?;
    let path = crate::style::shape::path_data(svgtypes::PathParser::from(data.as_ref()), absolute)?;
    Some(format!("path(\"{path}\")"))
}

pub(crate) fn path_attribute(data: &str) -> Option<String> {
    let commands = svgtypes::PathParser::from(data).take_while(Result::is_ok);
    let data = crate::style::shape::path_data(commands, true)?;
    Some(format!("path(\"{data}\")"))
}
