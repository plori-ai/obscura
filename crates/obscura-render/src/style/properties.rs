use std::sync::OnceLock;
use super::{decoration, longhands, motion};

const CORE: &[&str] = &[
    "contain-intrinsic-size", "transform-box",
    "-webkit-backdrop-filter", "-webkit-background-clip", "-webkit-border-radius",
    "-webkit-box-decoration-break", "-webkit-box-orient", "-webkit-box-shadow", "-webkit-clip-path",
    "-webkit-column-break-inside", "-webkit-column-count", "-webkit-column-gap", "-webkit-columns",
    "-webkit-line-clamp", "-webkit-mask", "-webkit-mask-image", "-webkit-mask-repeat", "-webkit-mask-size",
    "-webkit-text-fill-color", "align-content", "align-items", "align-self", "all", "animation",
    "animation-composition", "animation-delay", "animation-direction", "animation-duration",
    "animation-fill-mode", "animation-iteration-count", "animation-name", "animation-play-state",
    "animation-range", "animation-range-end", "animation-range-start", "animation-timing-function",
    "aspect-ratio", "backdrop-filter", "backface-visibility", "background", "background-clip",
    "background-color", "background-image", "background-origin", "background-position", "background-repeat",
    "background-size", "block-size", "border", "border-block", "border-block-color", "border-block-end",
    "border-block-end-color", "border-block-end-style", "border-block-end-width", "border-block-start",
    "border-block-start-color", "border-block-start-style", "border-block-start-width", "border-block-style",
    "border-block-width", "border-bottom", "border-bottom-color", "border-bottom-left-radius",
    "border-bottom-right-radius", "border-bottom-style", "border-bottom-width", "border-collapse",
    "border-color", "border-image", "border-image-source", "border-inline", "border-inline-color",
    "border-inline-end", "border-inline-end-color", "border-inline-end-style", "border-inline-end-width",
    "border-inline-start", "border-inline-start-color", "border-inline-start-style",
    "border-inline-start-width", "border-inline-style", "border-inline-width", "border-left",
    "border-left-color", "border-left-style", "border-left-width", "border-radius", "border-right",
    "border-right-color", "border-right-style", "border-right-width", "border-spacing", "border-style",
    "border-top", "border-top-color", "border-top-left-radius", "border-top-right-radius", "border-top-style",
    "border-top-width", "border-width", "bottom", "box-shadow", "box-sizing", "break-inside", "clear",
    "clip-path", "color", "color-scheme", "column-count", "column-gap", "columns", "contain", "container",
    "container-name", "container-type", "content", "content-visibility", "counter-increment", "counter-reset",
    "counter-set", "direction", "display", "fill", "filter", "flex", "flex-basis", "flex-direction",
    "flex-flow", "flex-grow", "flex-shrink", "flex-wrap", "float", "font", "font-family",
    "font-optical-sizing", "font-size", "font-style", "font-synthesis", "font-variant",
    "font-variant-east-asian", "font-variation-settings", "font-weight", "gap", "grid", "grid-area",
    "grid-auto-columns", "grid-auto-flow", "grid-auto-rows", "grid-column", "grid-column-end",
    "grid-column-gap", "grid-column-start", "grid-gap", "grid-row", "grid-row-end", "grid-row-gap",
    "grid-row-start", "grid-template", "grid-template-areas", "grid-template-columns", "grid-template-rows",
    "height", "inline-size", "inset", "inset-block", "inset-block-end", "inset-block-start", "inset-inline",
    "inset-inline-end", "inset-inline-start", "isolation", "justify-content", "justify-items", "justify-self",
    "left", "letter-spacing", "line-break", "line-height", "list-style", "list-style-type", "margin",
    "margin-block", "margin-block-end", "margin-block-start", "margin-bottom", "margin-inline",
    "margin-inline-end", "margin-inline-start", "margin-left", "margin-right", "margin-top", "mask",
    "mask-image", "mask-repeat", "mask-size", "max-block-size", "max-height", "max-inline-size", "max-width",
    "min-block-size", "min-height", "min-inline-size", "min-width", "mix-blend-mode", "object-fit",
    "object-position", "opacity", "order", "outline", "outline-color", "outline-offset", "outline-style",
    "outline-width", "overflow", "overflow-wrap", "overflow-x", "overflow-y", "padding", "padding-block",
    "padding-block-end", "padding-block-start", "padding-bottom", "padding-inline", "padding-inline-end",
    "padding-inline-start", "padding-left", "padding-right", "padding-top", "perspective",
    "perspective-origin", "place-content", "place-items", "place-self", "pointer-events", "position", "right",
    "rotate", "row-gap", "scale", "scroll-margin", "scroll-margin-bottom", "scroll-margin-left",
    "scroll-margin-right", "scroll-margin-top", "scrollbar-gutter", "stroke", "stroke-width", "table-layout",
    "text-align", "text-decoration", "text-decoration-line", "text-emphasis", "text-indent", "text-overflow", "text-shadow",
    "text-transform", "text-wrap", "text-wrap-mode", "text-wrap-style", "top", "transform",
    "transform-origin", "transform-style", "transition", "transition-behavior", "transition-delay",
    "transition-duration", "transition-property", "transition-timing-function", "translate", "vertical-align",
    "visibility", "white-space", "white-space-collapse", "width", "will-change", "word-break", "word-spacing",
    "word-wrap", "writing-mode", "z-index",
];

const WEBKIT_ALIASES: &[&str] = &[
    "-webkit-align-content", "-webkit-align-items", "-webkit-align-self", "-webkit-flex",
    "-webkit-flex-basis", "-webkit-flex-direction", "-webkit-flex-flow", "-webkit-flex-grow",
    "-webkit-flex-shrink", "-webkit-flex-wrap", "-webkit-justify-content", "-webkit-order",
    "-webkit-transform", "-webkit-transform-origin", "-webkit-transform-style", "-webkit-perspective",
    "-webkit-perspective-origin", "-webkit-backface-visibility",
];

pub(super) fn canonical(name: &str) -> &str {
    if name == "font-width" { return "font-stretch"; }
    if name.starts_with("-webkit-") && WEBKIT_ALIASES.contains(&name) { &name[8..] } else { name }
}

pub fn supported_property_names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = CORE.to_vec();
        names.extend_from_slice(WEBKIT_ALIASES);
        names.extend_from_slice(&super::intrinsic_size::NAMES);
        names.extend(super::cssom::SPECIFIED_PROPERTIES.iter().copied().filter(|n| super::scroll_snap::edges(n).is_some()));
        names.extend_from_slice(&super::logical_flow::LOGICAL_CORNERS);
        names.extend(longhands::INITIAL.iter().map(|p| p.0));
        names.extend(decoration::INITIAL.iter().map(|p| p.0));
        names.extend(motion::PROPERTIES.iter().map(|p| p.0));
        names.extend(crate::fonts::INITIAL.iter().map(|p| p.0));
        names.extend(crate::svg_style::PROPERTIES.iter().map(|p| p.name));
        names.sort_unstable();
        names.dedup();
        names
    })
}

pub(super) fn supported(name: &str) -> bool {
    supported_property_names().binary_search(&name).is_ok()
}

pub(super) fn initial_value(name: &str) -> Option<&'static str> {
    if name.starts_with("grid") { return super::grid_template::initial_value(name); }
    if matches!(name, "box-shadow" | "-webkit-box-shadow") { return Some("none"); }
    super::transform_inheritance::initial(name).or_else(|| decoration::property(name).map(|(_, value)| value))
}

pub fn computed_flow_aliases() -> std::collections::BTreeMap<&'static str, [Vec<(&'static str, String)>; 2]> {
    use super::Side;
    use crate::WritingMode::*;
    [HorizontalTb, VerticalRl, VerticalLr, SidewaysRl, SidewaysLr].into_iter().map(|mode| {
        let maps = [taffy::Direction::Ltr, taffy::Direction::Rtl].map(|direction| {
            let sides = super::physical_sides_for_flow(mode, direction).map(|side| match side {
                Side::Top => "top", Side::Right => "right", Side::Bottom => "bottom", Side::Left => "left",
            });
            let logical = ["inline-start", "inline-end", "block-start", "block-end"];
            let axes = if mode == HorizontalTb { ["width", "height"] } else { ["height", "width"] };
            let mut map = Vec::new();
            for &name in supported_property_names() {
                if !is_computed_longhand(name) { continue; }
                if let Some((prefix, i)) = ["inline-size", "block-size"].iter().enumerate()
                    .find_map(|(i, &suffix)| name.strip_suffix(suffix).map(|prefix| (prefix, i))) {
                    if matches!(prefix, "" | "min-" | "max-") { map.push((name, format!("{prefix}{}", axes[i]))); }
                    continue;
                }
                if let Some((i, (prefix, suffix))) = logical.iter().enumerate()
                    .find_map(|(i, &side)| name.split_once(side).map(|parts| (i, parts))) {
                    let physical = match (prefix, suffix) {
                        ("inset-", "") => sides[i].to_owned(),
                        ("margin-" | "padding-" | "scroll-margin-" | "scroll-padding-", "")
                        | ("border-", "-color" | "-width" | "-style") => format!("{prefix}{}{suffix}", sides[i]),
                        _ => continue,
                    };
                    map.push((name, physical));
                }
            }
            map
        });
        (mode.css(), maps)
    }).collect()
}

pub fn computed_property_names() -> impl Iterator<Item = &'static str> {
    supported_property_names().iter().copied().filter(|name| is_computed_longhand(name)
        || matches!(*name, "contain-intrinsic-size" | "text-decoration"))
}

pub fn computed_property_surrogates() -> impl Iterator<Item = (&'static str, &'static str)> {
    supported_property_names().iter().copied().filter_map(|name| {
        let (target, _) = decoration::property(name)?;
        (target != name).then_some((name, target))
    })
}

pub fn is_computed_longhand(name: &str) -> bool {
    !matches!(name, "all" | "contain-intrinsic-size" | "animation" | "animation-range" | "background" | "border" | "border-block"
        | "border-block-color" | "border-block-end" | "border-block-start" | "border-block-style" | "border-block-width"
        | "border-bottom" | "border-color" | "border-image" | "border-inline" | "border-inline-color"
        | "border-inline-end" | "border-inline-start" | "border-inline-style" | "border-inline-width"
        | "border-left" | "border-radius" | "border-right" | "border-style" | "border-top" | "border-width"
        | "columns" | "container" | "corner-shape" | "corner-block-start-shape" | "corner-block-end-shape" | "corner-inline-start-shape" | "corner-inline-end-shape"
        | "corner-top-shape" | "corner-right-shape"
        | "corner-bottom-shape" | "corner-left-shape" | "flex" | "flex-flow" | "font" | "font-synthesis"
        | "gap" | "grid" | "grid-area" | "grid-column" | "grid-gap" | "grid-row" | "grid-template"
        | "inset" | "inset-block" | "inset-inline" | "list-style" | "margin" | "margin-block" | "margin-inline"
        | "mask" | "offset" | "outline" | "overflow" | "padding" | "padding-block" | "padding-inline"
        | "place-content" | "place-items" | "place-self" | "scroll-margin" | "scroll-padding" | "scroll-margin-block" | "scroll-padding-block"
        | "scroll-margin-inline" | "scroll-padding-inline" | "text-decoration" | "text-emphasis" | "text-wrap"
        | "transition" | "-webkit-border-radius" | "-webkit-columns" | "-webkit-mask")
}

pub fn is_repeated_typed_property(name: &str) -> bool {
    matches!(name, "animation-name" | "animation-duration" | "animation-delay" | "animation-direction"
        | "animation-fill-mode" | "animation-iteration-count" | "animation-play-state" | "animation-timing-function"
        | "animation-composition" | "background-image" | "background-position-x" | "background-position-y"
        | "background-origin" | "background-clip" | "background-attachment" | "mask-image" | "mask-origin"
        | "mask-clip" | "mask-mode" | "mask-composite" | "transition-duration" | "transition-delay")
}

pub fn typed_numeric_dimensions(name: &str) -> &'static [&'static str] {
    match canonical(name) {
        "offset-rotate" => &["angle"],
        "grid-auto-columns" | "grid-auto-rows" => &["flex", "length", "percent"],
        "border-bottom-width" | "border-left-width" | "border-right-width" | "border-top-width" |
        "column-height" | "column-rule-width" | "column-width" | "contain-intrinsic-block-size" |
        "contain-intrinsic-inline-size" | "outline-offset" | "outline-width" | "perspective" |
        "scroll-margin-bottom" | "scroll-margin-left" | "scroll-margin-right" | "scroll-margin-top" => &["length"],
        "border-image-outset" => &["length", "number"],
        "border-image-width" | "line-height" => &["length", "number", "percent"],
        "-webkit-column-gap" | "background-size" | "baseline-shift" | "block-size" |
        "border-bottom-left-radius" | "border-bottom-right-radius" | "border-top-left-radius" |
        "border-top-right-radius" | "bottom" | "column-gap" | "cx" | "cy" | "flex-basis" | "font-size" |
        "grid-column-gap" | "grid-row-gap" | "height" | "inline-size" | "inset-block-end" |
        "inset-block-start" | "inset-inline-end" | "inset-inline-start" | "left" | "letter-spacing" |
        "margin-block-end" | "margin-block-start" | "margin-bottom" | "margin-inline-end" |
        "margin-inline-start" | "margin-left" | "margin-right" | "margin-top" | "max-block-size" |
        "max-height" | "max-inline-size" | "max-width" | "min-block-size" | "min-height" |
        "min-inline-size" | "min-width" | "offset-distance" | "padding-block-end" |
        "padding-block-start" | "padding-bottom" | "padding-inline-end" | "padding-inline-start" |
        "padding-left" | "padding-right" | "padding-top" | "r" | "right" | "row-gap" | "rx" | "ry" |
        "scroll-padding-bottom" | "scroll-padding-left" | "scroll-padding-right" | "scroll-padding-top" |
        "shape-margin" | "stroke-dashoffset" | "stroke-width" | "text-decoration-thickness" |
        "text-indent" | "text-underline-offset" | "top" | "vertical-align" | "width" | "word-spacing" |
        "x" | "y" => &["length", "percent"],
        "-webkit-column-count" | "animation-iteration-count" | "column-count" | "flex-grow" |
        "flex-shrink" | "font-size-adjust" | "font-weight" | "order" | "orphans" | "shape-image-threshold" |
        "stroke-miterlimit" | "widows" | "z-index" => &["number"],
        "border-image-slice" | "fill-opacity" | "flood-opacity" | "opacity" | "stop-opacity" |
        "stroke-opacity" => &["number", "percent"],
        "font-stretch" => &["percent"],
        "animation-delay" | "animation-duration" | "transition-delay" | "transition-duration" => &["time"],
        _ => &[],
    }
}
