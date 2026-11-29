use super::{Base, Expr, Type};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Function {
    Min, Max, Clamp, Round(&'static str), Mod, Rem, Sin, Cos, Tan, Asin, Acos, Atan,
    Atan2, Pow, Sqrt, Hypot, Log, Exp, Abs, Sign, Progress,
}

impl Function {
    pub(super) fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "min" => Self::Min, "max" => Self::Max, "clamp" => Self::Clamp,
            "round" => Self::Round("nearest"), "mod" => Self::Mod, "rem" => Self::Rem,
            "sin" => Self::Sin, "cos" => Self::Cos, "tan" => Self::Tan,
            "asin" => Self::Asin, "acos" => Self::Acos, "atan" => Self::Atan, "atan2" => Self::Atan2,
            "pow" => Self::Pow, "sqrt" => Self::Sqrt, "hypot" => Self::Hypot, "log" => Self::Log,
            "exp" => Self::Exp, "abs" => Self::Abs, "sign" => Self::Sign, "progress" => Self::Progress,
            _ => return None,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Min => "min", Self::Max => "max", Self::Clamp => "clamp", Self::Round(_) => "round",
            Self::Mod => "mod", Self::Rem => "rem", Self::Sin => "sin", Self::Cos => "cos", Self::Tan => "tan",
            Self::Asin => "asin", Self::Acos => "acos", Self::Atan => "atan", Self::Atan2 => "atan2",
            Self::Pow => "pow", Self::Sqrt => "sqrt", Self::Hypot => "hypot", Self::Log => "log",
            Self::Exp => "exp", Self::Abs => "abs", Self::Sign => "sign", Self::Progress => "progress",
        }
    }

    pub(super) fn ty(self, args: &[Expr], hint: Option<Base>) -> Option<Type> {
        use Function::*;
        let arity = match self {
            Min | Max | Hypot => 1..=usize::MAX,
            Clamp | Progress => 3..=3,
            Round(_) | Log => 1..=2,
            Mod | Rem | Pow | Atan2 => 2..=2,
            _ => 1..=1,
        };
        if !arity.contains(&args.len()) { return None; }
        let primary = usize::from(self == Clamp);
        let ty = args[primary].ty(hint)?;
        if matches!(self, Min | Max) && args.len() == 1 { return Some(ty); }
        let numeric = ty.is_numeric_value();
        if !numeric && self != Atan2 { return None; }
        for (i, arg) in args.iter().enumerate() {
            if i == primary { continue; }
            if self == Clamp && i != 1 && matches!(arg, Expr::None) { continue; }
            let other = arg.ty(hint)?;
            if other != ty && (numeric || other.is_numeric_value()) { return None; }
        }
        if self == Progress && args[1..].iter().any(|arg| percentage_mix(arg) != percentage_mix(&args[0])) {
            return None;
        }
        let number = Type::default();
        let angle = Type::of(Some(Base::Angle));
        match self {
            Sin | Cos | Tan => (ty == number || ty == angle).then_some(number),
            Asin | Acos | Atan => (ty == number).then_some(angle),
            Atan2 => Some(angle),
            Pow | Sqrt | Log | Exp => (ty == number).then_some(number),
            Round(_) if args.len() == 1 => (ty == number).then_some(number),
            Sign | Progress => Some(number),
            _ => Some(ty),
        }
    }

    pub(super) fn fold(self, args: &[Expr], percentage_is_numeric: bool, computed: bool) -> Option<Expr> {
        use Function::*;
        if computed && self == Atan2 && !args.iter().all(|arg| matches!(arg, Expr::Literal(..))) {
            let [y, x] = [canonical_magnitude(&args[0])?, canonical_magnitude(&args[1])?];
            return Some(Expr::Literal(y.atan2(x).to_degrees(), "deg".into()));
        }
        let mut unit = None;
        let mut values = Vec::with_capacity(args.len());
        for (i, arg) in args.iter().enumerate() {
            if matches!(arg, Expr::None) && self == Clamp {
                values.push(if i == 0 { f64::NEG_INFINITY } else { f64::INFINITY });
                continue;
            }
            let Expr::Literal(n, u) = arg else { return None };
            if unit.get_or_insert(u.as_str()) != &u.as_str() { return None; }
            values.push(*n);
        }
        let unit = unit?;
        // progress() is a ratio of differences, so any unit its three arguments share cancels.
        if self != Progress && !(percentage_is_numeric && unit == "%") && !matches!(unit, "" | "px" | "s" | "deg" | "hz" | "dppx" | "fr") { return None; }
        let a = values[0];
        let b = values.get(1).copied().unwrap_or(1.);
        let radians = || if unit == "deg" { a.to_radians() } else { a };
        let n = match self {
            Min | Max | Clamp if values.iter().any(|n| n.is_nan()) => f64::NAN,
            Min => values.into_iter().reduce(f64::min)?,
            Max => values.into_iter().reduce(f64::max)?,
            Clamp => a.max(b.min(values[2])),
            Round(mode) => round(a, b.abs(), mode),
            Rem => a % b,
            Mod if b.is_infinite() && a.is_sign_negative() != b.is_sign_negative() => f64::NAN,
            Mod => {
                let r = a % b;
                if r == 0. { 0f64.copysign(b) } else if r.is_sign_negative() != b.is_sign_negative() { r + b } else { r }
            }
            Sin => radians().sin(), Cos => radians().cos(), Tan => radians().tan(),
            Asin => a.asin().to_degrees(), Acos => a.acos().to_degrees(), Atan => a.atan().to_degrees(),
            Atan2 => a.atan2(b).to_degrees(),
            Pow => a.powf(b), Sqrt => a.sqrt(), Exp => a.exp(),
            Hypot => values.into_iter().fold(0f64, f64::hypot),
            Log if values.len() == 1 => a.ln(),
            Log => a.log(b),
            Abs => a.abs(),
            Sign => if a == 0. { a } else { a.signum() },
            Progress => ((a - b) / (values[2] - b)).clamp(0., 1.),
        };
        let result_unit = match self {
            Asin | Acos | Atan | Atan2 => "deg",
            Sin | Cos | Tan | Sign | Progress => "",
            _ => unit,
        };
        Some(Expr::Literal(n, result_unit.into()))
    }
}

fn canonical_magnitude(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Literal(n, unit) if matches!(unit.as_str(), "" | "px" | "s" | "deg" | "hz" | "dppx" | "fr") => Some(*n),
        Expr::Product(terms) => terms.iter().try_fold(1., |product, (inverse, term)| {
            let n = canonical_magnitude(term)?;
            Some(if *inverse { product / n } else { product * n })
        }),
        _ => None,
    }
}

fn percentage_mix(expr: &Expr) -> (bool, bool) {
    let any = |terms: &mut dyn Iterator<Item = &Expr>| terms.fold((false, false), |(p, d), term| {
        let (q, e) = percentage_mix(term);
        (p || q, d || e)
    });
    if let Expr::Sum(terms) = expr { return any(&mut terms.iter().map(|(_, term)| term)); }
    if let Some(ty) = expr.ty(None) {
        let percent = ty.0[Base::Percent as usize] != 0;
        return (percent, ty.0.iter().enumerate().any(|(i, power)| *power != 0 && i != Base::Percent as usize));
    }
    match expr {
        Expr::Product(terms) => any(&mut terms.iter().map(|(_, term)| term)),
        Expr::Call(_, args) => any(&mut args.iter()),
        _ => (false, false),
    }
}

fn round(value: f64, step: f64, mode: &str) -> f64 {
    if step == 0. || value.is_nan() || step.is_nan() || value.is_infinite() && step.is_infinite() {
        return f64::NAN;
    }
    if value == 0. || value.is_infinite() { return value; }
    if step.is_infinite() {
        return match mode {
            "up" if value > 0. => step,
            "down" if value < 0. => -step,
            _ => 0f64.copysign(value),
        };
    }
    let quotient = value / step;
    let n = match mode {
        "up" => quotient.ceil(), "down" => quotient.floor(), "to-zero" => quotient.trunc(),
        _ if quotient - quotient.floor() < 0.5 => quotient.floor(),
        _ => quotient.ceil(),
    };
    n * step
}

#[cfg(test)]
mod tests {
    use super::super::{Calculation, Grammar};

    #[test]
    fn math_arguments_must_reduce_to_a_single_numeric_type() {
        for (name, arity) in [("progress", 3), ("min", 2), ("max", 2),
            ("clamp", 3), ("round", 2), ("mod", 2), ("rem", 2), ("hypot", 2), ("abs", 1), ("sign", 1)] {
            for (argument, divisor, valid) in [
                ("3px * 7px", "1px / 1px", false),
                ("2px / 3s", "1px * 1s", false),
                ("13px * 2s / 4s", "1px", true),
            ] {
                let args = vec![argument; arity].join(", ");
                let call = format!("{name}({args})");
                let value = match name {
                    "progress" | "sign" => call,
                    _ => format!("calc({call} / {divisor})"),
                };
                assert_eq!(Calculation::parse(&value, Grammar::Number).is_some(), valid, "{value}");
            }
        }
        for (args, valid) in [
            ("1px * 1px, 1px * 1px", true), ("1px * 1px, 1s * 1s", true),
            ("1px * 1px, 1px", false), ("1px, 1deg", false),
        ] {
            let value = format!("atan2({args})");
            assert_eq!(Calculation::parse(&value, Grammar::Angle).is_some(), valid, "{value}");
            assert_eq!(crate::style::supports_declaration("rotate", &value), valid, "{value}");
        }
        for (value, valid) in [
            ("calc(max(1px * 1px) / 1px)", true), ("calc(min(2px / 1s) * 1s)", true),
            ("calc(max(1px * 1px, 1px * 1px) / 1px)", false), ("calc(hypot(1px * 1px) / 1px)", false),
        ] {
            assert_eq!(Calculation::parse(value, Grammar::Length).is_some(), valid, "{value}");
        }
    }

    #[test]
    fn progress_arguments_share_one_percentage_category() {
        for (args, valid) in [
            ("20%, 0%, 100%", true), ("2px, 0px, 1em", true), ("20%, 1px, 1px", false), ("5px, 0px, 20%", false),
            ("10% + 1px, 0% + 0px, 20% + 2px", true), ("10% + 1px, 0px, 20% + 2px", false),
            ("sign(20%) * 1px, 0px, 2px", true), ("min(20%, 1px), 0px, 2px", false),
            ("10px, 0px, 20% / 1% * 1px", true), ("10px * 2, 0px, 1em", true),
        ] {
            let value = format!("calc(progress({args}) * 1px)");
            assert_eq!(Calculation::parse(&value, Grammar::LengthPercent).is_some(), valid, "{value}");
        }
        for args in ["10px / 1px, 0, 20", "20% / 1%, 0, 40", "5, 0px / 1px, 10", "1s / 1ms, 0, 2000"] {
            let value = format!("progress({args})");
            assert!(Calculation::parse(&value, Grammar::Number).is_some(), "{value}");
        }
    }

    #[test]
    fn atan2_of_intermediate_types_resolves_only_for_computed_values() {
        let value = "atan2(3px * 5px, 2px * 2px)";
        assert_eq!(super::super::declaration("rotate", value, true), Some(Ok(value.into())));
        let computed = super::super::declaration("rotate", value, false).unwrap().unwrap();
        let degrees: f64 = computed.strip_suffix("deg").unwrap().parse().unwrap();
        assert!((degrees - 15f64.atan2(4.).to_degrees()).abs() < 1e-3, "{computed}");
    }

    #[test]
    fn progress_with_one_shared_unit_simplifies_in_specified_values() {
        assert_eq!(super::super::declaration("width", "calc(progress(1vw, 0vw, 2vw) * 10px)", true), Some(Ok("calc(5px)".into())));
        assert_eq!(super::super::declaration("opacity", "progress(50%, 0%, 100%)", true), Some(Ok("calc(0.5)".into())));
    }
}
