use super::CssMediaType;

pub(super) fn discrete(feature: &str, media: CssMediaType) -> Option<Option<bool>> {
    let (name, value) = feature.split_once(':').map_or((feature.trim(), None), |(n, v)| (n.trim(), Some(v.trim())));
    let (actual, values) = match name {
        "prefers-color-scheme" => (if media.dark_color_scheme() { "dark" } else { "light" }, "light dark"),
        "prefers-reduced-motion" => (if media.reduced_motion() { "reduce" } else { "no-preference" }, "reduce no-preference"),
        "prefers-reduced-transparency" | "prefers-reduced-data" => ("no-preference", "reduce no-preference"),
        "prefers-contrast" => ("no-preference", "more less custom no-preference"),
        "forced-colors" => ("none", "none active"),
        "inverted-colors" => ("none", "none inverted"),
        "hover" | "any-hover" => ("hover", "none hover"),
        "pointer" | "any-pointer" => ("fine", "none coarse fine"),
        "overflow-block" => (if media.is_print() { "paged" } else { "scroll" }, "none scroll paged"),
        "overflow-inline" => (if media.is_print() { "none" } else { "scroll" }, "none scroll"),
        "scripting" => ("enabled", "none initial-only enabled"),
        "update" => (if media.is_print() { "none" } else { "fast" }, "none slow fast"),
        "display-mode" => ("browser", "fullscreen standalone minimal-ui browser picture-in-picture window-controls-overlay tabbed"),
        "dynamic-range" | "video-dynamic-range" => ("standard", "standard high"),
        "color-gamut" | "video-color-gamut" => ("srgb", "srgb p3 rec2020"),
        _ => return None,
    };
    Some(match value {
        None => Some(!matches!(actual, "no-preference" | "none")),
        Some(value) => values.split_ascii_whitespace().any(|v| v == value).then_some(value == actual),
    })
}
