mod channels;
pub(crate) use channels::{color_channel, specified_channel_math, unresolved_channel};
mod functions;
mod numeric;
pub(crate) use numeric::{Calculation, NumericContext};
mod position;
pub(in crate::style) use position::{angle_css, angle_percentage, length_percentage_css};
pub(crate) use position::{font_relative_coordinate, pixel_percentage, pixel_percentage_css};
#[cfg(feature = "paint")]
mod typed;
#[cfg(feature = "paint")]
pub use typed::{typed_calculation, NumericNode};
mod parser;
mod intrinsic;
pub use intrinsic::resolve_intrinsic_size;
pub(crate) use intrinsic::is_function as is_intrinsic_size;
pub(crate) use intrinsic::computed as computed_intrinsic;
pub(crate) use intrinsic::combine as combine_intrinsic;

use std::collections::BTreeMap;
use functions::Function;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Base { Length, Angle, Time, Frequency, Resolution, Flex, Percent }

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Type([i16; 7]);

impl Type {
    fn of(base: Option<Base>) -> Self {
        let mut ty = Self::default();
        if let Some(base) = base { ty.0[base as usize] = 1; }
        ty
    }

    fn is_numeric_value(self) -> bool {
        let mut powers = self.0.into_iter().filter(|power| *power != 0);
        matches!(powers.next(), None | Some(1)) && powers.next().is_none()
    }

    fn product(mut self, rhs: Self, inverse: bool) -> Option<Self> {
        for (a, b) in self.0.iter_mut().zip(rhs.0) {
            *a = if inverse { a.checked_sub(b)? } else { a.checked_add(b)? };
        }
        Some(self)
    }

    fn hint(mut self, hint: Option<Base>) -> Self {
        if let Some(base) = hint {
            let percent = self.0[Base::Percent as usize];
            self.0[Base::Percent as usize] = 0;
            self.0[base as usize] += percent;
        }
        self
    }
}

pub(crate) fn absolute_length_px(value: f64, unit: &str) -> Option<f32> {
    let (base, canonical, scale) = unit_info(unit)?;
    (base == Some(Base::Length) && canonical == "px").then_some((value * scale) as f32)
}

fn unit_info(unit: &str) -> Option<(Option<Base>, &str, f64)> {
    use Base::*;
    let (base, unit, scale) = match unit {
        "" => return Some((None, "", 1.)),
        "%" => (Percent, "%", 1.),
        "px" => (Length, "px", 1.),
        "cm" => (Length, "px", 96. / 2.54),
        "mm" => (Length, "px", 96. / 25.4),
        "q" => (Length, "px", 96. / 101.6),
        "in" => (Length, "px", 96.),
        "pt" => (Length, "px", 96. / 72.),
        "pc" => (Length, "px", 16.),
        "em" | "rem" | "ch" | "rch" | "ex" | "rex" | "cap" | "rcap" | "lh" | "rlh" |
        "ic" | "ric" | "vw" | "vh" | "vi" | "vb" | "vmin" | "vmax" | "svw" | "svh" |
        "svi" | "svb" | "svmin" | "svmax" | "lvw" | "lvh" | "lvi" | "lvb" | "lvmin" |
        "lvmax" | "dvw" | "dvh" | "dvi" | "dvb" | "dvmin" | "dvmax" | "cqw" | "cqh" |
        "cqi" | "cqb" | "cqmin" | "cqmax" => (Length, unit, 1.),
        "deg" => (Angle, "deg", 1.),
        "turn" => (Angle, "deg", 360.),
        "grad" => (Angle, "deg", 0.9),
        "rad" => (Angle, "deg", 180. / std::f64::consts::PI),
        "s" => (Time, "s", 1.),
        "ms" => (Time, "s", 0.001),
        "hz" => (Frequency, "hz", 1.),
        "khz" => (Frequency, "hz", 1000.),
        "x" | "dppx" => (Resolution, "dppx", 1.),
        "dpi" => (Resolution, "dppx", 1. / 96.),
        "dpcm" => (Resolution, "dppx", 2.54 / 96.),
        "fr" => (Flex, "fr", 1.),
        _ => return None,
    };
    Some((Some(base), unit, scale))
}

pub(crate) fn relative_length_unit(unit: &str) -> bool {
    matches!(unit_info(&unit.to_ascii_lowercase()), Some((Some(Base::Length), canonical, _)) if canonical != "px")
}

#[derive(Clone, Copy, Default)]
pub(super) struct Context<'a> {
    lengths: Option<&'a super::LengthContext>,
    glyphs: Option<[[f32; 2]; 2]>,
    channels: Option<(&'a [&'a str], &'a [f32; 4])>,
    container_size: Option<[f32; 2]>,
    resolve_percent: bool,
    container_logical: Option<[f32; 2]>,
    percentage_is_numeric: bool,
    angle_percent: bool,
    absolute: bool,
    intrinsic_px: Option<f32>,
    siblings: Option<(usize, usize)>,
    line: Option<f32>,
    root_line: Option<f32>,
    checking: bool,
}

fn container_scale(unit: &str, context: Context) -> Option<f32> {
    let size = match unit {
        "cqw" => context.container_size?[0],
        "cqh" => context.container_size?[1],
        "cqi" => context.container_logical?[0],
        "cqb" => context.container_logical?[1],
        "cqmin" => { let [i, b] = context.container_logical?; i.min(b) }
        "cqmax" => { let [i, b] = context.container_logical?; i.max(b) }
        _ => return None,
    };
    Some(size / 100.)
}

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Literal(f64, String),
    Channel(String),
    Sum(Vec<(bool, Expr)>),
    Product(Vec<(bool, Expr)>),
    Call(Function, Vec<Expr>),
    None,
    Size,
    SiblingIndex,
    SiblingCount,
}

fn clamp_numeric(value: f64, maximum: f64) -> f64 {
    if value.is_nan() { 0. } else { value.clamp(-maximum, maximum) }
}

pub(crate) fn numeric_text(value: f64) -> String {
    if value.is_nan() { return "NaN".into(); }
    if value.is_infinite() {
        return if value.is_sign_negative() { "-infinity" } else { "infinity" }.into();
    }
    if value == 0. { return "0".into(); }
    // Blink serializes CSS numeric literals with six significant digits in general format.
    if value.fract() == 0. && value.abs() < 1e6 { return (value as i32).to_string(); }
    let scientific = format!("{value:.5e}");
    let (significand, exponent) = scientific.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    if !(-4..6).contains(&exponent) {
        return format!("{}e{exponent:+03}", significand.trim_end_matches('0').trim_end_matches('.'));
    }
    let precision = (5 - exponent) as usize;
    let fixed = format!("{value:.precision$}");
    if precision == 0 { fixed } else { fixed.trim_end_matches('0').trim_end_matches('.').into() }
}

impl Expr {
    fn literal(value: f64, unit: &str) -> Option<Self> {
        let (_, unit, scale) = unit_info(unit)?;
        Some(Self::Literal(value * scale, unit.into()))
    }

    fn uses_unit(&self, unit: &str) -> bool {
        self.has_unit(|name| name == unit)
    }

    fn has_unit(&self, check: impl Fn(&str) -> bool + Copy) -> bool {
        match self {
            Self::Literal(_, u) => check(u),
            Self::Sum(args) | Self::Product(args) => args.iter().any(|(_, v)| v.has_unit(check)),
            Self::Call(_, args) => args.iter().any(|v| v.has_unit(check)),
            _ => false,
        }
    }

    fn ty(&self, hint: Option<Base>) -> Option<Type> {
        match self {
            Self::Literal(_, unit) => Some(Type::of(unit_info(unit)?.0).hint(hint)),
            Self::Size => Some(Type::of(Some(Base::Length))),
            Self::None => None,
            Self::SiblingIndex | Self::SiblingCount | Self::Channel(_) => Some(Type::default()),
            Self::Sum(terms) => {
                let first = terms.first()?.1.ty(hint)?;
                terms.iter().skip(1).all(|(_, v)| v.ty(hint) == Some(first)).then_some(first)
            }
            Self::Product(terms) => terms.iter().try_fold(Type::default(), |ty, (inv, v)| ty.product(v.ty(hint)?, *inv)),
            Self::Call(f, args) => f.ty(args, hint),
        }
    }

    fn simplify(self, context: Context) -> Self {
        match self {
            Self::Literal(n, unit) => {
                if context.angle_percent {
                    let value = clamp_numeric(n, f64::from(f32::MAX)) as f32;
                    match unit.as_str() {
                        "%" => return Self::Literal(f64::from((value / 100.) * 360.), "deg".into()),
                        "deg" => return Self::Literal(f64::from(value), unit),
                        _ => {}
                    }
                }
                let line = match unit.as_str() {
                    "ch" => context.glyphs.map(|g| g[0][0]), "ex" => context.glyphs.map(|g| g[0][1]),
                    "rch" => context.glyphs.map(|g| g[1][0]), "rex" => context.glyphs.map(|g| g[1][1]),
                    "lh" => context.line, "rlh" => context.root_line, _ => None,
                };
                if let Some(scale) = line.or_else(|| container_scale(&unit, context)) {
                    return Self::Literal(n * f64::from(scale), "px".into());
                }
                if let Some(cx) = context.lengths {
                    let scale = match unit.as_str() {
                        "%" if context.resolve_percent => {
                            return Self::Literal(((n as f32 / 100.) * cx.percent_base) as f64, "px".into());
                        }
                        "rem" => Some(cx.rem_px), "em" => Some(cx.em_px),
                        "ch" => Some(cx.ch_px), "ex" => Some(cx.em_px * 0.528_320_3),
                        "vw" | "svw" | "lvw" | "dvw" => Some(cx.vw),
                        "vh" | "svh" | "lvh" | "dvh" => Some(cx.vh),
                        "vmin" | "svmin" | "lvmin" | "dvmin" => Some(cx.vw.min(cx.vh)),
                        "vmax" | "svmax" | "lvmax" | "dvmax" => Some(cx.vw.max(cx.vh)),
                        _ => None,
                    };
                    if let Some(s) = scale { return Self::Literal(n * s as f64, "px".into()); }
                }
                Self::Literal(n, unit)
            }
            Self::Sum(terms) => Self::sum(terms.into_iter().map(|(neg, v)| (neg, v.simplify(context)))),
            Self::Product(terms) => {
                let mut factors = Vec::new();
                for (inverse, expr) in terms {
                    match expr.simplify(context) {
                        Self::Product(nested) => factors.extend(nested.into_iter().map(|(inv, v)| (inv ^ inverse, v))),
                        atom => factors.push((inverse, atom)),
                    }
                }
                let mut coefficient = 1.;
                let mut rest = Vec::new();
                for (inverse, factor) in factors {
                    match factor {
                        Self::Literal(n, u) if u.is_empty() => {
                            if inverse { coefficient /= n; } else { coefficient *= n; }
                        }
                        factor => rest.push((inverse, factor)),
                    }
                }
                if rest.is_empty() { return Self::Literal(coefficient, String::new()); }
                if rest.len() == 1 && !rest[0].0 {
                    let term = rest.pop().unwrap().1;
                    return match term {
                        Self::Literal(n, u) => Self::Literal(coefficient * n, u),
                        Self::Sum(terms) if terms.iter().all(|(_, e)| matches!(e, Self::Literal(_, _))) => {
                            Self::sum(terms.into_iter().map(|(inv, v)| match v {
                                Self::Literal(n, u) => (inv, Self::Literal(n * coefficient, u)),
                                other => (inv, other),
                            }))
                        }
                        other if coefficient == 1. => other,
                        other => Self::Product(vec![(false, Self::Literal(coefficient, String::new())), (false, other)]),
                    };
                }
                let absolute_factors = || rest.iter().all(|(_, factor)| {
                    matches!(factor, Self::Literal(_, unit) if matches!(unit.as_str(), "px" | "deg" | "s" | "dppx" | "hz" | "fr"))
                });
                if context.lengths.is_some() || context.angle_percent || context.absolute && absolute_factors() {
                    if let Some(folded) = Self::reduce_dimensions(coefficient, &rest) { return folded; }
                }
                if coefficient != 1. || rest[0].0 {
                    rest.insert(0, (false, Self::Literal(coefficient, String::new())));
                }
                Self::Product(rest)
            }
            Self::Call(f, args) => {
                let args: Vec<_> = args.into_iter().map(|v| v.simplify(context)).collect();
                if args.len() == 1 && matches!(f, Function::Min | Function::Max) {
                    return args.into_iter().next().unwrap();
                }
                f.fold(&args, context.percentage_is_numeric, context.absolute || context.lengths.is_some()).unwrap_or(Self::Call(f, args))
            }
            Self::SiblingIndex | Self::SiblingCount => {
                if let Some((index, count)) = context.siblings {
                    Self::Literal(if matches!(self, Self::SiblingIndex) { index } else { count } as f64, String::new())
                } else { self }
            }
            Self::Channel(name) => {
                let value = context.channels.and_then(|(names, values)| {
                    let index = if name == "alpha" { 3 } else { names.iter().position(|n| *n == name)? };
                    Some(values[index])
                });
                value.map_or(Self::Channel(name), |n| Self::Literal(n as f64, String::new()))
            }
            Self::Size => context.intrinsic_px.map_or(Self::Size, |v| Self::Literal(v as f64, "px".into())),
            Self::None => Self::None,
        }
    }

    fn sum(terms: impl Iterator<Item = (bool, Expr)>) -> Self {
        let mut positions = BTreeMap::new();
        let mut terms_in_order: Vec<(bool, Expr)> = Vec::new();
        let mut add = |negative: bool, term| {
            if let Self::Literal(n, u) = &term {
                let index = *positions.entry(u.clone()).or_insert(terms_in_order.len());
                if let Some((sign, Self::Literal(sum, _))) = terms_in_order.get_mut(index) {
                    *sum = (if *sign { -*sum } else { *sum }) + if negative { -*n } else { *n };
                    *sign = false;
                    return;
                }
            }
            terms_in_order.push((negative, term));
        };
        for (negative, term) in terms {
            match term {
                Self::Sum(nested) => {
                    for (neg, v) in nested { add(neg ^ negative, v); }
                }
                other => add(negative, other),
            }
        }
        if terms_in_order.len() == 1 {
            let (negative, expr) = terms_in_order.pop().unwrap();
            if negative {
                return match expr {
                    Self::Literal(n, u) => Self::Literal(-n, u),
                    term => Self::Sum(vec![(true, term)]),
                };
            }
            return expr;
        }
        Self::Sum(terms_in_order)
    }

    fn reduce_dimensions(mut value: f64, factors: &[(bool, Expr)]) -> Option<Self> {
        let mut units = BTreeMap::new();
        for (inv, factor) in factors {
            let Self::Literal(n, u) = factor else { return None };
            if *inv { value /= n; } else { value *= n; }
            *units.entry(u.as_str()).or_insert(0i32) += if *inv { -1 } else { 1 };
        }
        units.retain(|_, count| *count != 0);
        let unit = match units.len() {
            0 => "",
            1 if units.values().next() == Some(&1) => units.keys().next()?,
            _ => return None,
        };
        Some(Self::Literal(value, unit.into()))
    }

    fn css(&self, nested: bool) -> String {
        match self {
            Self::Channel(name) => name.clone(),
            Self::SiblingIndex => "sibling-index()".into(),
            Self::SiblingCount => "sibling-count()".into(),
            Self::Size => "size".into(),
            Self::None => "none".into(),
            Self::Literal(n, u) => {
                let number = numeric_text(*n);
                if !n.is_finite() && !u.is_empty() { format!("{number} * 1{u}") } else { format!("{number}{u}") }
            }
            Self::Call(f, args) => {
                let mut parts: Vec<_> = args.iter().map(|v| v.css(false)).collect();
                if let Function::Round(strategy) = f {
                    if *strategy != "nearest" { parts.insert(0, strategy.to_string()); }
                }
                format!("{}({})", f.name(), parts.join(", "))
            }
            Self::Sum(terms) | Self::Product(terms) => {
                let sum = matches!(self, Self::Sum(_));
                let mut out = String::new();
                let mut sorted: Vec<_> = terms.iter().collect();
                sorted.sort_by_key(|(inverse, expr)| match expr {
                    Self::Literal(_, unit) if sum || !inverse => (false, unit.as_str()),
                    _ => (true, ""),
                });
                for (i, (negative, v)) in sorted.into_iter().enumerate() {
                    let text = v.css(true);
                    if i == 0 {
                        if *negative { out.push_str(if sum && matches!(v, Self::Literal(_, _)) { "-" } else if sum { "-1 * " } else { "1 / " }); }
                        out.push_str(&text);
                        continue;
                    }
                    if sum {
                        let sign = text.starts_with('-') && matches!(v, Self::Literal(_, _));
                        out.push_str(if sign ^ negative { " - " } else { " + " });
                        out.push_str(if sign { &text[1..] } else { &text });
                    } else {
                        out.push_str(if *negative { " / " } else { " * " });
                        out.push_str(&text);
                    }
                }
                if nested { format!("({out})") } else { out }
            }
        }
    }
}

pub(super) fn length(value: &str, context: &super::LengthContext) -> Option<f32> {
    resolved_length(value, context, None)
}

fn resolved_length(value: &str, context: &super::LengthContext, line: Option<(f32, f32)>) -> Option<f32> {
    let expr = parser::parse(value, true)?;
    let ty = expr.ty(Some(Base::Length))?;
    if ty != Type::of(Some(Base::Length)) { return None; }
    match expr.simplify(Context { lengths: Some(context), resolve_percent: true, line: line.map(|v| v.0), root_line: line.map(|v| v.1), ..Default::default() }) {
        Expr::Literal(n, unit) if unit == "px" => Some(clamp_numeric(n, f64::from(f32::MAX)) as f32),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Grammar { LengthPercent, Length, AnglePercent, Angle, Time, Number, Integer, Percent, NonnegativePercent, NumberPercent, NumberLength, NumberLengthPercent, Resolution }

fn nonnegative_property(name: &str) -> bool {
    matches!(name, "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height" |
        "inline-size" | "block-size" | "min-inline-size" | "min-block-size" | "max-inline-size" | "max-block-size" |
        "flex-basis" | "flex-grow" | "flex-shrink" | "column-width" | "column-height" | "column-rule-width" |
        "perspective" | "line-height" | "outline-width" | "gap" | "row-gap" | "column-gap" | "padding" |
        "font-size" | "font-size-adjust" | "font-stretch" | "font-width" | "tab-size" | "animation-duration" |
        "transition-duration" | "animation-iteration-count" | "stroke-width" | "r" | "rx" | "ry") ||
        name.starts_with("padding-") || name.starts_with("scroll-padding-") || name.starts_with("border-") && name.ends_with("-width")
}

pub(super) fn allows_numeric_literal(name: &str, value: &str) -> bool {
    !value.starts_with('-') || !nonnegative_property(name) || parser::numeric_literal(value).is_none_or(|(n, _)| n >= 0.)
}

impl Grammar {
    fn property(name: &str) -> Option<Self> {
        Some(match name {
            "width" | "height" | "min-width" | "max-width" | "min-height" | "max-height" |
            "inline-size" | "block-size" | "min-inline-size" | "min-block-size" | "max-inline-size" |
            "max-block-size" | "flex-basis" | "top" | "right" | "bottom" | "left" | "inset" |
            "margin" | "padding" | "row-gap" | "column-gap" | "gap" | "font-size" | "text-indent" |
            "baseline-shift" | "letter-spacing" | "word-spacing" | "vertical-align" | "translate" | "background-position" | "object-position" |
            "offset-distance" | "stroke-width" | "stroke-dashoffset" | "cx" | "cy" | "x" | "y" | "r" | "rx" | "ry" => Self::LengthPercent,
            _ if name.starts_with("margin-") || name.starts_with("padding-") || name.starts_with("inset-") => Self::LengthPercent,
            _ if name.starts_with("border-") && name.ends_with("-width") => Self::Length,
            "scroll-margin-top" | "scroll-margin-right" | "scroll-margin-bottom" | "scroll-margin-left" => Self::Length,
            "scroll-padding-top" | "scroll-padding-right" | "scroll-padding-bottom" | "scroll-padding-left" => Self::LengthPercent,
            "border-width" | "outline-width" | "outline-offset" | "overflow-clip-margin" |
            "perspective" | "column-width" | "column-height" | "column-rule-width" => Self::Length,
            "rotate" | "offset-rotate" => Self::Angle,
            "animation-delay" | "animation-duration" | "transition-delay" | "transition-duration" => Self::Time,
            "order" | "z-index" | "column-count" | "orphans" | "widows" => Self::Integer,
            "animation-iteration-count" | "flex-grow" | "flex-shrink" | "font-weight" => Self::Number,
            "opacity" | "scale" | "stop-opacity" | "flood-opacity" | "fill-opacity" | "stroke-opacity" | "zoom" => Self::NumberPercent,
            "font-stretch" | "font-width" => Self::NonnegativePercent,
            "tab-size" => Self::NumberLength,
            "line-height" => Self::NumberLengthPercent,
            "image-resolution" => Self::Resolution,
            _ => return None,
        })
    }

    fn hint(self) -> Option<Base> {
        match self {
            Self::LengthPercent | Self::NumberLengthPercent => Some(Base::Length),
            Self::AnglePercent => Some(Base::Angle),
            _ => None,
        }
    }

    fn accepts(self, expr: &Expr) -> bool {
        let hint = self.hint();
        let Some(ty) = expr.ty(hint) else { return false };
        let dimension = |base| ty == Type::of(Some(base));
        match self {
            Self::Length | Self::LengthPercent => dimension(Base::Length),
            Self::Percent | Self::NonnegativePercent => dimension(Base::Percent),
            Self::Angle | Self::AnglePercent => dimension(Base::Angle), Self::Time => dimension(Base::Time),
            Self::Number | Self::Integer => ty == Type::default(),
            Self::NumberPercent => ty == Type::default() || dimension(Base::Percent),
            Self::NumberLength | Self::NumberLengthPercent => ty == Type::default() || dimension(Base::Length),
            Self::Resolution => dimension(Base::Resolution),
        }
    }

    fn text(self, expr: Expr, specified: bool, context: Context) -> Option<String> {
        self.ranged_text(expr, specified, context, false)
    }

    fn ranged_text(self, expr: Expr, specified: bool, context: Context, nonnegative: bool) -> Option<String> {
        if !self.accepts(&expr) { return None; }
        if context.checking {
            let ty = expr.ty(self.hint())?;
            let unit = [("", None), ("px", Some(Base::Length)), ("%", Some(Base::Percent)), ("deg", Some(Base::Angle)),
                ("s", Some(Base::Time)), ("dppx", Some(Base::Resolution))].into_iter().find(|(_, b)| Type::of(*b) == ty)?.0;
            return Some(format!("1{unit}"));
        }
        let expr = expr.simplify(Context { absolute: !specified, ..context });
        if !specified {
            if let Expr::Literal(n, unit) = &expr {
                let n = clamp_numeric(*n, match unit.as_str() { "deg" => position::MAX_DEGREES, "%" => f64::MAX, _ => f64::from(f32::MAX) });
                let n = if nonnegative || matches!(self, Self::NonnegativePercent) { n.max(0.) } else { n };
                if matches!(self, Self::Integer) { return Some(((n + 0.5).floor() as i32).to_string()); }
                return Some(Expr::Literal(n, unit.clone()).css(false));
            }
        }
        let css = expr.css(false);
        if matches!(expr, Expr::Call(_, _) | Expr::SiblingCount | Expr::SiblingIndex) { Some(css) } else { Some(format!("calc({css})")) }
    }
}

pub(super) fn positive_integer_component(p: &mut cssparser::Parser, lengths: Option<&super::LengthContext>) -> Option<String> {
    if let Ok(number) = p.try_parse(|p| p.expect_integer()) {
        return (number > 0).then(|| number.to_string());
    }
    let state = p.state();
    if !matches!(p.next(), Ok(cssparser::Token::Function(_))) { return None; }
    p.reset(&state);
    let expr = parser::atom(p, 0, parser::Mode::Calculation)?;
    let css = Grammar::Integer.text(expr, lengths.is_none(), Context { lengths, ..Default::default() })?;
    if lengths.is_some() {
        if let Ok(number) = css.parse::<i32>() { return Some(number.max(1).to_string()); }
    }
    Some(css)
}

pub(super) fn grid_integer(p: &mut cssparser::Parser, specified: bool, context: Context) -> Option<String> {
    let state = p.state();
    p.expect_function().ok()?;
    p.reset(&state);
    Grammar::Integer.text(parser::atom(p, 0, parser::Mode::Calculation)?, specified, context)
}

pub(super) fn contains_function(value: &str) -> bool {
    value.split_inclusive('(').filter_map(|s| s.strip_suffix('(')).any(|part| {
        let name = part.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')).next().unwrap_or("");
        is_math(name) || name.bytes().any(|b| b.is_ascii_uppercase()) && is_math(&name.to_ascii_lowercase())
    })
}

fn is_math(name: &str) -> bool {
    matches!(name, "calc" | "sibling-index" | "sibling-count") || Function::parse(name).is_some()
}

fn nested_grammar(name: &str) -> Option<Grammar> {
    Some(match name {
        "rotate" | "rotatex" | "rotatey" | "rotatez" | "skew" | "skewx" | "skewy" => Grammar::Angle,
        "scale" | "scalex" | "scaley" | "scalez" | "scale3d" => Grammar::NumberPercent,
        "translate" | "translatex" | "translatey" => Grammar::LengthPercent,
        "translatez" | "perspective" => Grammar::Length,
        "matrix" | "matrix3d" => Grammar::Number,
        "image-set" | "-webkit-image-set" => Grammar::Resolution,
        _ => return None,
    })
}

fn components(p: &mut cssparser::Parser, grammar: Option<Grammar>, specified: bool, context: Context, depth: usize) -> Option<String> {
    use cssparser::Token;
    if depth >= super::MAX_CSS_MATH_NESTING { return None; }
    let relative_lengths = context.line.is_some() || context.container_size.is_some();
    let mut out = String::new();
    loop {
        let state = p.state();
        let Ok(token) = p.next_including_whitespace_and_comments().cloned() else { break };
        if relative_lengths {
            if let Token::Dimension { unit, .. } = &token {
                if (context.line.is_some() && (unit.eq_ignore_ascii_case("lh") || unit.eq_ignore_ascii_case("rlh")))
                    || (context.container_size.is_some() && unit.as_bytes().get(..2).is_some_and(|p| p.eq_ignore_ascii_case(b"cq"))) {
                    let (value, unit) = parser::numeric_token(&token, p.slice_from(state.position()))?;
                    out.push_str(&Expr::literal(value, &unit)?.simplify(context).css(false));
                    continue;
                }
            }
        }
        let nested = if let Token::Function(name) = &token {
            let name = name.to_ascii_lowercase();
            if let Some(grammar) = grammar.filter(|_| is_math(&name)) {
                p.reset(&state);
                let expr = parser::atom(p, depth, parser::Mode::Calculation)?;
                out.push_str(&grammar.text(expr, specified, context)?);
                continue;
            }
            if grammar.is_none() && context.siblings.is_some() && is_math(&name) {
                p.reset(&state);
                let expr = parser::atom(p, depth, parser::Mode::Calculation)?;
                let raw = p.slice_from(state.position());
                if raw.to_ascii_lowercase().contains("sibling-") {
                    let value = expr.simplify(context);
                    let css = value.css(false);
                    if matches!(value, Expr::Literal(_, _)) { out.push_str(&css); }
                    else { out.push_str(&format!("calc({css})")); }
                } else { out.push_str(raw); }
                continue;
            }
            let nested = nested_grammar(&name);
            (nested.is_some() || context.siblings.is_some() || relative_lengths).then_some((nested, ')'))
        } else if relative_lengths {
            match token {
                Token::ParenthesisBlock => Some((grammar, ')')),
                Token::SquareBracketBlock => Some((None, ']')),
                Token::CurlyBracketBlock => Some((None, '}')),
                _ => None,
            }
        } else { None };
        if let Some((grammar, close)) = nested {
            out.push_str(p.slice_from(state.position()));
            let args = p.parse_nested_block(|q| {
                components(q, grammar, specified, context, depth+1).ok_or_else(|| q.new_custom_error::<(), ()>(()))
            }).ok()?;
            out.push_str(&args);
            out.push(close);
            continue;
        }
        if matches!(token, Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) {
            p.parse_nested_block(|q| {
                while q.next_including_whitespace_and_comments().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
        }
        out.push_str(p.slice_from(state.position()));
    }
    Some(out)
}

pub(super) fn declaration(name: &str, value: &str, specified: bool) -> Option<Result<String, ()>> {
    declaration_in(name, value, specified, Context::default())
}

fn transform_component(text: &str, grammar: Grammar, specified: bool, context: Context) -> Option<String> {
    let value = Calculation::parse(text, grammar)?;
    if !text.contains('(') { return Some(text.to_owned()); }
    grammar.text(value.value, specified, context)
}

fn individual_transform(name: &str, text: &str, specified: bool, context: Context) -> Option<String> {
    if name == "scale" {
        let parts = super::split_ws_paren(text);
        if !(1..=3).contains(&parts.len()) { return None; }
        return parts.into_iter().map(|part| transform_component(part, Grammar::NumberPercent, specified, context))
            .collect::<Option<Vec<_>>>().map(|parts| parts.join(" "));
    }
    let (axis, angle) = super::rotation::parts(text, |v| Calculation::parse(v, Grammar::Angle).is_some())?;
    let angle = transform_component(angle, Grammar::Angle, specified, context)?;
    match axis {
        super::rotation::Axis::Named(axis) => Some(super::rotation::axis_angle_css(axis, &angle)),
        super::rotation::Axis::Vector(parts) => {
            let [x, y, z] = parts.map(|p| transform_component(p, Grammar::Number, specified, context));
            let (x, y, z) = (x?, y?, z?);
            if let (Ok(x), Ok(y), Ok(z)) = (x.parse(), y.parse(), z.parse()) {
                return Some(super::rotation::axis_angle_css([x, y, z], &angle));
            }
            Some(format!("{x} {y} {z} {angle}"))
        }
    }
}

fn declaration_in(name: &str, value: &str, specified: bool, context: Context) -> Option<Result<String, ()>> {
    if !value.contains('(') || value.contains("--") || value.contains("env(") || value.contains("attr(") { return None; }
    if intrinsic::is_function(value) {
        let size = intrinsic::parse(name, value);
        return Some(size.map(|s| if context.checking { "1px".into() } else { s.css(context) }).ok_or(()));
    }
    if matches!(name, "grid-area" | "grid-row" | "grid-column" | "grid-row-start" | "grid-row-end" | "grid-column-start" | "grid-column-end") {
        return Some(super::cssom::grid_declaration_in(name, value, specified, context).ok_or(()));
    }
    if matches!(name, "transition" | "transition-timing-function" | "animation" | "animation-timing-function") && contains_function(value) {
        return Some(timing_declaration(value, context, specified).ok_or(()));
    }
    let grammar = Grammar::property(name);
    if grammar.is_none() && !matches!(name, "transform" | "background-image" | "mask-image") { return None; }
    if !contains_function(value) { return None; }
    if !super::css_math_nesting_is_safe(value) { return Some(Err(())); }
    if matches!(name, "scale" | "rotate") { return Some(individual_transform(name, value, specified, context).ok_or(())); }
    if let Some(g) = grammar {
        let single = !matches!(name, "margin" | "padding" | "inset" | "gap" | "scale" | "rotate" | "translate" |
            "background-position" | "object-position" | "offset-rotate" | "border-width" | "overflow-clip-margin" | "margin-inline" | "margin-block" |
            "padding-inline" | "padding-block" | "inset-inline" | "inset-block" | "animation-duration" |
            "animation-delay" | "animation-iteration-count" | "transition-duration" | "transition-delay");
        if single && value.split_once('(').is_some_and(|(name,_)| is_math(&name.trim().to_ascii_lowercase())) {
            let css = parser::parse(value, false).and_then(|expr| g.ranged_text(expr, specified, context, nonnegative_property(name))).map(|css| {
                if !specified && !context.checking && name == "font-weight" {
                    if let Ok(n) = css.parse::<f32>() { return n.clamp(1., 1000.).to_string(); }
                }
                css
            });
            return Some(css.ok_or(()));
        }
    }
    let mut input = cssparser::ParserInput::new(value);
    Some(components(&mut cssparser::Parser::new(&mut input), grammar, specified, context, 0).ok_or(()))
}

pub(super) fn support_value(name: &str, value: &str) -> Option<Result<String, ()>> {
    declaration_in(name, value, false, Context { checking: true, ..Default::default() })
}

pub(super) fn resolve_line_units(text: &str, line: f32, root_line: f32) -> Option<String> {
    let mut input = cssparser::ParserInput::new(text);
    components(&mut cssparser::Parser::new(&mut input), None, false,
        Context { line: Some(line), root_line: Some(root_line), ..Default::default() }, 0)
}

pub(super) fn resolve_container_units(text: &str, [w, h, i, b]: [f32; 4]) -> Option<String> {
    let mut input = cssparser::ParserInput::new(text);
    components(&mut cssparser::Parser::new(&mut input), None, false,
        Context { container_size: Some([w, h]), container_logical: Some([i, b]), ..Default::default() }, 0)
}

pub(super) fn image_with_siblings(value: &str, siblings: (usize, usize)) -> Option<String> {
    let mut input = cssparser::ParserInput::new(value);
    components(&mut cssparser::Parser::new(&mut input), None, false,
        Context { siblings: Some(siblings), ..Default::default() }, 0)
}

pub(super) fn computed_scalar(name: &str, value: &str) -> Option<Result<String, ()>> {
    if !value.contains('(') { return None; }
    if matches!(name, "background-image" | "mask-image" | "border-image-source") {
        if !value.contains("sibling-") { return None; }
        let sample = image_with_siblings(value, (1, 1))?;
        if sample == value { return None; }
        return Some(super::image_values::images(&sample, None).map(|_| value.to_owned()).ok_or(()));
    }
    if name != "text-indent" && !value.contains("sibling-") {
        if let Some(grammar @ (Grammar::Length | Grammar::LengthPercent | Grammar::NumberLengthPercent)) = Grammar::property(name) {
            if nonnegative_property(name) && contains_function(value) {
                let expr = parser::parse(value, false)?;
                if grammar.accepts(&expr) {
                    if let Expr::Literal(n, unit) = expr.simplify(Context::default()) {
                        if n < 0. { return Some(Ok(Expr::Literal(0., unit).css(false))); }
                    }
                }
            }
            return None;
        }
    }
    declaration(name, value, false)
}

fn scalar_double(value: &str, base: Option<Base>) -> Option<f64> {
    let expr = parser::parse(value, false)?;
    if expr.ty(None)? != Type::of(base) { return None; }
    match expr.simplify(Context { absolute: true, ..Default::default() }) {
        Expr::Literal(n, _) => Some(clamp_numeric(n, if base == Some(Base::Angle) { position::MAX_DEGREES } else { f64::from(f32::MAX) })),
        _ => None,
    }
}

fn scalar(value: &str, base: Option<Base>) -> Option<f32> {
    scalar_double(value, base).map(|number| number as f32)
}

pub(super) fn transform_degrees(text: &str) -> Option<f64> {
    if text.parse::<f64>() == Ok(0.) { return Some(0.); }
    scalar_double(text, Some(Base::Angle))
}

pub(super) fn resolution(name: &str, args: &mut cssparser::Parser) -> Option<(f32, String)> {
    let expr = parser::call(args, &name.to_ascii_lowercase(), 1, parser::Mode::Calculation)?;
    if !Grammar::Resolution.accepts(&expr) { return None; }
    let value = expr.simplify(Context::default());
    let Expr::Literal(scale, _) = &value else { return None };
    Some((scale.max(0.).min(f32::MAX as f64) as f32, format!("calc({})", value.css(false))))
}

pub(crate) fn query_numeric(text: &str, font: f32, root: f32, viewport: (f32, f32), line: (f32, f32)) -> Option<(String, f64)> {
    let parsed = parser::parse(text, false)?;
    parsed.ty(None)?;
    let context = super::LengthContext { em_px: font, rem_px: root, ch_px: font * 0.5,
        vw: viewport.0 / 100.0, vh: viewport.1 / 100.0, percent_base: 0.0 };
    match parsed.simplify(Context { lengths: Some(&context), line: Some(line.0), root_line: Some(line.1), ..Default::default() }) {
        Expr::Literal(value, unit) => Some((unit, value)), _ => None,
    }
}

pub(super) fn absolute_number(value: &str) -> Option<f64> {
    Calculation::parse(value, Grammar::Number)?.absolute()
}

pub(crate) fn timing_function(text: &str) -> Option<obscura_dom::easing::TimingFunction<'_>> {
    obscura_dom::easing::TimingFunction::parse(text, &|v| {
        let argument = Calculation::parse(v, Grammar::NumberPercent)?;
        Some((argument.absolute().map(|n| n as f32), argument.is_percentage()))
    })
}

pub(crate) fn easing_argument_css(text: &str) -> Option<String> {
    Calculation::parse(text, Grammar::NumberPercent)?.css(None)
}

fn timing_declaration(text: &str, context: Context, specified: bool) -> Option<String> {
    use cssparser::Token;
    let mut input = cssparser::ParserInput::new(text);
    let mut p = cssparser::Parser::new(&mut input);
    let mut css = String::new();
    loop {
        let start = p.position();
        let Ok(token) = p.next_including_whitespace_and_comments().cloned() else { break };
        let easing = matches!(&token, Token::Function(n) if ["steps", "cubic-bezier", "linear"].iter().any(|s| n.eq_ignore_ascii_case(s)));
        if matches!(token, Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) {
            p.parse_nested_block(|q| {
                while q.next().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
        }
        let source = p.slice_from(start);
        if !easing || !contains_function(source) { css.push_str(source); continue; }
        let function = timing_function(source)?;
        if specified {
            css.push_str(&function.specified(crate::color::number, easing_argument_css)?);
        } else if let Some(curve) = function.curve(|v| {
            let value = Calculation::parse(v, Grammar::Number)?;
            match value.value.simplify(context) {
                Expr::Literal(n, unit) if unit.is_empty() => Some(n as f32),
                _ => None,
            }
        }) {
            css.push_str(&crate::css::easing::css(&curve, source, false));
        } else {
            css.push_str(source);
        }
    }
    Some(css)
}

pub(super) fn number_percentage(value: &str) -> Option<f32> {
    scalar(value, None).or_else(|| scalar(value, Some(Base::Percent)).map(|v| v / 100.0))
}

pub(super) fn number(value: &str) -> Option<f32> { scalar(value, None) }
pub(super) fn seconds(value: &str) -> Option<f32> { scalar(value, Some(Base::Time)) }
pub(super) fn degrees(value: &str) -> Option<f32> { scalar(value, Some(Base::Angle)) }

pub(crate) fn resolve_pending(style: &mut crate::LayoutStyle, tree: &obscura_dom::tree::DomTree,
    id: obscura_dom::tree::NodeId, positions: &mut std::collections::HashMap<obscura_dom::tree::NodeId, (usize, usize)>, em: f32, root: f32, vw: f32, vh: f32) {
    let Some(pending) = style.pending_math.take() else { return };
    let lengths = super::LengthContext { em_px: em, rem_px: root, ch_px: em * 0.5, vw, vh, percent_base: 0. };
    let siblings = if pending.values().any(|v| v.contains("sibling-")) {
        style.uses_sibling_math = true;
        if !positions.contains_key(&id) {
            if let Some(parent) = tree.with_node(id, |node| node.parent).flatten() {
                let mut children = tree.children(parent);
                children.retain(|c| tree.with_node(*c, |node| node.is_element()) == Some(true));
                let count = children.len();
                positions.extend(children.into_iter().enumerate().map(|(i, child)| (child, (i + 1, count))));
            }
        }
        Some(positions.get(&id).copied().unwrap_or((1, 1)))
    } else { None };
    let context = Context { lengths: Some(&lengths), siblings, ..Default::default() };
    for (name, css) in pending.iter() {
        if let Some(pair) = siblings.filter(|_| matches!(name.as_str(), "background-image" | "mask-image" | "border-image-source")) {
            if let Some(value) = image_with_siblings(css, pair) {
                super::apply_resolved_value(style, name, &value);
            }
        } else if let Some(Ok(value)) = declaration_in(name, css, false, context) {
            super::apply_resolved_value(style, name, &value);
        }
    }
}

pub(crate) fn line_relative_length(value: &str, [em, rem, ch]: [f32; 3], viewport: (f32, f32),
    percent_base: f32, line: (f32, f32)) -> Option<f32> {
    let lengths = super::LengthContext { em_px: em, rem_px: rem, ch_px: ch,
        vw: viewport.0 / 100., vh: viewport.1 / 100., percent_base };
    resolved_length(value, &lengths, Some(line))
}
