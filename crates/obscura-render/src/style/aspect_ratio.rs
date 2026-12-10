use cssparser::{Parser, ParserInput};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AspectRatio {
    pub(crate) auto: bool,
    pub(crate) pair: Option<(f32, f32)>,
}

impl AspectRatio {
    pub(crate) fn mapped(width: f32, height: f32) -> Self {
        Self { auto: true, pair: Some((width, height)) }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        let mut input = ParserInput::new(value);
        let mut p = Parser::new(&mut input);
        let mut auto = p.try_parse(|p| p.expect_ident_matching("auto")).is_ok();
        if auto && p.is_exhausted() { return Some(Self::default()); }
        let number = |p: &mut Parser<'_, '_>| {
            if let Ok(n) = p.try_parse(|p| p.expect_number()) {
                return (n.is_finite() && n >= 0.).then_some(n);
            }
            super::parse_font_variation_number(p).map(|n| n.max(0.))
        };
        let numerator = number(&mut p)?;
        let denominator = if p.try_parse(|p| p.expect_delim('/')).is_ok() { number(&mut p)? } else { 1. };
        if !auto { auto = p.try_parse(|p| p.expect_ident_matching("auto")).is_ok(); }
        p.is_exhausted().then_some(Self { auto, pair: Some((numerator, denominator)) })
    }

    pub(crate) fn css(self) -> String {
        self.pair.map_or_else(|| "auto".to_owned(), |(x, y)| {
            format!("{}{x} / {y}", if self.auto { "auto " } else { "" })
        })
    }

    pub(crate) fn used(self) -> Option<f32> {
        let (x, y) = self.pair?;
        let ratio = x / y;
        (ratio > 0. && ratio.is_finite()).then_some(ratio)
    }

    pub(crate) fn apply(self, style: &mut crate::LayoutStyle) {
        style.preferred_ratio = self;
        style.aspect_ratio = self.used();
        style.aspect_ratio_is_mapped = false;
        style.aspect_ratio_is_intrinsic = false;
    }

    pub(crate) fn interpolate(self, to: Self, position: f32) -> Self {
        if self.auto == to.auto {
            if let (Some(x), Some(y)) = (self.used(), to.used()) {
                let (x, y) = (f64::from(x).ln(), f64::from(y).ln());
                let ratio = (x + (y - x) * f64::from(position)).exp() as f32;
                return Self { auto: self.auto, pair: Some((ratio, 1.)) };
            }
        }
        if position < 0.5 { self } else { to }
    }
}
