use super::{animated_properties_for_declaration, animation_value_from_style, apply_animation_value,
    interpolate_animation_value, AnimatedLength, AnimatedProperty, AnimationValue};
use super::easing::{self, Easing, SampleEasing};
use crate::{AnimationSample, AnimationSampleMode, LayoutStyle};
use crate::style::{parse_animation_time_ms, split_top_level, split_ws_paren};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TransitionList {
    names: Vec<String>,
    durations: Vec<f32>,
    delays: Vec<f32>,
    curves: Vec<(Easing, std::sync::Arc<str>)>,
    inherit: u8,
    allow_discrete: Vec<bool>,
}

const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];

impl Default for TransitionList {
    fn default() -> Self {
        Self { names: vec!["all".into()], durations: vec![0.0], delays: vec![0.0], allow_discrete: vec![false], curves: vec![(Easing::Bezier(EASE), "ease".into())], inherit: 0 }
    }
}

impl TransitionList {
    const LONGHANDS: [&'static str; 5] = ["transition-property", "transition-duration", "transition-delay", "transition-timing-function", "transition-behavior"];

    fn initial() -> &'static Self {
        static INITIAL: std::sync::OnceLock<TransitionList> = std::sync::OnceLock::new();
        INITIAL.get_or_init(Self::default)
    }

    pub(crate) fn computed(list: Option<&Self>, out: &mut HashMap<&'static str, String>) {
        let list = list.unwrap_or(Self::initial());
        let times = |values: &[f32]| values.iter().map(|ms| format!("{}s", crate::color::number(ms / 1000.))).collect::<Vec<_>>().join(", ");
        let names = list.names.iter().map(|name| {
            let mut text = String::new();
            cssparser::serialize_identifier(name, &mut text).unwrap();
            text
        }).collect::<Vec<_>>().join(", ");
        out.insert("transition-property", names);
        out.insert("transition-duration", times(&list.durations));
        out.insert("transition-delay", times(&list.delays));
        out.insert("transition-timing-function", list.curves.iter().map(|(_, text)| &**text).collect::<Vec<_>>().join(", "));
        out.insert("transition-behavior", list.allow_discrete.iter().map(|v| if *v { "allow-discrete" } else { "normal" }).collect::<Vec<_>>().join(", "));
    }

    fn copy_properties(&mut self, source: &Self, mask: u8) {
        if mask & 1 != 0 { self.names.clone_from(&source.names); }
        if mask & 2 != 0 { self.durations.clone_from(&source.durations); }
        if mask & 4 != 0 { self.delays.clone_from(&source.delays); }
        if mask & 8 != 0 { self.curves.clone_from(&source.curves); }
        if mask & 16 != 0 { self.allow_discrete.clone_from(&source.allow_discrete); }
    }

    pub(crate) fn needs_inheritance(&self) -> bool { self.inherit != 0 }

    pub(crate) fn inherit_from(&mut self, parent: Option<&Self>) {
        if self.inherit != 0 { self.copy_properties(parent.unwrap_or(Self::initial()), self.inherit); }
    }

    pub(super) fn transitions_display(&self) -> bool {
        self.names.iter().rposition(|name| matches!(name.as_str(), "display" | "all"))
            .is_some_and(|i| self.allow_discrete[i % self.allow_discrete.len()]
                && self.durations[i % self.durations.len()] + self.delays[i % self.delays.len()] > 0.0)
    }

    pub(crate) fn apply(&mut self, name: &str, value: &str) -> Option<()> {
        let mask = if name == "transition" { (1 << Self::LONGHANDS.len()) - 1 }
            else { 1 << Self::LONGHANDS.iter().position(|n| *n == name)? };
        if value.eq_ignore_ascii_case("inherit") {
            self.inherit |= mask;
            return Some(());
        }
        if matches!(value.to_ascii_lowercase().as_str(), "initial" | "unset" | "revert" | "revert-layer") {
            self.copy_properties(Self::initial(), mask);
            self.inherit &= !mask;
            return Some(());
        }
        let parts = split_top_level(value, ',');
        if parts.iter().any(|part| part.trim().is_empty()) { return None; }
        let curve = |text: &str| {
            let parsed = easing::parse(text)?;
            let css: std::sync::Arc<str> = easing::css(&parsed, text, false).into();
            Some((parsed, css))
        };
        let behavior = |s: &str| {
            if s.eq_ignore_ascii_case("normal") { Some(false) }
            else if s.eq_ignore_ascii_case("allow-discrete") { Some(true) }
            else { None }
        };
        let property = |s: &str| {
            let mut input = cssparser::ParserInput::new(s);
            let mut parser = cssparser::Parser::new(&mut input);
            let ident = parser.expect_ident_cloned().ok()?;
            parser.expect_exhausted().ok()?;
            let lower = ident.to_ascii_lowercase();
            if matches!(lower.as_str(), "default" | "inherit" | "unset" | "initial" | "revert" | "revert-layer" | "revert-rule") { return None; }
            Some(if matches!(lower.as_str(), "none" | "all") || crate::style::supported_property_names().binary_search(&lower.as_str()).is_ok() {
                lower
            } else { ident.to_string() })
        };
        match name {
            "transition" => {
                let mut names = Vec::new();
                let mut durations = Vec::new();
                let mut delays = Vec::new();
                let mut curves = Vec::new();
                let mut allow_discrete = Vec::new();
                for part in parts {
                    let (mut target, mut duration, mut delay, mut easing) = (None, None, None, None);
                    let mut discrete = None;
                    for token in split_ws_paren(part) {
                        if let Some(time) = parse_animation_time_ms(token) {
                            if duration.is_none() && time >= 0.0 { duration = Some(time); }
                            else if duration.is_some() && delay.is_none() { delay = Some(time); }
                            else { return None; }
                        } else if let Some(parsed) = curve(token) {
                            if easing.replace(parsed).is_some() { return None; }
                        } else if let Some(mode) = behavior(token) {
                            if discrete.replace(mode).is_some() { return None; }
                        } else if target.replace(property(token)?).is_some() { return None; }
                    }
                    allow_discrete.push(discrete.unwrap_or(false));
                    names.push(target.unwrap_or_else(|| "all".into()));
                    durations.push(duration.unwrap_or(0.0));
                    delays.push(delay.unwrap_or(0.0));
                    curves.push(easing.unwrap_or_else(|| (Easing::Bezier(EASE), "ease".into())));
                }
                if names.len() > 1 && names.iter().any(|v| v == "none") { return None; }
                *self = Self { names, durations, delays, curves, allow_discrete, inherit: 0 };
            }
            "transition-duration" => self.durations = parts.iter().map(|s|
                parse_animation_time_ms(s.trim()).filter(|t| *t >= 0.0)).collect::<Option<_>>()?,
            "transition-delay" => self.delays = parts.iter().map(|s| parse_animation_time_ms(s.trim())).collect::<Option<_>>()?,
            "transition-behavior" => self.allow_discrete = parts.iter().map(|s| behavior(s.trim())).collect::<Option<_>>()?,
            "transition-property" => {
                let names = parts.iter().map(|s| property(s)).collect::<Option<Vec<_>>>()?;
                if names.len() > 1 && names.iter().any(|v| v == "none") { return None; }
                self.names = names;
            }
            "transition-timing-function" => self.curves = parts.iter().map(|s| curve(s)).collect::<Option<_>>()?,
            _ => return None,
        }
        self.inherit &= !mask;
        Some(())
    }
}

#[derive(Clone, Debug)]
struct Transition {
    from: AnimationValue,
    reversing_start: Option<Box<AnimationValue>>,
    shortening_factor: f32,
    sequence: u64,
    generation: u64,
    hold: Option<f32>,
    rate: f32,
    start: f32,
    duration: f32,
    delay: f32,
    curve: (Easing, std::sync::Arc<str>),
    current: Option<crate::color::CssColor>,
}

impl Transition {
    fn local(&self, now: f32) -> f32 { self.hold.unwrap_or((now - self.start) * self.rate) }

    fn progress(&self, now: f32) -> f32 {
        let active = self.local(now) - self.delay;
        let fraction = if active < 0.0 { 0.0 } else if self.duration == 0.0 { 1.0 }
            else { (active / self.duration).min(1.0) };
        self.curve.0.sample_boundary(fraction, active < 0.0)
    }

    fn value(&self, to: &AnimationValue, now: f32, current: Option<crate::color::CssColor>) -> AnimationValue {
        interpolate_animation_value(&self.from, &to.clone().resolve_current_color(current), self.progress(now))
    }
}

#[derive(Clone, Debug)]
struct AllPropertyInput {
    style: LayoutStyle,
    list: TransitionList,
    animated: std::collections::HashSet<AnimatedProperty>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TransitionState {
    all_input: Option<Box<AllPropertyInput>>,
    tracks: Vec<AnimatedProperty>,
    sequence: u64,
    properties: HashMap<AnimatedProperty, (AnimationValue, Option<Transition>)>,
}

fn all_properties() -> &'static [AnimatedProperty] {
    static PROPERTIES: std::sync::OnceLock<Vec<AnimatedProperty>> = std::sync::OnceLock::new();
    PROPERTIES.get_or_init(|| {
        let mut seen = std::collections::HashSet::new();
        crate::style::supported_property_names().iter().flat_map(|name| animated_properties_for_declaration(name))
            .filter(|property| !matches!(property, AnimatedProperty::LogicalSize(_)) && seen.insert(*property)).collect()
    })
}

impl TransitionState {
    pub(crate) fn begin_frame_clock(&mut self) {
        for (_, transition) in self.properties.values_mut() {
            if let Some(transition) = transition { transition.start = 0.0; }
        }
    }

    pub(crate) fn instances(&self, now: f32) -> impl Iterator<Item = (u64, &'static str, f32, f32, f32, u64)> + '_ {
        self.properties.iter().filter_map(move |(p, (_, t))| {
            let t = t.as_ref()?;
            let local = t.local(now);
            Some((t.sequence, p.css_name(), local, t.duration, t.delay, t.generation))
        })
    }

    pub(crate) fn keyframes(&self, sequence: u64, base: &LayoutStyle,
        mut computed: impl FnMut(&LayoutStyle, &str) -> Option<String>) -> Option<(&'static str, String, String, String)> {
        let (property, to, transition) = self.properties.iter().find_map(|(&property, (to, transition))| {
            let transition = transition.as_ref()?;
            (transition.sequence == sequence).then_some((property, to, transition))
        })?;
        let name = property.css_name();
        let mut endpoint = |value: &AnimationValue| {
            if let Some(css) = super::composition::value_css(name, value.clone()) { return Some(css); }
            let mut style = base.clone();
            apply_animation_value(&mut style, property, value.clone());
            computed(&style, name)
        };
        Some((name, endpoint(&transition.from)?, endpoint(to)?, transition.curve.1.to_string()))
    }

    pub(crate) fn control(&mut self, id: u64, now: f32, action: &str, value: f32) -> bool {
        let Some(slot) = self.properties.values_mut().map(|(_, t)| t)
            .find(|t| t.as_ref().is_some_and(|t| t.sequence == id)) else { return false; };
        let Some(t) = slot.as_mut() else { return false; };
        let local = t.local(now);
        match action {
            "cancel" => *slot = None,
            "pause" => t.hold = Some(local),
            "finish" => t.hold = Some(if t.rate < 0.0 { 0.0 } else { t.delay + t.duration }),
            "play" if t.rate != 0.0 => { t.start = now - local / t.rate; t.hold = None; }
            "playbackRate" => {
                t.rate = value;
                if t.hold.is_none() {
                    if value == 0.0 { t.hold = Some(local); } else { t.start = now - local / value; }
                }
            }
            "currentTime" if t.hold.is_some() || t.rate == 0.0 => t.hold = Some(value),
            "currentTime" => t.start = now - value / t.rate,
            _ => return false,
        }
        true
    }

    fn apply_track(style: &mut LayoutStyle, property: AnimatedProperty, to: &AnimationValue, transition: &Transition, now: f32) {
        let local = transition.local(now);
        if transition.hold.is_none() && ((transition.rate > 0.0 && local < transition.delay + transition.duration)
            || (transition.rate < 0.0 && local >= transition.delay)) {
            style.transition_active = true;
            style.animation_effect_impact = style.animation_effect_impact.max(property.effect_impact());
        }
        if local < transition.delay + transition.duration {
            let value = transition.value(to, now, style.color.or(transition.current));
            apply_animation_value(style, property, value);
        }
    }

    fn apply_tracks(&self, style: &mut LayoutStyle, now: f32) {
        for &property in &self.tracks {
            if let Some((to, Some(transition))) = self.properties.get(&property) {
                Self::apply_track(style, property, to, transition, now);
            }
        }
    }

    pub(super) fn sample(&mut self, style: &mut LayoutStyle, before: Option<&LayoutStyle>, list: &TransitionList, sample: AnimationSample,
        animated: &std::collections::HashSet<AnimatedProperty>, inherited_color: Option<crate::color::CssColor>) {
        if sample.mode != AnimationSampleMode::DocumentTime { return; }
        let now = sample.time.milliseconds;
        if let Some(input) = &self.all_input {
            if input.style == *style && input.list == *list && input.animated == *animated {
                self.apply_tracks(style, now);
                return;
            }
        }
        let previous_input = self.all_input.take();
        let queried_color = before.and_then(|style| style.color);
        let value = |property: AnimatedProperty, style: &LayoutStyle| if property == AnimatedProperty::Color {
            Some(AnimationValue::Color(style.color.or(inherited_color).unwrap_or(crate::color::BLACK)))
        } else { animation_value_from_style(property, style) };
        let before = previous_input.as_ref().map(|input| &input.style).or(before);
        let all_input = list.names.iter().any(|name| name == "all").then(|| Box::new(AllPropertyInput {
            style: style.clone(), list: list.clone(), animated: animated.clone(),
        }));
        self.tracks.clear();
        if all_input.is_some() && before.is_none() && self.properties.is_empty() {
            self.all_input = all_input;
            return;
        }
        let generation = self.sequence.wrapping_add(1);
        let mut seen = std::collections::HashSet::new();
        for (i, name) in list.names.iter().enumerate().rev() {
            let named;
            let properties = if name == "all" { all_properties() } else {
                named = animated_properties_for_declaration(name);
                &named
            };
            for &property in properties {
                let property = super::size_interpolation::physical(property, style);
                if !seen.insert(property) { continue; }
                let Some(to) = value(property, style) else { continue; };
                let slot = match self.properties.entry(property) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let from = before.and_then(|s| value(property, s));
                        if all_input.is_some() && from.as_ref().is_none_or(|value| *value == to) { continue; }
                        entry.insert((from.unwrap_or_else(|| to.clone()), None))
                    }
                };
                let (previous, transition) = slot;
                if animated.contains(&property) && transition.is_none() {
                    *previous = to;
                    continue;
                }
                let changed = match (&*previous, &to) {
                    (AnimationValue::SizeKeyword { css: a, .. }, AnimationValue::SizeKeyword { css: b, .. }) => a != b,
                    (a, b) => a != b,
                };
                if changed && !animated.contains(&property) && !animated.iter().any(|&p|
                    matches!(p, AnimatedProperty::LogicalSize(_)) && super::size_interpolation::physical(p, style) == property) {
                    let duration = list.durations[i % list.durations.len()];
                    let delay = list.delays[i % list.delays.len()];
                    let interrupted = transition.as_ref().filter(|old| old.local(now) < old.delay + old.duration);
                    let before_color = queried_color.or(before.and_then(|style| style.color)).or(style.color).or(inherited_color);
                    let current = style.color.or(inherited_color).or(before_color);
                    let mut from = interrupted.map_or_else(|| previous.clone().resolve_current_color(before_color),
                        |old| old.value(previous, now, before_color));
                    if let AnimationValue::SizeKeyword { allow_keywords, .. } = &mut from {
                        *allow_keywords = crate::style::flow_size::Inherited::from_style(style).allow_keywords;
                    }
                    let target = to.clone().resolve_current_color(current);
                    let interpolate = match (&from, &target) {
                        (AnimationValue::ContentVisibility(_), AnimationValue::ContentVisibility(_)) => list.allow_discrete[i % list.allow_discrete.len()],
                        (AnimationValue::Display(from), AnimationValue::Display(_)) =>
                            *from != "none" && list.allow_discrete[i % list.allow_discrete.len()],
                        (AnimationValue::Decoration(name,a), AnimationValue::Decoration(_,b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || super::composition::decoration::combine(name,a,b,0.5,0.5).is_some(),
                        (AnimationValue::AspectRatio(a), AnimationValue::AspectRatio(b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || a.auto == b.auto && a.used().is_some() && b.used().is_some(),
                        (AnimationValue::IntrinsicSize(a), AnimationValue::IntrinsicSize(b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || a.interpolate(b, 0.5).is_some(),
                        (AnimationValue::Transform(a), AnimationValue::Transform(b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || super::try_interpolate_transform_list(a, b, 0.5).is_some(),
                        (AnimationValue::BoxShadows(a), AnimationValue::BoxShadows(b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || super::composition::shadow::compatible(a, b),
                        (AnimationValue::Filters(a), AnimationValue::Filters(b)) =>
                            list.allow_discrete[i % list.allow_discrete.len()] || super::composition::mix_filters(a, b, 0.5).is_some(),
                        (AnimationValue::SizeKeyword { .. }, _) | (_, AnimationValue::SizeKeyword { .. }) =>
                            list.allow_discrete[i % list.allow_discrete.len()] ||
                                super::size_interpolation::combine_keywords(&from, 0.5, &target, 0.5).is_some(),
                        (AnimationValue::Length(AnimatedLength::Auto | AnimatedLength::Dimension(crate::Dimension::Auto)), _) |
                        (_, AnimationValue::Length(AnimatedLength::Auto | AnimatedLength::Dimension(crate::Dimension::Auto))) |
                        (AnimationValue::Keyword(_), _) | (_, AnimationValue::Keyword(_)) |
                        (AnimationValue::Count(None), _) | (_, AnimationValue::Count(None)) =>
                            list.allow_discrete[i % list.allow_discrete.len()],
                        _ => true,
                    };
                    *transition = (from != target && interpolate && duration + delay > 0.0).then(|| {
                        let reversal = interrupted.filter(|old| old.reversing_start.as_deref().unwrap_or(&old.from) == &target);
                        let factor = reversal.map_or(1.0, |old|
                            (old.progress(now) * old.shortening_factor + (1.0 - old.shortening_factor)).abs().min(1.0));
                        self.sequence = self.sequence.wrapping_add(1);
                        Transition {
                            from, reversing_start: reversal.map(|_| Box::new(previous.clone().resolve_current_color(before_color))), shortening_factor: factor,
                            sequence: self.sequence, generation, hold: None, rate: 1.0, start: now,
                            duration: duration * factor, delay: if delay < 0.0 { delay * factor } else { delay },
                            curve: list.curves[i % list.curves.len()].clone(), current,
                        }
                    });
                    *previous = to;
                }
                if transition.is_some() { self.tracks.push(property); }
            }
        }
        self.properties.retain(|property, (_, transition)| seen.contains(property) && (all_input.is_none() || transition.is_some()));
        self.all_input = all_input;
        self.apply_tracks(style, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_retains_only_started_property_tracks_and_resamples_changed_styles() {
        let mut list = TransitionList::default();
        list.apply("transition", "all 1s linear").unwrap();
        let mut state = TransitionState::default();
        let mut style = LayoutStyle::default();
        let animated = Default::default();
        state.sample(&mut style, None, &list, AnimationSample::document(0.), &animated, None);
        assert!(state.properties.is_empty());
        let base = style.clone();
        let mut changed = base.clone();
        changed.opacity = Some(0.);
        state.sample(&mut changed.clone(), None, &list, AnimationSample::document(0.), &animated, None);
        assert_eq!(state.properties.len(), 1);
        for (time, expected) in [(500., 0.5), (750., 0.25), (250., 0.75)] {
            let mut sampled = changed.clone();
            state.sample(&mut sampled, None, &list, AnimationSample::document(time), &animated, None);
            assert_eq!(sampled.opacity, Some(expected));
        }
        let mut other = changed;
        other.width = crate::Dimension::Px(30.);
        list.apply("transition-property", "width").unwrap();
        state.sample(&mut other, None, &list, AnimationSample::document(250.), &animated, None);
        assert_eq!(other.opacity, Some(0.));
        assert!(!state.properties.contains_key(&AnimatedProperty::Opacity));
    }
}
