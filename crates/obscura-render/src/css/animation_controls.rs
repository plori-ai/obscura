use super::LayoutStyle;
use crate::{AnimationDirection, AnimationFillMode, AnimationLists, AnimationPlayState};

pub(crate) const CONTROLS: [&str; 8] = ["animation-name", "animation-duration", "animation-delay",
    "animation-iteration-count", "animation-direction", "animation-fill-mode", "animation-play-state",
    "animation-timing-function"];

pub(crate) fn note_inheritance(style: &mut LayoutStyle, name: &str, value: &str) {
    let mask = if name == "animation" { u8::MAX } else if let Some(i) = CONTROLS.iter().position(|p| *p == name) {
        1 << i
    } else { return; };
    if value.trim().eq_ignore_ascii_case("inherit") { style.inherit_animation |= mask; }
    else { style.inherit_animation &= !mask; }
}

pub(crate) fn inherit(style: &mut LayoutStyle, parent: &LayoutStyle) {
    let mask = style.inherit_animation;
    let source = parent.animation_lists.as_deref().cloned().unwrap_or_else(|| AnimationLists::from_style(parent));
    let mut target = style.animation_lists.take().unwrap_or_else(|| Box::new(AnimationLists::from_style(style)));
    if mask & 1 != 0 { target.names = source.names; }
    if mask & 2 != 0 { target.durations = source.durations; }
    if mask & 4 != 0 { target.delays = source.delays; }
    if mask & 8 != 0 { target.iterations = source.iterations; }
    if mask & 16 != 0 { target.directions = source.directions; }
    if mask & 32 != 0 { target.fills = source.fills; }
    if mask & 64 != 0 { target.states = source.states; }
    if mask & 128 != 0 {
        target.curves = source.curves;
        style.animation_curve.clone_from(&parent.animation_curve);
        style.animation_curve_text.clone_from(&parent.animation_curve_text);
    }
    style.animation_name.clone_from(&target.names[0]);
    style.animation_timing = target.timing(0);
    style.animation_lists = Some(target);
}

#[cfg(feature = "paint")]
pub(crate) fn computed(style: &LayoutStyle, name: &str) -> Option<String> {
    if !CONTROLS.contains(&name) { return None; }
    let lists = style.animation_lists.as_deref();
    let timing = style.animation_timing;
    let direction = |value: AnimationDirection| match value {
        AnimationDirection::Normal => "normal", AnimationDirection::Reverse => "reverse",
        AnimationDirection::Alternate => "alternate", AnimationDirection::AlternateReverse => "alternate-reverse",
    };
    let fill = |value: AnimationFillMode| match value {
        AnimationFillMode::None => "none", AnimationFillMode::Forwards => "forwards",
        AnimationFillMode::Backwards => "backwards", AnimationFillMode::Both => "both",
    };
    let play = |value: AnimationPlayState| if value == AnimationPlayState::Paused { "paused" } else { "running" };
    let iterations = |n: f32| if n.is_infinite() { "infinite".into() } else { n.to_string() };
    let time = |ms: f32| format!("{}s", ms / 1000.0);
    let name_text = |name: &Option<String>| name.as_ref().map_or_else(|| "none".into(), |s| {
        let mut output = String::new();
        if matches!(s.to_ascii_lowercase().as_str(), "none" | "default" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule") {
            cssparser::serialize_string(s, &mut output).unwrap();
        } else { cssparser::serialize_identifier(s, &mut output).unwrap(); }
        output
    });
    Some(match name {
        "animation-name" => lists.map_or_else(|| name_text(&style.animation_name), |l|
            l.names.iter().map(name_text).collect::<Vec<_>>().join(", ")),
        "animation-duration" => lists.map_or_else(|| time(timing.duration_ms), |l|
            l.durations.iter().copied().map(time).collect::<Vec<_>>().join(", ")),
        "animation-delay" => lists.map_or_else(|| time(timing.delay_ms), |l|
            l.delays.iter().copied().map(time).collect::<Vec<_>>().join(", ")),
        "animation-iteration-count" => lists.map_or_else(|| iterations(timing.iteration_count), |l|
            l.iterations.iter().copied().map(iterations).collect::<Vec<_>>().join(", ")),
        "animation-direction" => lists.map_or_else(|| direction(timing.direction).into(), |l|
            l.directions.iter().copied().map(direction).collect::<Vec<_>>().join(", ")),
        "animation-fill-mode" => lists.map_or_else(|| fill(timing.fill_mode).into(), |l|
            l.fills.iter().copied().map(fill).collect::<Vec<_>>().join(", ")),
        "animation-play-state" => lists.map_or_else(|| play(timing.play_state).into(), |l|
            l.states.iter().copied().map(play).collect::<Vec<_>>().join(", ")),
        _ => lists.map_or_else(|| style.animation_curve_text.clone().unwrap_or_else(|| "ease".into()),
            |l| l.curves.iter().map(|(_, text)| text.as_deref().unwrap_or("ease")).collect::<Vec<_>>().join(", ")),
    })
}
