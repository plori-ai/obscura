use cssparser::{Parser, ParserInput, Token};

#[derive(Clone, Debug, PartialEq)]
pub enum Easing {
    Linear,
    Bezier([f32; 4]),
    Steps(u32, StepPosition),
    Piecewise(Vec<(f32, f32)>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepPosition { Start, End, Both, Neither }

type Math<'a> = dyn Fn(&str) -> Option<(Option<f32>, bool)> + 'a;

struct Argument<'a> {
    value: Option<f32>,
    percent: bool,
    text: &'a str,
}

fn argument<'i>(p: &mut Parser<'i, '_>, math: &Math) -> Option<Argument<'i>> {
    p.skip_whitespace();
    let start = p.position();
    let (value, percent) = match p.next().ok()? {
        Token::Number { value, .. } => (Some(*value), false),
        Token::Percentage { unit_value, .. } => (Some(*unit_value), true),
        Token::Function(_) => {
            p.parse_nested_block(|q| {
                while q.next().is_ok() {}
                Ok::<_, cssparser::ParseError<'_, ()>>(())
            }).ok()?;
            math(p.slice_from(start))?
        }
        _ => return None,
    };
    Some(Argument { value, percent, text: p.slice_from(start) })
}

enum Function<'a> {
    Ready(Easing),
    Steps(Argument<'a>, StepPosition),
}

pub struct TimingFunction<'a> {
    function: Function<'a>,
    text: &'a str,
}

impl<'a> TimingFunction<'a> {
    pub fn parse(text: &'a str, math: &Math) -> Option<Self> {
        let mut input = ParserInput::new(text);
        let mut p = Parser::new(&mut input);
        let function = match p.next().ok()?.clone() {
            Token::Ident(name) => Function::Ready(match name.to_ascii_lowercase().as_str() {
                "linear" => Easing::Linear, "ease" => Easing::Bezier([0.25, 0.1, 0.25, 1.]),
                "ease-in" => Easing::Bezier([0.42, 0., 1., 1.]), "ease-out" => Easing::Bezier([0., 0., 0.58, 1.]),
                "ease-in-out" => Easing::Bezier([0.42, 0., 0.58, 1.]),
                "step-start" => Easing::Steps(1, StepPosition::Start), "step-end" => Easing::Steps(1, StepPosition::End),
                _ => return None,
            }),
            Token::Function(name) => p.parse_nested_block(|args| {
                parse_function(&name, args, math).ok_or_else(|| args.new_custom_error::<(), ()>(()))
            }).ok()?,
            _ => return None,
        };
        p.expect_exhausted().ok()?;
        Some(Self { function, text })
    }

    pub fn curve(&self, resolve: impl Fn(&str) -> Option<f32>) -> Option<Easing> {
        match &self.function {
            Function::Ready(curve) => Some(curve.clone()),
            Function::Steps(count, pos) => {
                let n = count.value.or_else(|| resolve(count.text))?;
                let min = if *pos == StepPosition::Neither { 2 } else { 1 };
                Some(Easing::Steps(step_count(n).max(min), *pos))
            }
        }
    }

    pub fn specified(&self, number: fn(f32) -> String, calculation: fn(&str) -> Option<String>) -> Option<String> {
        if let Function::Steps(count, pos) = &self.function {
            let count = if count.text.contains('(') { calculation(count.text)? } else { number(count.value?) };
            return Some(steps_css(&count, *pos, self.text));
        }
        Some(self.curve(|_| None)?.css(self.text, true, number, calculation))
    }
}

fn step_count(n: f32) -> u32 { ((n + 0.5).floor() as i32).max(1) as u32 }

fn parse_function<'i>(name: &str, p: &mut Parser<'i, '_>, math: &Math) -> Option<Function<'i>> {
    match name.to_ascii_lowercase().as_str() {
        "cubic-bezier" => {
            let points: [Argument; 4] = p.parse_comma_separated(|q| {
                argument(q, math).filter(|arg| !arg.percent && !arg.value.is_some_and(|n| !n.is_finite()))
                    .ok_or_else(|| q.new_custom_error::<(), ()>(()))
            }).ok()?.try_into().ok()?;
            if [0, 2].iter().any(|i| points[*i].value.is_some_and(|n| !(0.0..=1.).contains(&n))) { return None; }
            Some(Function::Ready(Easing::Bezier([points[0].value?, points[1].value?, points[2].value?, points[3].value?])))
        }
        "steps" => {
            let start = p.state();
            let calculated = p.try_parse(|q| q.expect_function().map(|_| ())).is_ok();
            p.reset(&start);
            if !calculated {
                let n = p.try_parse(Parser::expect_integer).ok()?;
                if n < 1 { return None; }
                p.reset(&start);
            }
            let count = argument(p, math)?;
            if count.percent { return None; }
            let pos = if p.try_parse(Parser::expect_comma).is_ok() {
                match p.expect_ident().ok()?.to_ascii_lowercase().as_str() {
                    "start" | "jump-start" => StepPosition::Start, "end" | "jump-end" => StepPosition::End,
                    "jump-both" => StepPosition::Both, "jump-none" => StepPosition::Neither,
                    _ => return None,
                }
            } else { StepPosition::End };
            if pos == StepPosition::Neither && count.value.is_some_and(|n| step_count(n) == 1) { return None; }
            Some(Function::Steps(count, pos))
        }
        "linear" => {
            let entries = p.parse_comma_separated(|q| {
                let mut args = Vec::new();
                while !q.is_exhausted() { args.push(argument(q, math).ok_or_else(|| q.new_custom_error::<(), ()>(()))?); }
                let i = args.iter().position(|arg| !arg.percent).ok_or_else(|| q.new_custom_error::<(), ()>(()))?;
                if args.len() > 3 || i != 0 && i + 1 != args.len() { return Err(q.new_custom_error(())); }
                let output = args.remove(i);
                if output.value.is_some_and(f32::is_infinite) || args.iter().any(|a| !a.percent || a.value.is_some_and(|n| !n.is_finite())) {
                    return Err(q.new_custom_error(()));
                }
                Ok((output, args))
            }).ok()?;
            if entries.len() < 2 { return None; }
            let mut stops = Vec::new();
            for (output, positions) in &entries {
                let y = output.value?;
                let y = if y.is_nan() { 0. } else { y };
                if positions.is_empty() { stops.push((None, y)); }
                for x in positions { stops.push((Some(x.value?), y)); }
            }
            stops.first_mut()?.0.get_or_insert(0.);
            stops.last_mut()?.0.get_or_insert(1.);
            let mut left = 0;
            for right in 1..stops.len() {
                if let Some(x) = stops[right].0 {
                    let begin = stops[left].0?;
                    let end = x.max(begin);
                    for i in left+1..right { stops[i].0 = Some(begin + (end-begin)*(i-left) as f32/(right-left) as f32); }
                    stops[right].0 = Some(end);
                    left = right;
                }
            }
            Some(Function::Ready(Easing::Piecewise(stops.into_iter().map(|(x,y)| Some((x?, y))).collect::<Option<_>>()?)))
        }
        _ => None,
    }
}

pub fn parse(text: &str, math: fn(&str) -> Option<(f32, bool)>) -> Option<Easing> {
    TimingFunction::parse(text, &|s| math(s).map(|(n, pct)| (Some(n), pct)))?.curve(|_| None)
}

fn steps_css(count: &str, pos: StepPosition, text: &str) -> String {
    let position = match pos {
        StepPosition::End => "",
        StepPosition::Start if text.rsplit_once(',').is_some_and(|(_, end)| end.trim().trim_end_matches(')').trim().eq_ignore_ascii_case("jump-start")) => ", jump-start",
        StepPosition::Start => ", start", StepPosition::Both => ", jump-both", StepPosition::Neither => ", jump-none",
    };
    format!("steps({count}{position})")
}

impl Easing {
    pub fn css(&self, input: &str, specified: bool, number: fn(f32) -> String, calculation: fn(&str) -> Option<String>) -> String {
        let mut source = ParserInput::new(input);
        let mut parser = Parser::new(&mut source);
        let input = if let Ok(keyword) = parser.try_parse(|p| p.expect_ident_cloned()) { keyword.to_ascii_lowercase() }
            else { input.trim().to_ascii_lowercase() };
        match self {
            Self::Piecewise(stops) => {
                let points = stops.iter().map(|(x, y)| format!("{} {}%", number(*y), number(x * 100.)));
                format!("linear({})", points.collect::<Vec<_>>().join(", "))
            }
            Self::Steps(n, pos) => {
                if specified && !input.contains('(') { return input; }
                let args = input.strip_prefix("steps(").and_then(|s| s.strip_suffix(')')).unwrap_or("");
                let (count, _) = args.rsplit_once(',').unwrap_or((args, ""));
                let count = if specified && count.contains('(') {
                    calculation(count).unwrap_or_else(|| n.to_string())
                } else { n.to_string() };
                steps_css(&count, *pos, &input)
            }
            Self::Bezier(points) if input.contains('(') =>
                format!("cubic-bezier({})", points.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ")),
            _ => input,
        }
    }

}
