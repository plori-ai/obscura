use crate::{Dimension, FilterOperation as Filter};
use super::math::{Calculation, Grammar, NumericContext};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct FilterExpression {
    source: Source,
    pub(crate) used: Filter,
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    Function(Filter, Calculation),
    Shadow([Calculation; 3], Option<crate::color::CssColor>),
    Mix(Filter, Filter, f32),
    Accumulate(Filter, Filter),
}

impl FilterExpression {
    fn any(&self, test: fn(&Calculation) -> bool) -> bool {
        match &self.source {
            Source::Function(_, n) => test(n),
            Source::Shadow(axes, _) => axes.iter().any(test),
            Source::Mix(a,b,_) | Source::Accumulate(a,b) => [a,b].into_iter().any(|op| matches!(op, Filter::Math(expr) if expr.any(test))),
        }
    }
}

pub(crate) fn needs(style: &crate::LayoutStyle, test: fn(&Calculation) -> bool) -> bool {
    style.filter_color_ops.iter().chain(&style.backdrop_filter).flatten().any(|op| matches!(op, Filter::Math(e) if e.any(test)))
}

fn scalar(prototype: &Filter, value: f32) -> Filter {
    let n = value.max(0.);
    match prototype {
        Filter::Brightness(_) => Filter::Brightness(n), Filter::Contrast(_) => Filter::Contrast(n),
        Filter::Saturate(_) => Filter::Saturate(n), Filter::HueRotate(_) => Filter::HueRotate(value),
        Filter::Opacity(_) => Filter::Opacity(n.min(1.)), Filter::Grayscale(_) => Filter::Grayscale(n.min(1.)),
        Filter::Invert(_) => Filter::Invert(n.min(1.)), Filter::Sepia(_) => Filter::Sepia(n.min(1.)),
        _ => Filter::Blur(Dimension::Px(n)),
    }
}

pub(super) fn function(name: &str, argument: &str) -> Option<Filter> {
    let (grammar, prototype) = match name {
        "blur" => (Grammar::Length, Filter::Blur(Dimension::Px(0.))),
        "hue-rotate" => (Grammar::Angle, Filter::HueRotate(0.)),
        "brightness" => (Grammar::NumberPercent, Filter::Brightness(1.)),
        "contrast" => (Grammar::NumberPercent, Filter::Contrast(1.)),
        "saturate" => (Grammar::NumberPercent, Filter::Saturate(1.)),
        "grayscale" => (Grammar::NumberPercent, Filter::Grayscale(0.)),
        "opacity" => (Grammar::NumberPercent, Filter::Opacity(1.)),
        "invert" => (Grammar::NumberPercent, Filter::Invert(0.)),
        "sepia" => (Grammar::NumberPercent, Filter::Sepia(0.)),
        _ => return None,
    };
    let expr = Calculation::parse(argument, grammar)?;
    if let Some(value) = expr.absolute() { return Some(scalar(&prototype, value as f32)); }
    Some(Filter::Math(Arc::new(FilterExpression {
        used: prototype.clone(), source: Source::Function(prototype, expr),
    })))
}

pub(super) fn shadow(argument: &str, dark: bool) -> Option<Filter> {
    let tokens = super::split_ws_paren(argument);
    let mut lengths = tokens.as_slice();
    let mut color = None;
    if let Some(c) = super::border_color(lengths.first()?, dark) {
        color = c;
        lengths = &lengths[1..];
    } else if let Some(c) = super::border_color(lengths.last()?, dark) {
        color = c;
        lengths = &lengths[..lengths.len() - 1];
    }
    if !(2..=3).contains(&lengths.len()) { return None; }
    let axis = |token: &str| Calculation::parse(if token.parse::<f32>() == Ok(0.) { "0px" } else { token }, Grammar::Length);
    let radius = lengths.get(2).copied().unwrap_or("0px");
    let mut source = cssparser::ParserInput::new(radius);
    if matches!(cssparser::Parser::new(&mut source).next().ok()?, cssparser::Token::Dimension { value, .. } if *value < 0.) { return None; }
    let axes = [axis(lengths[0])?, axis(lengths[1])?, axis(radius)?];
    let zero = Dimension::Px(0.);
    let used = Filter::DropShadow(crate::TextShadow { offset_x: zero, offset_y: zero, blur: zero, color });
    Some(Filter::Math(Arc::new(FilterExpression { used, source: Source::Shadow(axes, color) })))
}

pub(crate) fn mix(from: Filter, to: Filter, progress: f32) -> Option<Filter> {
    let a = used(&from);
    if std::mem::discriminant(a) != std::mem::discriminant(used(&to)) { return None; }
    Some(Filter::Math(Arc::new(FilterExpression {
        used: a.clone(), source: Source::Mix(from, to, progress),
    })))
}

pub(crate) fn accumulate(a: Filter, b: Filter) -> Option<Filter> {
    let first = used(&a);
    if std::mem::discriminant(first) != std::mem::discriminant(used(&b)) { return None; }
    Some(Filter::Math(Arc::new(FilterExpression {
        used: first.clone(), source: Source::Accumulate(a, b),
    })))
}

pub(crate) fn used(op: &Filter) -> &Filter {
    match op { Filter::Math(expr) => &expr.used, _ => op }
}

fn resolve(op: &Filter, context: NumericContext) -> Filter {
    let value = |expr: &Calculation| expr.resolve(context, None).unwrap_or(0.) as f32;
    match op {
        Filter::Math(expr) => match &expr.source {
            Source::Function(prototype, expr) => scalar(prototype, value(expr)),
            Source::Shadow(axes, color) => Filter::DropShadow(crate::TextShadow {
                offset_x: Dimension::Px(value(&axes[0])), offset_y: Dimension::Px(value(&axes[1])),
                blur: Dimension::Px(value(&axes[2]).max(0.)), color: *color,
            }),
            Source::Accumulate(a, b) => {
                let (a, b) = (resolve(a, context), resolve(b, context));
                crate::css::composition::accumulate_filter(a, b.clone()).unwrap_or(b)
            }
            Source::Mix(a, b, t) => {
                let (a, b) = (resolve(a, context), resolve(b, context));
                crate::css::composition::mix_filters(std::slice::from_ref(&a), std::slice::from_ref(&b), *t)
                    .and_then(|mut ops| ops.pop()).unwrap_or(if *t < 0.5 { a } else { b })
            }
        },
        Filter::Blur(d) => Filter::Blur(d.resolve(context.font, context.root, context.viewport.0 / 100., context.viewport.1 / 100.)),
        Filter::DropShadow(shadow) => {
            let length = |v: Dimension| v.resolve(context.font, context.root, context.viewport.0 / 100., context.viewport.1 / 100.);
            Filter::DropShadow(crate::TextShadow { offset_x: length(shadow.offset_x), offset_y: length(shadow.offset_y),
                blur: length(shadow.blur), color: shadow.color })
        }
        _ => op.clone(),
    }
}

pub(crate) fn resolve_style(style: &mut crate::LayoutStyle, context: NumericContext) {
    for list in [&mut style.filter_color_ops, &mut style.backdrop_filter].into_iter().flatten() {
        for op in list.iter_mut() {
            if let Filter::Math(expr) = op {
                let result = resolve(&Filter::Math(expr.clone()), context);
                Arc::make_mut(expr).used = result;
            }
        }
    }
    if let Some(list) = &style.filter_color_ops {
        style.filter_blur = Some(list.iter().filter_map(|op| match used(op) {
            Filter::Blur(d) => Some(*d), _ => None,
        }).collect());
    }
}
