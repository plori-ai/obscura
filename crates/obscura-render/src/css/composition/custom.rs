use super::super::{
    sample_resolved_track, substitute_var_value, Easing, Keyframes,
    RegisteredCustomProperty,
};
use super::super::registration::{animation_value, value_syntax};
use std::collections::HashMap;

pub(in crate::css) fn sample(
    frames: &Keyframes,
    registrations: &HashMap<String, RegisteredCustomProperty>,
    underlying: &HashMap<String, String>,
    parent: &HashMap<String, String>,
    progress: f32,
    curve: Option<&Easing>,
    iteration: f32,
    style: &crate::LayoutStyle,
    root: f32,
    viewport: (f32, f32),
    updates: &mut HashMap<String, String>,
) {
    for (name, track) in &frames.custom {
        let registration = registrations.get(name);
        let syntax = registration.map_or("*", |r| r.syntax.as_str());
        let initial = registration.and_then(|r| r.initial_value.as_deref());
        let base = updates
            .get(name)
            .or_else(|| underlying.get(name))
            .map(String::as_str)
            .or(initial)
            .unwrap_or("");
        let base_type = value_syntax(syntax, base).unwrap_or("*");
        let Some(base_value) = animation_value(syntax, base, style, root, viewport) else {
            continue;
        };
        let mut resolved = Vec::new();
        for stop in track {
            let Some(text) = substitute_var_value(&stop.declaration.value, underlying, 0) else {
                continue;
            };
            let inherited = parent.get(name).map(String::as_str).or(initial);
            let before_author = if registration.is_none_or(|r| r.inherits) { inherited } else { initial };
            let text = if let Some(rollback) = super::super::rollback_value(&text, || before_author, || underlying.get(name).map(String::as_str).or(initial)) {
                rollback
            } else { match text.as_str() {
                "inherit" => parent.get(name).map(String::as_str).or(initial),
                "unset" if registration.is_none_or(|r| r.inherits) => {
                    parent.get(name).map(String::as_str).or(initial)
                }
                "initial" | "unset" => initial,
                value => Some(value),
            }};
            let Some(value) = text.and_then(|s| animation_value(syntax, s, style, root, viewport)) else {
                continue;
            };
            let value = super::compose(
                &base_value,
                value,
                stop.composite.unwrap_or(style.animation_composite),
            );
            resolved.push((stop.offset, value, stop.easing.as_ref().or(curve)));
        }
        let Some(sample) =
            sample_resolved_track(resolved, base_value, progress, curve, iteration)
        else {
            continue;
        };
        let text = super::super::registration::animation_text(base_type, sample, style, root, viewport);
        if let Some(text) = text {
            updates.insert(name.clone(), text);
        }
    }
}

pub(in crate::css) fn dependents<'a>(
    declarations: impl Iterator<Item = (&'a str, bool)>,
    underlying: &HashMap<String, String>,
    mut updates: HashMap<String, String>,
) -> HashMap<String, String> {
    let mut aliases = HashMap::new();
    for (css, important) in declarations {
        for declaration in crate::style::split_declarations(css) {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let (name, value) = (name.trim(), value.trim());
            if !name.starts_with("--") {
                continue;
            }
            if important {
                updates.remove(name);
            }
            if value.contains("var(") {
                aliases.insert(name, value);
            } else {
                aliases.remove(name);
            }
        }
    }
    let mut env = underlying.clone();
    aliases.retain(|name, _| !updates.contains_key(*name));
    for (&name, &value) in &aliases {
        env.insert(name.to_owned(), value.to_owned());
    }
    env.extend(updates);
    let resolved: Vec<_> = aliases
        .into_iter()
        .map(|(name, value)| (name, substitute_var_value(value, &env, 0)))
        .collect();
    for (name, value) in resolved {
        if let Some(v) = value {
            env.insert(name.to_owned(), v);
        } else {
            env.remove(name);
        }
    }
    env
}
