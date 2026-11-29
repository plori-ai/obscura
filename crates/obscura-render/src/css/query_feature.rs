use crate::style::math::{Calculation, Grammar, NumericContext};
use cssparser::{Parser, ParserInput, ToCss, Token};
use super::{media_features, CssMediaType};

#[derive(Clone, Copy)]
pub(super) struct Environment {
    pub viewport: (f32, f32),
    pub resolution: f64,
    pub media: CssMediaType,
    pub font: f32,
    pub root: f32,
    pub container: Option<(f32, f32)>,
}

pub(super) struct Feature {
    pub css: String,
    pub truth: Option<bool>,
    pub name: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Dimension { Length, Ratio, Resolution, Integer, Number }

impl Environment {
    pub(super) fn media(viewport: (f32, f32), media: CssMediaType, resolution: f64) -> Self {
        Self { viewport, resolution, media, font: 16., root: 16., container: None }
    }

    pub(super) fn container(viewport: (f32, f32), font: f32, root: f32, size: (f32, f32)) -> Self {
        Self { container: Some(size), font, root, ..Self::media(viewport, CssMediaType::Screen, 1.) }
    }

    fn dimensions(self) -> (f32, f32) {
        self.container.unwrap_or(self.viewport)
    }

    fn numeric(self, name: &str) -> Option<(Dimension, f64)> {
        let (w, h) = self.dimensions();
        if self.container.is_some() {
            return Some(match name {
                "width" | "inline-size" => (Dimension::Length, w.into()),
                "height" | "block-size" => (Dimension::Length, h.into()),
                "aspect-ratio" => (Dimension::Ratio, f64::from(w) / f64::from(h)),
                _ => return None,
            });
        }
        Some(match name {
            "width" | "device-width" => (Dimension::Length, w.into()),
            "height" | "device-height" => (Dimension::Length, h.into()),
            "aspect-ratio" | "device-aspect-ratio" => (Dimension::Ratio, f64::from(w) / f64::from(h)),
            "resolution" => (Dimension::Resolution, self.resolution),
            "-webkit-device-pixel-ratio" => (Dimension::Number, self.resolution),
            "color" => (Dimension::Integer, 8.),
            "color-index" | "monochrome" | "grid" => (Dimension::Integer, 0.),
            _ => return None,
        })
    }
}

fn identifier(value: &str) -> Option<String> {
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    let ident = p.expect_ident_cloned().ok()?;
    p.expect_exhausted().ok()?;
    Some(if ident.starts_with("--") { ident.to_string() } else { ident.to_ascii_lowercase() })
}

fn ident_text(value: &str) -> String {
    let mut result = String::new();
    cssparser::serialize_identifier(value, &mut result).unwrap();
    result
}

fn operand(dimension: Dimension, text: &str, env: Environment) -> Option<(String, f64)> {
    let mut input = ParserInput::new(text);
    let mut p = Parser::new(&mut input);
    let context = NumericContext { font: env.font, root: env.root, viewport: env.viewport, container: None, line: None };
    if dimension == Dimension::Ratio {
        let number = |p: &mut Parser| -> Option<(String, f64)> {
            p.skip_whitespace();
            let start = p.position();
            let value = Calculation::component(p, Grammar::Number, &[])?;
            let n = value.resolve(context, None)?;
            (n >= 0.).then(|| (p.slice_from(start).trim().to_owned(), n))
        };
        let (a, numerator) = number(&mut p)?;
        let result = if p.try_parse(|p| p.expect_delim('/')).is_ok() {
            let (b, denominator) = number(&mut p)?;
            // Media Queries 3 section 4.6: a 0/0 ratio is evaluated as 1/0.
            let ratio = if numerator == 0. && denominator == 0. { f64::INFINITY } else { numerator / denominator };
            (format!("{a} / {b}"), ratio)
        } else { (a, numerator) };
        p.expect_exhausted().ok()?;
        return Some(result);
    }
    if dimension == Dimension::Length && p.try_parse(|p| p.expect_number()).ok() == Some(0.) && p.is_exhausted() {
        return Some(("0px".into(), 0.));
    }
    let grammar = match dimension {
        Dimension::Length => Grammar::Length, Dimension::Resolution => Grammar::Resolution,
        Dimension::Integer => Grammar::Integer, Dimension::Number => Grammar::Number,
        Dimension::Ratio => return None,
    };
    let expression = Calculation::parse(text, grammar)?;
    let canonical = if text.contains('(') { expression.css(None)? } else {
        let mut input = ParserInput::new(text);
        let mut p = Parser::new(&mut input);
        let t = p.next().ok()?;
        if dimension == Dimension::Integer && !matches!(t, Token::Number { int_value: Some(_), .. }) { return None; }
        t.to_css_string().to_ascii_lowercase()
    };
    let value = expression.resolve(context, None)?;
    // Feature lengths such as width are stored as f32, so thresholds compare at that precision.
    Some((canonical, if dimension == Dimension::Length { f64::from(value as f32) } else { value }))
}

fn comparison(left: f64, op: &str, right: f64) -> bool {
    match op { "<" => left < right, "<=" => left <= right, "=" => left == right, ">=" => left >= right,
        ">" => left > right, _ => false }
}

pub(super) fn evaluate(text: &str, env: Environment) -> Option<Feature> {
    let media = env.container.is_none();
    let answer = |css: String, truth: Option<bool>, name: &str| Some(Feature { css, truth, name: Some(name.to_owned()) });
    let mut src = ParserInput::new(text);
    let mut p = Parser::new(&mut src);
    if let Ok(name) = p.try_parse(|p| p.expect_ident_cloned()) {
        let name = if name.starts_with("--") { name.to_string() } else { name.to_ascii_lowercase() };
        let key = ident_text(&name);
        if p.is_exhausted() {
            if name.starts_with("--") {
                return Some(Feature { css: key, truth: None, name: None });
            }
            let known = env.numeric(&name).map(|(_, n)| n != 0.)
                .or_else(|| (name == "orientation").then_some(true));
            if known.is_none() && !media { return Some(Feature { css: key, truth: None, name: None }); }
            let truth = known.or_else(|| media_features::discrete(&name, env.media).flatten());
            return answer(key, truth, &name);
        }
        if p.try_parse(|p| p.expect_colon()).is_ok() {
            let pos = p.position();
            while p.next().is_ok() {}
            let value = p.slice_from(pos).trim();
            if value.is_empty() { return None; }
            let (base, op) = name.strip_prefix("min-").map(|s| (s, ">="))
                .or_else(|| name.strip_prefix("max-").map(|s| (s, "<="))).unwrap_or((&name, "="));
            if let Some((ty, actual)) = env.numeric(base) {
                let (value, expected) = operand(ty, value, env)?;
                return answer(format!("{key}: {value}"), Some(comparison(actual, op, expected)), base);
            }
            if name == "orientation" {
                let value = identifier(value)?;
                let (width, height) = env.dimensions();
                let actual = if width > height { "landscape" } else { "portrait" };
                let matches = matches!(value.as_str(), "portrait" | "landscape").then_some(value == actual);
                return answer(format!("{key}: {value}"), matches, &name);
            }
            let css = format!("{key}: {value}");
            if !media { return Some(Feature { css, truth: None, name: None }); }
            let truth = media_features::discrete(&css.to_ascii_lowercase(), env.media).flatten();
            return answer(css, truth, &name);
        }
    }
    let (operands, ops) = super::split_container_range(text)?;
    let pos = if operands.len() == 3 { 1 } else {
        usize::from(identifier(operands[0]).and_then(|n| env.numeric(&n)).is_none())
    };
    let name = identifier(operands[pos])?;
    let (ty, actual) = env.numeric(&name)?;
    if let [a, b] = ops.as_slice() {
        if *a == "=" || *b == "=" || a.starts_with('<') != b.starts_with('<') { return None; }
    }
    let mut values = operands.iter().enumerate().map(|(i, v)| {
        if i == pos { Some((ident_text(&name), actual)) } else { operand(ty, v, env) }
    });
    let (mut css, mut previous) = values.next()??;
    let mut matched = true;
    for (op, value) in ops.iter().zip(values) {
        let (spelling, current) = value?;
        css.push(' '); css.push_str(op); css.push(' '); css.push_str(&spelling);
        matched &= comparison(previous, op, current);
        previous = current;
    }
    answer(css, Some(matched), &name)
}
