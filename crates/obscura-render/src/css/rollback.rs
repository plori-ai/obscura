use std::borrow::Cow;
use super::LayerOrder;

pub(super) fn author_rules(style: &mut crate::LayoutStyle, rules: &[(Cow<'_, str>, Option<&LayerOrder>)]) {
    let mut suppressed = Vec::new();
    let mut retained = Vec::new();
    for (declarations, layer) in rules.iter().rev() {
        for declaration in crate::style::split_declarations(declarations).into_iter().rev() {
            let Some((property, value)) = declaration.trim().split_once(':') else { continue };
            let name = property.trim();
            if name.starts_with("--") { continue; }
            let matches = |limit: &str| name.eq_ignore_ascii_case(limit) ||
                limit.eq_ignore_ascii_case("all") && !name.eq_ignore_ascii_case("direction") && !name.eq_ignore_ascii_case("unicode-bidi");
            if suppressed.iter().any(|&(limit, origin): &(&str, Option<Option<&LayerOrder>>)| {
                matches(limit) && origin.is_none_or(|l| l == *layer)
            }) { continue; }
            let value = value.trim();
            if value.eq_ignore_ascii_case("revert-layer") {
                suppressed.push((name, Some(*layer)));
            } else if value.eq_ignore_ascii_case("revert") {
                suppressed.push((name, None));
            } else {
                if name.eq_ignore_ascii_case("all") && ["initial", "inherit", "unset"].iter().any(|kw| value.eq_ignore_ascii_case(kw)) {
                    suppressed.push((name, None));
                }
                retained.push((name, value));
            }
        }
    }
    for (name, value) in retained.into_iter().rev() {
        if !name.eq_ignore_ascii_case("color-scheme") { crate::style::apply_value(style, &name.to_ascii_lowercase(), value); }
    }
}
