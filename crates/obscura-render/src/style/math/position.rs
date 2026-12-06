use super::{parser, Base, Context, Expr, Type};
use crate::style::{gradient, LengthContext};

// Blink limits degrees to the largest precisely representable multiple of 360 with a near-zero sine in radians.
pub(super) const MAX_DEGREES: f64 = 2_867_080_569_122_160.;

fn typed(text: &str, base: Base) -> Option<Expr> {
    let expr = parser::parse(text, false)?;
    (expr.ty(Some(base))? == Type::of(Some(base))).then_some(expr)
}

fn calculation_css(expr: &Expr, computed: bool) -> String {
    let text = expr.css(false);
    match expr {
        Expr::Call(..) | Expr::SiblingIndex | Expr::SiblingCount => text,
        Expr::Literal(..) if computed => text,
        _ => format!("calc({text})"),
    }
}

pub(in crate::style) struct AnglePercentage(Expr);

pub(in crate::style) fn angle_percentage(text: &str) -> Option<AnglePercentage> {
    Some(AnglePercentage(
        typed(text, Base::Angle)?.simplify(Context::default()),
    ))
}

impl AnglePercentage {
    fn computed(self) -> Option<(f64, &'static str)> {
        let (value, unit, maximum) = match self.0 {
            Expr::Literal(value, unit) if unit == "deg" => (value, "deg", MAX_DEGREES),
            Expr::Literal(value, unit) if unit == "%" => (value, "%", f64::MAX),
            expr => {
                let Expr::Literal(n, unit) = expr.simplify(Context {
                    angle_percent: true,
                    ..Default::default()
                }) else {
                    return None;
                };
                if unit != "deg" {
                    return None;
                }
                return Some((f64::from(n as f32), "deg"));
            }
        };
        Some((super::clamp_numeric(value, maximum), unit))
    }

    pub(in crate::style) fn fraction(self) -> Option<f32> {
        let (n, unit) = self.computed()?;
        Some(super::clamp_numeric(
            n / if unit == "%" { 100. } else { 360. },
            f64::from(f32::MAX),
        ) as f32)
    }

    pub(in crate::style) fn css(self, computed: bool) -> Option<String> {
        if !computed {
            return Some(calculation_css(&self.0, false));
        }
        let (n, unit) = self.computed()?;
        Some(Expr::Literal(n, unit.into()).css(false))
    }
}

fn length_context(c: gradient::Context<'_>, expr: &Expr) -> LengthContext {
    let ch = if expr.uses_unit("ch") {
        c.zero_advance.map(|measure| measure())
    } else {
        None
    };
    LengthContext {
        em_px: c.font,
        rem_px: c.root,
        ch_px: ch.unwrap_or(c.font * 0.5),
        vw: c.viewport.0 / 100.,
        vh: c.viewport.1 / 100.,
        percent_base: 0.,
    }
}

pub(in crate::style) fn angle_css(text: &str, percent: bool, computed: bool) -> Option<String> {
    if !text.contains('(') {
        let (n, unit) = parser::numeric_literal(text)?;
        if unit.is_empty() && n == 0. {
            return Some("0deg".into());
        }
        let base = super::unit_info(&unit)?.0?;
        if base != Base::Angle && !(percent && base == Base::Percent) {
            return None;
        }
        if !computed {
            return Some(format!("{}{unit}", super::numeric_text(n)));
        }
    }
    let expr = parser::parse(text, false)?;
    let hint = percent.then_some(Base::Angle);
    if expr.ty(hint)? != Type::of(Some(Base::Angle)) {
        return None;
    }
    AnglePercentage(expr.simplify(Context::default())).css(computed)
}

pub(in crate::style) fn length_percentage_css(
    text: &str,
    context: Option<gradient::Context>,
) -> Option<String> {
    if !text.contains('(') {
        let (n, unit) = parser::numeric_literal(text)?;
        if unit.is_empty() && n == 0. {
            return Some("0px".into());
        }
        if !matches!(
            super::unit_info(&unit)?.0,
            Some(Base::Length | Base::Percent)
        ) {
            return None;
        }
        if context.is_none() {
            return Some(format!("{}{unit}", super::numeric_text(n)));
        }
    }
    let expr = typed(text, Base::Length)?;
    let lengths = context.map(|c| length_context(c, &expr));
    let line = context.filter(|_| expr.uses_unit("lh")).map(|c| (c.line)());
    let expr = expr.simplify(Context {
        lengths: lengths.as_ref(),
        line,
        ..Default::default()
    });
    if context.is_some() {
        if let Some((px, percent)) = linear_components(&expr) {
            return Some(pixel_percentage_css(px, percent, true));
        }
    }
    Some(calculation_css(&expr, context.is_some()))
}

pub(crate) fn font_relative_coordinate(value: &str, local: [f32; 3], root: [f32; 3]) -> Option<String> {
    let expr = typed(value, Base::Length)?.simplify(Context {
        glyphs: Some([[local[0], local[1]], [root[0], root[1]]]),
        line: Some(local[2]), root_line: Some(root[2]), ..Default::default()
    });
    Some(calculation_css(&expr, true))
}

fn linear_components(expr: &Expr) -> Option<(Option<f32>, Option<f32>)> {
    let (mut px, mut pct) = (None, None);
    let mut collect = |negative, term: &Expr| {
        let Expr::Literal(n, unit) = term else {
            return None;
        };
        let n = if negative { -*n } else { *n };
        let slot = match unit.as_str() {
            "px" => &mut px,
            "%" => &mut pct,
            _ => return None,
        };
        *slot = Some(super::clamp_numeric(n, f64::from(f32::MAX)) as f32);
        Some(())
    };
    match expr {
        Expr::Sum(terms) => {
            for (negative, term) in terms {
                collect(*negative, term)?;
            }
        }
        term => collect(false, term)?,
    }
    Some((px, pct))
}

pub(crate) fn pixel_percentage(value: &str) -> Option<(Option<f32>, Option<f32>)> {
    linear_components(&typed(value, Base::Length)?.simplify(Context::default()))
}

pub(crate) fn pixel_percentage_css(
    px: Option<f32>,
    percent: Option<f32>,
    computed: bool,
) -> String {
    let length = px.map(|v| Expr::Literal(f64::from(v), "px".into()));
    let percent = percent.map(|v| Expr::Literal(f64::from(v), "%".into()));
    let terms = match (length, percent) {
        (Some(_), Some(p)) if computed && px == Some(0.) => p,
        (Some(l), Some(p)) => Expr::Sum(vec![(false, p), (false, l)]),
        (Some(l), None) => l,
        (_, Some(p)) => p,
        _ => return String::new(),
    };
    calculation_css(&terms, computed)
}
