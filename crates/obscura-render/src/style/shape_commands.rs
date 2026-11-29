use super::gradient::{angle, length, position_components, Context};
use super::{split_top_level, split_ws_paren};

type Point = (String, String);

#[derive(Clone, Debug, PartialEq)]
enum Segment {
    Move(Point),
    Line(Point),
    Horizontal(String),
    Vertical(String),
    Curve(Point, Control, Option<Control>),
    Smooth(Point, Option<Control>),
    Arc(Point, ArcRadii),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
struct Control {
    point: Point,
    from: Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    Start,
    End,
    Origin,
}

impl Anchor {
    fn default_for(relative: bool) -> Self {
        if relative {
            Self::Start
        } else {
            Self::Origin
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ArcRadii {
    x: String,
    y: Option<String>,
    angle: String,
    cw: bool,
    large: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Command {
    relative: bool,
    segment: Segment,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CommandPath {
    origin: Point,
    commands: Vec<Command>,
    pub(crate) evenodd: bool,
}

fn point(words: &[&str], context: Option<Context>, relative: bool) -> Option<Point> {
    if relative {
        let [x, y] = words else { return None };
        Some((length(x, context)?, length(y, context)?))
    } else {
        position_components(words, context, context.is_some())
    }
}

fn axis(horizontal: bool, word: &str) -> Option<&'static str> {
    match (horizontal, word) {
        (true, "left" | "x-start") | (false, "top" | "y-start") => Some("0%"),
        (true, "right" | "x-end") | (false, "bottom" | "y-end") => Some("100%"),
        (_, "center") => Some("50%"),
        _ => None,
    }
}

fn control(words: &[&str], relative: bool, context: Option<Context>) -> Option<Control> {
    let (words, from, coordinates) = match words {
        [v @ .., "from", anchor] => (
            v,
            match *anchor {
                "start" => Anchor::Start,
                "end" => Anchor::End,
                "origin" => Anchor::Origin,
                _ => return None,
            },
            true,
        ),
        _ => (words, Anchor::default_for(relative), relative),
    };
    Some(Control {
        point: point(words, context, coordinates)?,
        from,
    })
}

impl Command {
    fn parse(value: &str, context: Option<Context>) -> Option<Self> {
        if value == "close" {
            return Some(Self {
                relative: false,
                segment: Segment::Close,
            });
        }
        let parts = split_top_level(value, '/');
        let words = split_ws_paren(parts.first()?.trim());
        let [name, mode, rest @ ..] = words.as_slice() else {
            return None;
        };
        let relative = match *mode {
            "to" => false,
            "by" => true,
            _ => return None,
        };
        if parts.len() > 1 && (*name != "curve" || parts.len() != 2) {
            return None;
        }
        let segment = match *name {
            "move" => Segment::Move(point(rest, context, relative)?),
            "line" => Segment::Line(point(rest, context, relative)?),
            "hline" | "vline" => {
                let [v] = rest else { return None };
                let v = if let Some(n) = axis(*name == "hline", v).filter(|_| !relative) {
                    if context.is_some() { n } else { *v }.to_owned()
                } else {
                    length(v, context)?
                };
                if *name == "hline" {
                    Segment::Horizontal(v)
                } else {
                    Segment::Vertical(v)
                }
            }
            "curve" | "smooth" => {
                let index = rest.iter().position(|v| *v == "with").unwrap_or(rest.len());
                let end = point(&rest[..index], context, relative)?;
                let first = if index < rest.len() {
                    Some(control(&rest[index + 1..], relative, context)?)
                } else {
                    None
                };
                if *name == "smooth" {
                    Segment::Smooth(end, first)
                } else {
                    let second = match parts.get(1) {
                        Some(raw) => Some(control(&split_ws_paren(raw.trim()), relative, context)?),
                        None => None,
                    };
                    Segment::Curve(end, first?, second)
                }
            }
            "arc" => {
                let index = rest.iter().position(|v| {
                    matches!(*v, "of" | "cw" | "ccw" | "large" | "small" | "rotate")
                })?;
                let end = point(&rest[..index], context, relative)?;
                let mut tokens = rest[index..].iter().copied().peekable();
                let (mut radii, mut cw, mut large, mut rotation) = (None, None, None, None);
                while let Some(token) = tokens.next() {
                    match token {
                        "of" if radii.is_none() => {
                            let x = length(tokens.next()?, context)?;
                            let y = tokens.peek().and_then(|v| length(v, context));
                            if y.is_some() {
                                tokens.next();
                            }
                            radii = Some((x, y));
                        }
                        "cw" | "ccw" if cw.is_none() => cw = Some(token == "cw"),
                        "small" | "large" if large.is_none() => large = Some(token == "large"),
                        "rotate" if rotation.is_none() => {
                            rotation = Some(angle(tokens.next()?, context.is_some())?)
                        }
                        _ => return None,
                    }
                }
                let (x, y) = radii?;
                Segment::Arc(
                    end,
                    ArcRadii {
                        x,
                        y,
                        angle: rotation.unwrap_or_else(|| "0deg".into()),
                        cw: cw.unwrap_or(false),
                        large: large.unwrap_or(false),
                    },
                )
            }
            _ => return None,
        };
        Some(Self { relative, segment })
    }

    fn css(&self) -> String {
        let mode = if self.relative { "by" } else { "to" };
        let p = |p: &Point| format!("{} {}", p.0, p.1);
        let c = |c: &Control| {
            let mut value = p(&c.point);
            if c.from != Anchor::default_for(self.relative) {
                value.push_str(match c.from {
                    Anchor::Origin => " from origin",
                    Anchor::Start => " from start",
                    Anchor::End => " from end",
                });
            }
            value
        };
        match &self.segment {
            Segment::Close => "close".into(),
            Segment::Move(end) => format!("move {mode} {}", p(end)),
            Segment::Line(end) => format!("line {mode} {}", p(end)),
            Segment::Horizontal(end) => format!("hline {mode} {end}"),
            Segment::Vertical(end) => format!("vline {mode} {end}"),
            Segment::Curve(end, a, b) => {
                let mut value = format!("curve {mode} {} with {}", p(end), c(a));
                if let Some(b) = b {
                    value.push_str(" / ");
                    value.push_str(&c(b));
                }
                value
            }
            Segment::Smooth(end, a) => {
                let mut value = format!("smooth {mode} {}", p(end));
                if let Some(a) = a {
                    value.push_str(" with ");
                    value.push_str(&c(a));
                }
                value
            }
            Segment::Arc(end, r) => {
                let mut value = format!("arc {mode} {} of {}", p(end), r.x);
                if let Some(y) = &r.y {
                    value.push(' ');
                    value.push_str(y);
                }
                if r.cw {
                    value.push_str(" cw");
                }
                if r.large {
                    value.push_str(" large");
                }
                if super::parse_css_angle(&r.angle) != Some(0.) {
                    value.push_str(" rotate ");
                    value.push_str(&r.angle);
                }
                value
            }
        }
    }
}

impl CommandPath {
    pub(super) fn parse(value: &str, context: Option<Context>) -> Option<Self> {
        let lower = value.to_ascii_lowercase();
        let mut parts = split_top_level(&lower, ',').into_iter();
        let words = split_ws_paren(parts.next()?.trim());
        let (evenodd, origin) = match words.as_slice() {
            ["from", start @ ..] | ["nonzero", "from", start @ ..] => (false, start),
            ["evenodd", "from", start @ ..] => (true, start),
            _ => return None,
        };
        let commands = parts
            .map(|s| Command::parse(s.trim(), context))
            .collect::<Option<Vec<_>>>()?;
        if commands.is_empty() {
            return None;
        }
        Some(Self {
            evenodd,
            origin: point(origin, context, false)?,
            commands,
        })
    }

    pub(crate) fn css(&self) -> String {
        let mut value = format!(
            "shape({}from {} {}",
            if self.evenodd { "evenodd " } else { "" },
            self.origin.0,
            self.origin.1
        );
        for c in &self.commands {
            value.push_str(", ");
            value.push_str(&c.css());
        }
        value.push(')');
        value
    }
}

impl CommandPath {
    pub(crate) fn from_svg(source: &str, evenodd: bool) -> Option<Self> {
        use svgtypes::PathSegment::*;
        let pt = |x: f64, y: f64| (format!("{x}px"), format!("{y}px"));
        let ctl = |abs: bool, x, y| Control {
            point: pt(x, y),
            from: Anchor::default_for(!abs),
        };
        let mut ops = svgtypes::PathParser::from(source);
        let MoveTo { x, y, .. } = ops.next()?.ok()? else {
            return None;
        };
        let mut path = Self {
            origin: pt(x, y),
            evenodd,
            commands: Vec::new(),
        };
        for op in ops {
            let (abs, segment) = match op.ok()? {
                MoveTo { abs, x, y } => (abs, Segment::Move(pt(x, y))),
                LineTo { abs, x, y } => (abs, Segment::Line(pt(x, y))),
                HorizontalLineTo { abs, x } => (abs, Segment::Horizontal(format!("{x}px"))),
                VerticalLineTo { abs, y } => (abs, Segment::Vertical(format!("{y}px"))),
                CurveTo {
                    abs,
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => (
                    abs,
                    Segment::Curve(pt(x, y), ctl(abs, x1, y1), Some(ctl(abs, x2, y2))),
                ),
                Quadratic { abs, x1, y1, x, y } => {
                    (abs, Segment::Curve(pt(x, y), ctl(abs, x1, y1), None))
                }
                SmoothCurveTo { abs, x2, y2, x, y } => {
                    (abs, Segment::Smooth(pt(x, y), Some(ctl(abs, x2, y2))))
                }
                SmoothQuadratic { abs, x, y } => (abs, Segment::Smooth(pt(x, y), None)),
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
                    abs,
                    Segment::Arc(
                        pt(x, y),
                        ArcRadii {
                            x: format!("{rx}px"),
                            y: Some(format!("{ry}px")),
                            angle: format!("{x_axis_rotation}deg"),
                            cw: sweep,
                            large: large_arc,
                        },
                    ),
                ),
                ClosePath { .. } => (true, Segment::Close),
            };
            path.commands.push(Command {
                relative: !abs,
                segment,
            });
        }
        Some(path)
    }

    pub(crate) fn combine(
        &self,
        other: &Self,
        x: f32,
        y: f32,
        mix: impl Fn(&str, &str) -> Option<String>,
    ) -> Option<Self> {
        use Segment::*;
        if self.evenodd != other.evenodd || self.commands.len() != other.commands.len() {
            return None;
        }
        let axis_mix = |horizontal: bool, a: &str, b: &str| {
            let name = if horizontal {
                "background-position-x"
            } else {
                "background-position-y"
            };
            let a = axis(horizontal, a)
                .map(str::to_owned)
                .or_else(|| super::decoration::animation_axis_position(name, a))?;
            let b = axis(horizontal, b)
                .map(str::to_owned)
                .or_else(|| super::decoration::animation_axis_position(name, b))?;
            mix(&a, &b)
        };
        let pt = |a: &Point, b: &Point| {
            Some((axis_mix(true, &a.0, &b.0)?, axis_mix(false, &a.1, &b.1)?))
        };
        let ctl = |a: &Control, b: &Control| {
            (a.from == b.from).then(|| {
                Some(Control {
                    point: pt(&a.point, &b.point)?,
                    from: a.from,
                })
            })?
        };
        let opt = |a: &Option<Control>, b: &Option<Control>| match (a, b) {
            (Some(a), Some(b)) => Some(Some(ctl(a, b)?)),
            (None, None) => Some(None),
            _ => None,
        };
        let mut commands = Vec::with_capacity(self.commands.len());
        for (a, b) in self.commands.iter().zip(&other.commands) {
            if a.relative != b.relative {
                return None;
            }
            let segment = match (&a.segment, &b.segment) {
                (Move(a), Move(b)) => Move(pt(a, b)?),
                (Line(a), Line(b)) => Line(pt(a, b)?),
                (Horizontal(a), Horizontal(b)) => Horizontal(axis_mix(true, a, b)?),
                (Vertical(a), Vertical(b)) => Vertical(axis_mix(false, a, b)?),
                (Curve(a, c, d), Curve(b, e, f)) => Curve(pt(a, b)?, ctl(c, e)?, opt(d, f)?),
                (Smooth(a, c), Smooth(b, d)) => Smooth(pt(a, b)?, opt(c, d)?),
                (Arc(a, c), Arc(b, d)) => {
                    let ry = match (&c.y, &d.y) {
                        (None, None) => None,
                        (Some(a), Some(b)) => Some(mix(a, b)?),
                        _ => return None,
                    };
                    let flag =
                        |a: bool, b: bool| x * f32::from(a as u8) + y * f32::from(b as u8) > 0.;
                    let rotation = super::parse_css_angle(&c.angle)? * x
                        + super::parse_css_angle(&d.angle)? * y;
                    Arc(
                        pt(a, b)?,
                        ArcRadii {
                            x: mix(&c.x, &d.x)?,
                            y: ry,
                            angle: format!("{rotation}deg"),
                            cw: flag(c.cw, d.cw),
                            large: flag(c.large, d.large),
                        },
                    )
                }
                (Close, Close) => Close,
                _ => return None,
            };
            commands.push(Command {
                relative: a.relative,
                segment,
            });
        }
        Some(Self {
            origin: pt(&self.origin, &other.origin)?,
            evenodd: self.evenodd,
            commands,
        })
    }

    pub(crate) fn svg(
        &self,
        width: f32,
        height: f32,
        resolve: impl Fn(&str, f32) -> Option<f32>,
    ) -> Option<String> {
        use std::fmt::Write;
        let coordinate = |v: &str, horizontal: bool| {
            let basis = if horizontal { width } else { height };
            let axis_name = if horizontal {
                "background-position-x"
            } else {
                "background-position-y"
            };
            let normalized = super::decoration::animation_axis_position(
                axis_name,
                axis(horizontal, v).unwrap_or(v),
            )?;
            resolve(&normalized, basis)
        };
        let pt = |p: &Point| Some((coordinate(&p.0, true)?, coordinate(&p.1, false)?));
        let mut current = pt(&self.origin)?;
        let mut subpath = current;
        let mut data = format!("M {} {}", current.0, current.1);
        for command in &self.commands {
            let start = current;
            let base = if command.relative { start } else { (0., 0.) };
            let end = |p: &Point| {
                let (x, y) = pt(p)?;
                Some((x + base.0, y + base.1))
            };
            let ctrl = |p: &Control, end: (f32, f32)| {
                let (x, y) = pt(&p.point)?;
                let origin = match p.from {
                    Anchor::Start => start,
                    Anchor::End => end,
                    Anchor::Origin => (0., 0.),
                };
                Some((x + origin.0, y + origin.1))
            };
            match &command.segment {
                Segment::Move(p) | Segment::Line(p) => {
                    current = end(p)?;
                    let op = if matches!(command.segment, Segment::Move(_)) {
                        subpath = current;
                        'M'
                    } else {
                        'L'
                    };
                    write!(data, " {op} {} {}", current.0, current.1).ok()?;
                }
                Segment::Horizontal(p) => {
                    current.0 = coordinate(p, true)? + base.0;
                    write!(data, " H {}", current.0).ok()?;
                }
                Segment::Vertical(p) => {
                    current.1 = coordinate(p, false)? + base.1;
                    write!(data, " V {}", current.1).ok()?;
                }
                Segment::Curve(p, c, d) => {
                    current = end(p)?;
                    let a = ctrl(c, current)?;
                    if let Some(d) = d {
                        let b = ctrl(d, current)?;
                        write!(data, " C {} {} {} {}", a.0, a.1, b.0, b.1).ok()?;
                    } else {
                        write!(data, " Q {} {}", a.0, a.1).ok()?;
                    }
                    write!(data, " {} {}", current.0, current.1).ok()?;
                }
                Segment::Smooth(p, c) => {
                    current = end(p)?;
                    if let Some(c) = c {
                        let a = ctrl(c, current)?;
                        write!(data, " S {} {}", a.0, a.1).ok()?;
                    } else {
                        data.push_str(" T");
                    }
                    write!(data, " {} {}", current.0, current.1).ok()?;
                }
                Segment::Arc(p, r) => {
                    current = end(p)?;
                    let (rx, ry) = if let Some(y) = &r.y {
                        (resolve(&r.x, width)?, resolve(y, height)?)
                    } else {
                        let radius = resolve(&r.x, width.hypot(height) / std::f32::consts::SQRT_2)?;
                        (radius, radius)
                    };
                    write!(
                        data,
                        " A {} {} {} {} {} {} {}",
                        rx.abs(),
                        ry.abs(),
                        super::parse_css_angle(&r.angle)?,
                        r.large as u8,
                        r.cw as u8,
                        current.0,
                        current.1
                    )
                    .ok()?;
                }
                Segment::Close => {
                    data.push_str(" Z");
                    current = subpath;
                }
            }
        }
        Some(data)
    }
}
