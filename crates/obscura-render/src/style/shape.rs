use super::decoration::compress;
use super::gradient::{nonnegative_length_percentage, nonnegative_length, length, position, Context};
use super::{split_top_level, split_ws_paren};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipReference {
    pub url: String,
    #[cfg(feature = "paint")]
    pub document: Option<std::sync::Arc<[u8]>>,
}

impl ClipReference {
    pub(crate) fn css(&self) -> String {
        let mut text = String::from("url(");
        cssparser::serialize_string(&self.url, &mut text).unwrap();
        text.push(')');
        text
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outline {
    Box,
    Commands(super::shape_commands::CommandPath),
    Ellipse {
        circle: bool,
        radii: Vec<String>,
        center: String,
    },
    Inset {
        kind: String,
        edges: Vec<String>,
        radii: Vec<Vec<String>>,
    },
    Polygon {
        points: Vec<(String, String)>,
        evenodd: bool,
        rounding: Option<String>,
    },
    Path {
        data: String,
        evenodd: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub outline: Outline,
    pub reference: String,
}

pub(super) fn shape_box(s: &str) -> bool {
    matches!(
        s,
        "margin-box"
            | "border-box"
            | "padding-box"
            | "content-box"
            | "fill-box"
            | "stroke-box"
            | "view-box"
    )
}

fn lengths(words: &[&str], nonnegative: bool, context: Option<Context>) -> Option<Vec<String>> {
    words.iter().map(|w| if nonnegative {
        nonnegative_length_percentage(w, context)
    } else {
        length(w, context)
    }).collect()
}

fn rounding(source: &str, context: Option<Context>) -> Option<Vec<Vec<String>>> {
    let mut axes = Vec::new();
    for axis in split_top_level(source, '/') {
        let mut values = lengths(&split_ws_paren(axis), true, context)?;
        if !(1..=4).contains(&values.len()) {
            return None;
        }
        compress(&mut values);
        axes.push(values);
    }
    if axes.len() > 2 {
        return None;
    }
    if axes.len() == 2 && axes[0] == axes[1] {
        axes.pop();
    }
    if axes
        .iter()
        .flatten()
        .all(|s| matches!(s.as_str(), "0px" | "0%"))
    {
        axes.clear();
    }
    Some(axes)
}

pub(crate) fn path_data(
    commands: impl Iterator<Item = Result<svgtypes::PathSegment, svgtypes::Error>>,
    absolute: bool,
) -> Option<String> {
    use svgtypes::PathSegment::*;
    let mut segments = Vec::new();
    let mut cursor = [0.0, 0.0];
    let mut start = cursor;
    for s in commands {
        let (mut op, abs, mut args) = match s.ok()? {
            MoveTo { abs, x, y } => ('m', abs, vec![x, y]),
            LineTo { abs, x, y } => ('l', abs, vec![x, y]),
            HorizontalLineTo { abs, x } => ('h', abs, vec![x]),
            VerticalLineTo { abs, y } => ('v', abs, vec![y]),
            CurveTo {
                abs,
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => ('c', abs, vec![x1, y1, x2, y2, x, y]),
            SmoothCurveTo { abs, x2, y2, x, y } => ('s', abs, vec![x2, y2, x, y]),
            Quadratic { abs, x1, y1, x, y } => ('q', abs, vec![x1, y1, x, y]),
            SmoothQuadratic { abs, x, y } => ('t', abs, vec![x, y]),
            EllipticalArc {
                abs,
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => (
                'a',
                abs,
                vec![
                    rx,
                    ry,
                    x_axis_rotation,
                    large_arc as u8 as f64,
                    sweep as u8 as f64,
                    x,
                    y,
                ],
            ),
            ClosePath { .. } => ('z', true, Vec::new()),
        };
        if absolute {
            match op {
                'z' => cursor = start,
                'h' => { if !abs { args[0] += cursor[0]; } cursor[0] = args[0]; }
                'v' => { if !abs { args[0] += cursor[1]; } cursor[1] = args[0]; }
                _ => {
                    let first = if op == 'a' { 5 } else { 0 };
                    if !abs {
                        for point in args[first..].chunks_exact_mut(2) {
                            point[0] += cursor[0];
                            point[1] += cursor[1];
                        }
                    }
                    cursor = [args[args.len() - 2], args[args.len() - 1]];
                    if op == 'm' { start = cursor; }
                }
            }
        }
        if abs || absolute { op = op.to_ascii_uppercase(); }
        let mut s = op.to_string();
        for n in args {
            if !n.is_finite() {
                return None;
            }
            s.push(' ');
            s.push_str(&n.to_string());
        }
        segments.push(s);
    }
    (!segments.is_empty()).then(|| segments.join(" "))
}

impl Shape {
    pub(crate) fn specified(value: &str) -> Option<Self> {
        Self::parse(value, None)
    }

    pub(super) fn parse(value: &str, context: Option<Context>) -> Option<Self> {
        Self::with_reference(value, context, "border-box")
    }

    pub(crate) fn specified_outside(value: &str) -> Option<Self> {
        Self::outside(value, None)
    }

    pub(super) fn outside(value: &str, context: Option<Context>) -> Option<Self> {
        let shape = Self::with_reference(value, context, "margin-box")?;
        matches!(shape.reference.as_str(), "margin-box" | "border-box" | "padding-box" | "content-box").then_some(shape)
    }

    fn with_reference(value: &str, context: Option<Context>, default_box: &str) -> Option<Self> {
        let lower;
        let value = if value.bytes().any(|b| b.is_ascii_uppercase()) {
            let mut quoted = None;
            lower = value.chars().map(|c| {
                if let Some(end) = quoted {
                    if c == end { quoted = None; }
                    c
                } else if matches!(c, '\'' | '"') {
                    quoted = Some(c);
                    c
                } else { c.to_ascii_lowercase() }
            }).collect::<String>();
            &lower
        } else { value };
        let tokens = split_ws_paren(value.trim());
        let (function, reference) = match tokens.as_slice() {
            [b] if shape_box(b) => {
                return Some(Self {
                    outline: Outline::Box,
                    reference: (*b).into(),
                })
            }
            [f] => (*f, default_box),
            [f, b] if shape_box(b) => (*f, *b),
            [b, f] if shape_box(b) => (*f, *b),
            _ => return None,
        };
        let (kind, args) = function.split_once('(')?;
        let args = args.strip_suffix(')')?.trim();
        let words = split_ws_paren(args);
        let outline = match kind {
            "shape" => Outline::Commands(super::shape_commands::CommandPath::parse(args, context)?),
            "circle" | "ellipse" => {
                let at = words.iter().position(|s| *s == "at").unwrap_or(words.len());
                let dims = &words[..at];
                if !dims.is_empty() && dims.len() != if kind == "circle" { 1 } else { 2 } {
                    return None;
                }
                let radii = dims
                    .iter()
                    .map(|w| {
                        if matches!(*w, "closest-side" | "farthest-side") {
                            Some((*w).into())
                        } else {
                            lengths(&[w], true, context)?.pop()
                        }
                    })
                    .collect::<Option<Vec<String>>>()?;
                let center = if at == words.len() {
                    String::new()
                } else {
                    let pos = position(&words[at + 1..], context)?;
                    if pos.is_empty() {
                        if context.is_some() {
                            "at 50% 50%".into()
                        } else {
                            let (x, y) = super::gradient::position_components(&words[at + 1..], None, false)?;
                            format!("at {x} {y}")
                        }
                    } else {
                        pos
                    }
                };
                Outline::Ellipse {
                    circle: kind == "circle",
                    radii,
                    center,
                }
            }
            "inset" | "xywh" | "rect" => {
                let at = words
                    .iter()
                    .position(|w| *w == "round")
                    .unwrap_or(words.len());
                let edges = &words[..at];
                if (kind == "inset" && !(1..=4).contains(&edges.len()))
                    || (kind != "inset" && edges.len() != 4)
                {
                    return None;
                }
                let mut values = Vec::new();
                for (i, &w) in edges.iter().enumerate() {
                    if kind == "rect" && w == "auto" {
                        values.push(w.into());
                        continue;
                    }
                    values.push(if kind == "xywh" && i >= 2 {
                        nonnegative_length_percentage(w, context)?
                    } else {
                        length(w, context)?
                    });
                }
                if kind == "inset" {
                    compress(&mut values)
                }
                let radii = if at < words.len() {
                    rounding(&words[at + 1..].join(" "), context)?
                } else {
                    Vec::new()
                };
                let kind = if let Some(ctx) = context.filter(|_| kind == "xywh" || kind == "rect") {
                    let affine = |v: &str| -> Option<(f32, f32)> {
                        if v == "auto" {
                            return Some((0.0, 0.0));
                        }
                        let resolve = |basis| {
                            super::resolve_contextual_length(
                                v,
                                ctx.font,
                                ctx.root,
                                ctx.viewport.0 / 100.0,
                                ctx.viewport.1 / 100.0,
                                basis,
                            )
                        };
                        let px = resolve(0.0)?;
                        Some((resolve(100.0)? - px, px))
                    };
                    let text = |p: f32, n: f32, percentage: bool| {
                        if n == 0.0 {
                            format!("{p}%")
                        } else if p == 0.0 && !percentage {
                            format!("{n}px")
                        } else {
                            format!(
                                "calc({p}% {} {}px)",
                                if n < 0.0 { "-" } else { "+" },
                                n.abs()
                            )
                        }
                    };
                    let complement = |v: &str| -> Option<String> {
                        if v == "auto" {
                            return Some("0%".into());
                        }
                        let (p, l) = affine(v)?;
                        Some(text(100.0 - p, -l, true))
                    };
                    let start = |v: &str| -> Option<String> {
                        if v == "auto" {
                            return Some("0%".into());
                        }
                        if v.starts_with("calc(") {
                            let (p, l) = affine(v)?;
                            return Some(text(p, l, v.contains('%')));
                        }
                        Some(v.into())
                    };
                    if kind == "rect" {
                        values = vec![
                            start(&values[0])?,
                            complement(&values[1])?,
                            complement(&values[2])?,
                            start(&values[3])?,
                        ];
                    } else {
                        let (x, y, w, h) = (
                            affine(&values[0])?,
                            affine(&values[1])?,
                            affine(&values[2])?,
                            affine(&values[3])?,
                        );
                        values = vec![
                            start(&values[1])?,
                            text(100.0 - x.0 - w.0, -x.1 - w.1, true),
                            text(100.0 - y.0 - h.0, -y.1 - h.1, true),
                            start(&values[0])?,
                        ];
                    }
                    compress(&mut values);
                    "inset"
                } else {
                    kind
                };
                Outline::Inset {
                    kind: kind.into(),
                    edges: values,
                    radii,
                }
            }
            "polygon" => {
                let parts = split_top_level(args, ',');
                let first = split_ws_paren(parts.first()?.trim());
                let mut head = &first[..];
                let evenodd = head.first() == Some(&"evenodd");
                if matches!(head.first(), Some(&"evenodd" | &"nonzero")) {
                    head = &head[1..]
                }
                let mut rounding = None;
                if let ["round", n] = head {
                    let radius = nonnegative_length(n, context)?;
                    if radius != "0px" {
                        rounding = Some(radius)
                    }
                    head = &[];
                }
                let header = head.is_empty();
                let mut points = Vec::new();
                for p in &parts[usize::from(header)..] {
                    let tokens = split_ws_paren(p.trim());
                    let [x, y] = tokens.as_slice() else {
                        return None;
                    };
                    points.push((length(x, context)?, length(y, context)?));
                }
                if points.is_empty() {
                    return None;
                }
                Outline::Polygon {
                    points,
                    evenodd,
                    rounding,
                }
            }
            "path" => {
                let mut input = cssparser::ParserInput::new(args);
                let mut p = cssparser::Parser::new(&mut input);
                let rule = p
                    .try_parse(|q| {
                        let rule = q.expect_ident_cloned()?;
                        q.expect_comma()?;
                        Ok::<_, cssparser::BasicParseError>(rule)
                    })
                    .ok();
                if rule
                    .as_deref()
                    .is_some_and(|r| !matches!(r, "evenodd" | "nonzero"))
                {
                    return None;
                }
                let data = path_data(svgtypes::PathParser::from(p.expect_string().ok()?.as_ref()), context.is_some())?;
                if !p.is_exhausted() {
                    return None;
                }
                Outline::Path {
                    data,
                    evenodd: rule.as_deref() == Some("evenodd"),
                }
            }
            _ => return None,
        };
        Some(Self {
            outline,
            reference: reference.into(),
        })
    }

    pub fn css(&self) -> String {
        self.with_default_box("border-box")
    }

    pub(crate) fn outside_css(&self) -> String {
        self.with_default_box("margin-box")
    }

    pub(super) fn with_default_box(&self, default_box: &str) -> String {
        let mut value = match &self.outline {
            Outline::Commands(path) => path.css(),
            Outline::Box => return self.reference.clone(),
            Outline::Ellipse {
                circle,
                radii,
                center,
            } => {
                let mut parts = Vec::new();
                if radii.iter().any(|w| w != "closest-side") {
                    parts.extend(radii.iter().cloned());
                }
                if !center.is_empty() {
                    parts.push(center.clone())
                }
                format!(
                    "{}({})",
                    if *circle { "circle" } else { "ellipse" },
                    parts.join(" ")
                )
            }
            Outline::Inset { kind, edges, radii } => {
                let mut args = edges.join(" ");
                if !radii.is_empty() {
                    args.push_str(" round ");
                    args.push_str(
                        &radii
                            .iter()
                            .map(|v| v.join(" "))
                            .collect::<Vec<_>>()
                            .join(" / "),
                    );
                }
                format!("{kind}({args})")
            }
            Outline::Polygon {
                points,
                evenodd,
                rounding,
            } => {
                let mut parts = Vec::new();
                let mut head = Vec::new();
                if *evenodd {
                    head.push("evenodd".into())
                }
                if let Some(radius) = rounding {
                    head.push(format!("round {radius}"))
                }
                if !head.is_empty() {
                    parts.push(head.join(" "))
                }
                parts.extend(points.iter().map(|(x, y)| format!("{x} {y}")));
                format!("polygon({})", parts.join(", "))
            }
            Outline::Path { data, evenodd } => format!(
                "path({}\"{data}\")",
                if *evenodd { "evenodd, " } else { "" }
            ),
        };
        if self.reference != default_box {
            value.push(' ');
            value.push_str(&self.reference)
        }
        value
    }
}

#[cfg(feature = "paint")]
pub(crate) fn center(
    value: &str,
    style: &crate::LayoutStyle,
    root: f32,
    viewport: (f32, f32),
) -> Option<(String, String)> {
    if value.is_empty() {
        return Some(("50%".into(), "50%".into()));
    }
    let ctx = Context {
        dark: style.color_scheme_dark,
        font: style.font_size.unwrap_or(16.0),
        zero_advance: None,
        line: &|| crate::inline::used_line_height(style),
        current: crate::color::BLACK,
        root,
        viewport,
        base: None,
    };
    super::gradient::position_components(&split_ws_paren(value), Some(ctx), true)
}
