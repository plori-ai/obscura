pub(crate) use obscura_dom::easing::{Easing, StepPosition};

pub(crate) fn parse(input: &str) -> Option<Easing> {
    crate::style::math::timing_function(input)?.curve(|_| None)
}

pub(crate) fn css(curve: &Easing, input: &str, specified: bool) -> String {
    curve.css(input, specified, crate::color::number, crate::style::math::easing_argument_css)
}

pub(crate) trait SampleEasing {
    fn sample(&self, t: f32) -> f32;
    fn sample_boundary(&self, t: f32, before: bool) -> f32;
}

impl SampleEasing for Easing {
    fn sample(&self, t: f32) -> f32 { self.sample_boundary(t, false) }

    fn sample_boundary(&self, t: f32, before: bool) -> f32 {
        match self {
            Self::Linear => t,
            Self::Bezier(points) => super::sample_cubic_bezier(*points, t),
            Self::Steps(count, pos) => sample_steps(*count, *pos, f64::from(t), before) as f32,
            Self::Piecewise(stops) => {
                let index = stops.partition_point(|(x, _)| *x <= t).clamp(1, stops.len()-1);
                let (x0, y0) = stops[index-1];
                let (x1, y1) = stops[index];
                if x0 == x1 { if t < x0 { y0 } else { y1 } }
                else { y0 + (y1-y0)*(t-x0)/(x1-x0) }
            }
        }
    }
}

pub(super) fn sample_steps(count: u32, position: StepPosition, t: f64, before: bool) -> f64 {
    let n = f64::from(count);
    let shift = f64::from(matches!(position, StepPosition::Start | StepPosition::Both));
    let jumps = match position { StepPosition::Both => n + 1.0, StepPosition::Neither => n - 1.0, _ => n };
    let scaled = t * n;
    let mut step = scaled.floor() + shift - f64::from(before && scaled.fract() == 0.0);
    if t >= 0.0 { step = step.max(0.0); }
    if t <= 1.0 { step = step.min(jumps); }
    step / jumps
}
