use super::{parser::{self, Mode}, Context, Expr, Grammar};
use cssparser::{Parser, ParserInput};

enum Basis { Keyword(String), Value(Expr), Inner(Box<Size>) }

pub(super) struct Size { basis: Basis, value: Expr }

pub(crate) fn is_function(value: &str) -> bool {
    value.trim_start().get(..10).is_some_and(|s| s.eq_ignore_ascii_case("calc-size("))
}

pub(super) fn parse(name: &str, value: &str) -> Option<Size> {
    if !matches!(name.trim_start_matches("min-").trim_start_matches("max-"), "width" | "height" | "inline-size" | "block-size" | "flex-basis") {
        return None;
    }
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let size = parse_function(name, &mut parser, 0)?;
    parser.expect_exhausted().ok()?;
    Some(size)
}

fn parse_function(name: &str, p: &mut Parser, depth: usize) -> Option<Size> {
    if depth >= super::super::MAX_CSS_MATH_NESTING { return None; }
    p.expect_function_matching("calc-size").ok()?;
    p.parse_nested_block(|q| {
        let basis = if let Ok(keyword) = q.try_parse(|p| p.expect_ident_cloned()) {
            let keyword = keyword.to_ascii_lowercase();
            if !matches!(keyword.as_str(), "any" | "fit-content" | "min-content" | "max-content")
                && !(keyword == "auto" && !name.starts_with("max-"))
                && !(keyword == "content" && name == "flex-basis") {
                return Err(q.new_custom_error::<(), ()>(()));
            }
            Basis::Keyword(keyword)
        } else if let Ok(nested) = q.try_parse(|p| parse_function(name, p, depth + 1).ok_or(())) {
            Basis::Inner(Box::new(nested))
        } else {
            let value = parser::sum(q, depth + 1, Mode::Calculation).filter(|e| Grammar::LengthPercent.accepts(e))
                .ok_or_else(|| q.new_custom_error::<(), ()>(()))?;
            Basis::Value(value)
        };
        q.expect_comma()?;
        let mode = if matches!(&basis, Basis::Keyword(k) if k == "any") { Mode::Calculation } else { Mode::Size };
        let value = parser::sum(q, depth + 1, mode).filter(|e| Grammar::LengthPercent.accepts(e))
            .ok_or_else(|| q.new_custom_error::<(), ()>(()))?;
        Ok(Size { basis, value })
    }).ok()
}

impl Size {
    fn basis_text(self, context: Context) -> (String, Expr) {
        let basis = match self.basis {
            Basis::Keyword(s) => s,
            Basis::Value(e) => e.simplify(context).css(false),
            Basis::Inner(size) => size.css(context),
        };
        (basis, self.value)
    }

    pub(super) fn css(self, context: Context) -> String {
        let (basis, value) = self.basis_text(context);
        format!("calc-size({basis}, {})", value.simplify(context).css(false))
    }
}

pub fn resolve_intrinsic_size(name: &str, text: &str, mut intrinsic_px: impl FnMut(&str) -> Option<f32>,
    mut length_px: impl FnMut(&str) -> Option<f32>) -> Option<f32> {
    fn resolve(size: Size, keyword: &mut impl FnMut(&str) -> Option<f32>,
        length: &mut impl FnMut(&str) -> Option<f32>) -> Option<f32> {
        let basis = match size.basis {
            Basis::Inner(inner) => resolve(*inner, keyword, length)?,
            Basis::Keyword(k) if k == "any" => 0.0,
            Basis::Keyword(k) => keyword(&k)?,
            Basis::Value(value) => length(&format!("calc({})", value.css(false)))?,
        };
        let value = size.value.simplify(Context { intrinsic_px: Some(basis), ..Default::default() });
        length(&format!("calc({})", value.css(false)))
    }
    if !is_function(text) { return None; }
    resolve(parse(name, text)?, &mut intrinsic_px, &mut length_px)
}

pub(crate) fn computed(text: &str, style: &crate::LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    if !is_function(text) { return None; }
    let font = style.font_size.unwrap_or(16.0);
    let lengths = super::super::LengthContext { em_px: font, rem_px: root, ch_px: font * 0.5,
        vw: viewport.0 / 100.0, vh: viewport.1 / 100.0, percent_base: 0.0 };
    Some(parse("flex-basis", text)?.css(Context { lengths: Some(&lengths), ..Default::default() }))
}

pub(crate) fn combine(a: &str, x: f32, b: &str, y: f32) -> Option<Option<String>> {
    if !is_function(a) && !is_function(b) { return None; }
    fn endpoint(text: &str) -> Option<(String, Expr)> {
        if is_function(text) {
            return Some(parse("flex-basis", text)?.basis_text(Context::default()));
        }
        let expr = parser::parse(text, false)?;
        Grammar::LengthPercent.accepts(&expr).then(|| ("any".into(), expr))
    }
    Some((|| {
        let (left, a) = endpoint(a)?;
        let (right, b) = endpoint(b)?;
        let basis = if left == right || right == "any" { left } else if left == "any" { right } else { return None };
        let scale = |expr, weight: f32| Expr::Product(vec![(false, Expr::Literal(weight as f64, String::new())), (false, expr)]);
        let value = Expr::Sum(vec![(false, scale(a, x)), (false, scale(b, y))]);
        Some(Size { basis: Basis::Keyword(basis), value }.css(Context::default()))
    })())
}
