use super::{parser, Base, Context, Expr, Type};
use crate::style::LengthContext;

fn visit(expr: &mut Expr, transform: &mut impl FnMut(&mut Expr)) {
    match expr {
        Expr::Sum(terms) | Expr::Product(terms) => {
            for (_, term) in terms { visit(term, transform); }
        }
        Expr::Call(_, args) => {
            for arg in args { visit(arg, transform); }
        }
        _ => {}
    }
    transform(expr);
}

fn channel(names: &[&str], name: &str) -> Option<Expr> {
    (name.eq_ignore_ascii_case("alpha") || names.iter().any(|key| name.eq_ignore_ascii_case(key)))
        .then(|| Expr::Channel(name.to_ascii_lowercase()))
}

pub(crate) fn color_channel(p: &mut cssparser::Parser, names: &[&str], origin: Option<&[f32; 4]>,
    lengths: crate::color::ColorLengths) -> Option<(String, f32)> {
    let operand = |name: &str| channel(names, name);
    let mode = origin.map_or(parser::Mode::Calculation, |_| parser::Mode::Channels(&operand));
    let mut expr = parser::atom(p, 0, mode)?;
    let ty = expr.ty(None)?;
    let percent = ty == Type::of(Some(Base::Percent));
    if !percent && ty != Type::default() && ty != Type::of(Some(Base::Angle)) && ty != Type::of(Some(Base::Length)) {
        return None;
    }
    visit(&mut expr, &mut |node| {
        if let Expr::Literal(number, unit) = node {
            if unit == "%" {
                *number /= 100.;
                unit.clear();
            }
        }
    });
    let cx = LengthContext { em_px: lengths.em, rem_px: lengths.rem, ch_px: lengths.ch,
        vw: lengths.viewport[0] / 100., vh: lengths.viewport[1] / 100., percent_base: 0. };
    let ctx = Context { lengths: Some(&cx), channels: origin.map(|values| (names, values)),
        container_size: Some(lengths.container), line: Some(lengths.line.0), root_line: Some(lengths.line.1), siblings: Some((lengths.siblings[0] as usize, lengths.siblings[1] as usize)),
        ..Default::default() };
    match expr.simplify(ctx) {
        Expr::Literal(n, _) if percent => Some(("%".into(), (n * 100.) as f32)),
        Expr::Literal(n, unit) => Some((unit, n as f32)),
        _ => None,
    }
}

pub(crate) fn unresolved_channel(p: &mut cssparser::Parser) -> bool {
    parser::atom(p, 0, parser::Mode::Calculation)
        .is_some_and(|expr| !matches!(expr.simplify(Context::default()), Expr::Literal(..)))
}

pub(crate) fn specified_channel_math(value: &str, spacing: bool) -> Option<String> {
    let mut input = cssparser::ParserInput::new(value);
    let mut p = cssparser::Parser::new(&mut input);
    let operand = |name: &str| channel(&["r", "g", "b", "h", "w", "s", "l", "a", "c", "x", "y", "z"], name);
    let mode = if spacing { parser::Mode::Calculation } else {
        parser::Mode::Channels(&operand)
    };
    let expr = parser::atom(&mut p, 0, mode)?;
    p.expect_exhausted().ok()?;
    if spacing && expr.ty(Some(Base::Length))? != Type::of(Some(Base::Length)) { return None; }
    let mut expr = expr.simplify(Context::default());
    visit(&mut expr, &mut |node| {
        if let Expr::Product(terms) = node {
            terms.sort_by(|a, b| match (a, b) {
                ((false, Expr::Literal(_, x)), (false, Expr::Literal(_, y))) => x.cmp(y),
                ((false, Expr::Literal(..)), _) => std::cmp::Ordering::Less,
                (_, (false, Expr::Literal(..))) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            });
        }
    });
    let css = expr.css(false);
    if value.trim().contains('(') && !matches!(expr, Expr::Call(_, _) | Expr::SiblingIndex | Expr::SiblingCount) {
        Some(format!("calc({css})"))
    } else { Some(css) }
}
