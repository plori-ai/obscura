use super::{parser, Context, Expr, Grammar};
use crate::style::LengthContext;
use cssparser::{Parser, ParserInput, Token};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Calculation {
    pub(super) value: Expr,
    grammar: Grammar,
    function: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct NumericContext {
    pub font: f32,
    pub root: f32,
    pub viewport: (f32, f32),
    pub container: Option<[f32; 4]>,
    pub line: Option<(f32, f32)>,
}

impl NumericContext {
    fn lengths(self) -> LengthContext {
        LengthContext {
            em_px: self.font, rem_px: self.root, ch_px: self.font * 0.5,
            vw: self.viewport.0 / 100., vh: self.viewport.1 / 100., percent_base: 0.,
        }
    }
}

impl Calculation {
    pub(crate) fn parse(text: &str, grammar: Grammar) -> Option<Self> {
        let mut source = ParserInput::new(text);
        let mut parser = Parser::new(&mut source);
        let result = Self::component(&mut parser, grammar, &[])?;
        parser.expect_exhausted().ok()?;
        Some(result)
    }

    pub(crate) fn component(parser: &mut Parser, grammar: Grammar, channels: &[(&str, f64)]) -> Option<Self> {
        let start = parser.state();
        let function = match parser.next().ok()? {
            Token::Function(name) if super::is_math(&name.to_ascii_lowercase()) => true,
            Token::Number { .. } | Token::Dimension { .. } | Token::Percentage { .. } => false,
            Token::Ident(name) if channels.iter().any(|(id, _)| name.eq_ignore_ascii_case(id)) => false,
            _ => return None,
        };
        parser.reset(&start);
        let value = parser::atom(parser, 0, parser::Mode::Channels(&|name| {
            let (_, value) = channels.iter().find(|(id, _)| name.eq_ignore_ascii_case(id))?;
            Expr::literal(*value, "")
        }))?;
        if !grammar.accepts(&value) { return None; }
        Some(Self { value, grammar, function })
    }

    fn context<'a>(&self, metrics: Option<NumericContext>, lengths: Option<&'a LengthContext>) -> Context<'a> {
        Context {
            lengths, line: metrics.and_then(|m| m.line.map(|l| l.0)), root_line: metrics.and_then(|m| m.line.map(|l| l.1)),
            container_size: metrics.and_then(|m| m.container.map(|[w, h, _, _]| [w, h])),
            container_logical: metrics.and_then(|m| m.container.map(|[_, _, i, b]| [i, b])),
            percentage_is_numeric: matches!(self.grammar, Grammar::NumberPercent | Grammar::Percent),
            ..Default::default()
        }
    }

    pub(crate) fn uses_line_height(&self) -> bool {
        self.value.uses_unit("lh") || self.value.uses_unit("rlh")
    }

    pub(crate) fn uses_container(&self) -> bool {
        self.value.has_unit(|unit| unit.starts_with("cq"))
    }

    pub(in crate::style) fn nonnegative(&self) -> bool {
        self.function || matches!(&self.value, Expr::Literal(v, _) if *v >= 0.)
    }

    pub(super) fn is_percentage(&self) -> bool {
        self.value.ty(None) == Some(super::Type::of(Some(super::Base::Percent)))
    }

    pub(crate) fn css(&self, metrics: Option<NumericContext>) -> Option<String> {
        let lengths = metrics.map(NumericContext::lengths);
        self.grammar.text(self.value.clone(), self.function && metrics.is_none(), self.context(metrics, lengths.as_ref()))
    }

    pub(crate) fn resolve(&self, metrics: NumericContext, percentage_basis: Option<f64>) -> Option<f64> {
        let mut lengths = metrics.lengths();
        lengths.percent_base = percentage_basis.unwrap_or_default() as f32;
        let mut context = self.context(Some(metrics), Some(&lengths));
        context.resolve_percent = percentage_basis.is_some() && self.grammar == Grammar::LengthPercent;
        context.angle_percent = self.grammar == Grammar::AnglePercent;
        self.scalar(context)
    }

    pub(crate) fn absolute(&self) -> Option<f64> {
        let mut context = self.context(None, None);
        context.absolute = true;
        context.angle_percent = self.grammar == Grammar::AnglePercent;
        self.scalar(context)
    }

    fn scalar(&self, context: Context) -> Option<f64> {
        match self.value.clone().simplify(context) {
            Expr::Literal(n, unit) if unit == "%" && matches!(self.grammar, Grammar::NumberPercent) => Some(n / 100.),
            Expr::Literal(n, unit) if unit == "%" && self.grammar == Grammar::Percent => Some(n),
            Expr::Literal(n, unit) if matches!(unit.as_str(), "" | "px" | "deg" | "dppx" | "s") => Some(n),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculations_accept_channels_and_resolve_in_the_consumers_units() {
        let metrics = NumericContext { font: 12., root: 16., viewport: (640., 480.), line: None, container: None };
        let mut input = ParserInput::new("calc(lightness / 2 + 3)");
        let mut parser = Parser::new(&mut input);
        let channel = Calculation::component(&mut parser, Grammar::Number, &[("lightness", 52.)]).unwrap();
        assert_eq!(channel.absolute(), Some(29.));
        for (grammar, text, basis, expected) in [
            (Grammar::LengthPercent, "calc(3em + 25%)", Some(80.), 56.),
            (Grammar::AnglePercent, "calc(0.25turn + 50%)", None, 270.),
            (Grammar::Time, "calc(450ms + 0.55s)", None, 1.),
            (Grammar::Resolution, "max(144dpi, 1x)", None, 1.5),
        ] {
            let value = Calculation::parse(text, grammar).unwrap();
            assert_eq!(value.resolve(metrics, basis), Some(expected));
        }
        assert_eq!(Calculation::parse("calc(1in / 2pc)", Grammar::Number).unwrap().absolute(), Some(3.));
        assert!(Calculation::parse("2em", Grammar::Length).unwrap().absolute().is_none());
        assert!(Calculation::parse("1deg", Grammar::Time).is_none());
    }
}
