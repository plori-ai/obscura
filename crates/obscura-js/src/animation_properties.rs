#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnimationType {
    NotAnimatable, Discrete, ByComputedValue, RepeatableList, Longhands, PropertySpecific,
}

fn animation_type(name: &str) -> Option<AnimationType> {
    use AnimationType::*;
    Some(match name {
        "-webkit-clip-path" | "-webkit-column-count" | "-webkit-column-gap" | "-webkit-flex"
            | "-webkit-flex-basis" | "-webkit-flex-grow" | "-webkit-order" | "-webkit-perspective"
            | "-webkit-perspective-origin" | "-webkit-text-fill-color" | "-webkit-transform-origin"
            | "accent-color" | "aspect-ratio" | "background-color" | "baseline-shift"
            | "border-block-end-width" | "border-block-start-width" | "border-bottom-left-radius"
            | "border-bottom-right-radius" | "border-bottom-width" | "border-image-outset"
            | "border-image-slice" | "border-image-width" | "border-inline-end-width"
            | "border-inline-start-width" | "border-left-width" | "border-right-width" | "border-shape"
            | "border-end-end-radius" | "border-end-start-radius" | "border-spacing"
            | "border-start-end-radius" | "border-start-start-radius" | "border-top-left-radius" | "border-top-right-radius"
            | "border-top-width" | "bottom" | "caret-color" | "clip" | "clip-path" | "color"
            | "column-count" | "column-gap" | "column-height" | "column-width"
            | "contain-intrinsic-block-size" | "contain-intrinsic-height"
            | "contain-intrinsic-inline-size" | "contain-intrinsic-width" | "counter-increment"
            | "counter-reset" | "counter-set" | "cx" | "cy" | "fill" | "fill-opacity" | "flex"
            | "flex-basis" | "flex-grow" | "float" | "flood-color" | "flood-opacity" | "font-palette"
            | "font-size" | "font-stretch" | "font-weight" | "font-width" | "gap" | "grid-column-gap"
            | "grid-gap" | "grid-row-gap" | "hyphenate-limit-chars" | "initial-letter" | "inset" | "inset-block"
            | "inset-block-end" | "inset-block-start" | "inset-inline" | "inset-inline-end"
            | "inset-inline-start" | "left" | "letter-spacing" | "lighting-color" | "line-height"
            | "margin" | "margin-block-end" | "margin-block-start" | "margin-bottom"
            | "margin-inline-end" | "margin-inline-start" | "margin-left" | "margin-right"
            | "margin-top" | "offset-anchor" | "offset-distance" | "offset-path" | "offset-position"
            | "offset-rotate" | "opacity" | "order" | "outline-color" | "outline-offset" | "overflow-clip-margin"
            | "outline-style" | "outline-width" | "padding" | "padding-block-end"
            | "padding-block-start" | "padding-bottom" | "padding-inline-end" | "padding-inline-start"
            | "padding-left" | "padding-right" | "padding-top" | "perspective" | "perspective-origin"
            | "r" | "right" | "row-gap" | "ruby-align" | "rx" | "ry" | "scroll-margin" | "scroll-margin-block-end"
            | "scroll-margin-block-start" | "scroll-margin-bottom" | "scroll-margin-inline-end" | "scroll-margin-inline-start"
            | "scroll-margin-left" | "scroll-margin-right" | "scroll-margin-top" | "scroll-padding" | "scroll-padding-block-end"
            | "scroll-padding-block-start" | "scroll-padding-bottom" | "scroll-padding-inline-end"
            | "scroll-padding-inline-start" | "scroll-padding-left" | "scroll-padding-right" | "scroll-padding-top"
            | "orphans" | "widows"
            | "shape-image-threshold" | "shape-margin" | "stop-color" | "stop-opacity" | "stroke"
            | "stroke-opacity" | "stroke-width" | "tab-size" | "text-decoration-color" | "text-emphasis-color"
            | "text-decoration-thickness" | "text-indent" | "text-overflow" | "text-underline-offset"
            | "top" | "transform-origin" | "word-spacing" | "x" | "y" | "z-index" | "zoom" => ByComputedValue,
        "-webkit-align-content" | "-webkit-align-items" | "-webkit-align-self"
            | "-webkit-backface-visibility" | "-webkit-box-decoration-break" | "-webkit-box-orient"
            | "-webkit-column-break-inside" | "-webkit-flex-direction" | "-webkit-flex-wrap"
            | "-webkit-justify-content" | "-webkit-mask-image" | "-webkit-mask-repeat"
            | "-webkit-transform-style" | "align-content" | "align-items" | "align-self"
            | "alignment-baseline" | "anchor-name" | "anchor-scope" | "appearance"
            | "backface-visibility" | "background-attachment" | "background-blend-mode"
            | "background-image" | "background-repeat" | "border-block-end-style"
            | "border-block-start-style" | "border-bottom-style" | "border-collapse"
            | "border-image-repeat" | "border-image-source" | "border-inline-end-style"
            | "border-inline-start-style" | "border-left-style" | "border-right-style"
            | "border-top-style" | "box-decoration-break" | "box-sizing" | "break-after"
            | "break-before" | "break-inside" | "buffered-rendering" | "caption-side" | "clear"
            | "clip-rule" | "color-interpolation" | "color-interpolation-filters" | "color-scheme"
            | "column-fill" | "column-rule-style" | "column-span" | "column-wrap" | "content" | "cursor"
            | "dominant-baseline" | "empty-cells" | "field-sizing" | "fill-rule" | "flex-direction"
            | "flex-wrap" | "font-family" | "font-feature-settings" | "font-kerning"
            | "font-language-override" | "font-optical-sizing" | "font-synthesis"
            | "font-synthesis-small-caps" | "font-synthesis-style" | "font-synthesis-weight"
            | "font-variant" | "font-variant-alternates" | "font-variant-caps"
            | "font-variant-east-asian" | "font-variant-emoji" | "font-variant-ligatures"
            | "font-variant-numeric" | "font-variant-position" | "grid-area" | "grid-auto-flow"
            | "grid-column" | "grid-column-end" | "grid-column-start" | "grid-row" | "grid-row-end"
            | "grid-row-start" | "grid-template-areas" | "hyphenate-character" | "hyphens" | "image-orientation"
            | "image-rendering" | "interactivity" | "isolation" | "justify-content" | "app-region" | "caret-animation"
            | "caret-shape" | "scrollbar-width" | "justify-items" | "justify-self"
            | "line-break" | "list-style-image" | "list-style-position" | "list-style-type"
            | "marker-end" | "marker-mid" | "marker-start" | "mask-clip" | "mask-composite" | "math-shift" | "math-style"
            | "mask-image" | "mask-mode" | "mask-origin" | "mask-repeat" | "mask-type"
            | "mix-blend-mode" | "object-fit" | "overflow" | "overflow-anchor" | "overflow-wrap"
            | "overflow-x" | "overflow-y" | "overscroll-behavior" | "overscroll-behavior-block"
            | "overscroll-behavior-inline" | "overscroll-behavior-x" | "overscroll-behavior-y"
            | "page-break-after" | "page-break-before" | "page-break-inside" | "paint-order"
            | "place-content" | "place-items" | "place-self" | "pointer-events" | "position" | "print-color-adjust" | "quotes"
            | "resize" | "ruby-position" | "scroll-snap-align" | "scroll-snap-stop" | "scroll-snap-type"
            | "scrollbar-gutter" | "shape-rendering" | "speak" | "stroke-linecap" | "stroke-linejoin"
            | "stroke-miterlimit" | "table-layout" | "text-align" | "text-align-last" | "text-anchor"
            | "text-decoration-line" | "text-decoration-skip-ink" | "text-decoration-style"
            | "text-emphasis-position" | "text-emphasis-style"
            | "text-justify" | "text-rendering" | "text-transform" | "text-underline-position"
            | "text-wrap-mode" | "text-wrap-style" | "transform-box" | "transform-style" | "user-select"
            | "vector-effect" | "view-transition-class" | "view-transition-name"
            | "view-transition-scope" | "visibility" | "white-space" | "white-space-collapse"
            | "word-break" | "word-wrap" => Discrete,
        "-webkit-border-radius" | "-webkit-box-shadow" | "-webkit-columns" | "-webkit-flex-flow"
            | "-webkit-line-clamp" | "-webkit-mask" | "animation-range"
            | "background" | "border" | "border-block" | "border-block-color" | "border-block-end"
            | "border-block-start" | "border-block-style" | "border-block-width" | "border-bottom"
            | "border-color" | "border-image" | "border-inline" | "border-inline-color"
            | "border-inline-end" | "border-inline-start" | "border-inline-style"
            | "border-inline-width" | "border-left" | "border-radius" | "border-right" | "border-style"
            | "border-top" | "border-width" | "box-shadow" | "column-rule" | "columns"
            | "contain-intrinsic-size" | "container" | "corner-block-end-shape" | "corner-block-start-shape"
            | "corner-bottom-shape" | "corner-inline-end-shape" | "corner-inline-start-shape" | "corner-left-shape"
            | "corner-right-shape" | "corner-shape" | "corner-top-shape" | "flex-flow" | "font" | "grid"
            | "grid-template" | "list-style" | "margin-block" | "margin-inline" | "mask" | "offset"
            | "scroll-margin-block" | "scroll-margin-inline" | "scroll-padding-block" | "scroll-padding-inline"
            | "outline" | "padding-block" | "padding-inline" | "text-decoration" | "text-emphasis"
            | "text-wrap" | "vertical-align" => Longhands,
        "all" | "animation" | "animation-delay" | "animation-composition" | "animation-direction" | "animation-duration"
            | "animation-fill-mode" | "animation-iteration-count" | "animation-name"
            | "animation-play-state" | "animation-range-end" | "animation-range-start"
            | "animation-timing-function" | "contain" | "container-name" | "container-type"
            | "direction" | "forced-color-adjust" | "interpolate-size" | "scroll-behavior" | "text-combine-upright" | "text-orientation"
            | "touch-action" | "transition" | "transition-behavior" | "transition-delay"
            | "transition-duration" | "transition-property" | "transition-timing-function"
            | "unicode-bidi" | "will-change" | "writing-mode" => NotAnimatable,
        "-webkit-backdrop-filter" | "-webkit-flex-shrink" | "-webkit-transform" | "backdrop-filter"
            | "block-size" | "border-block-end-color" | "border-block-start-color"
            | "border-bottom-color" | "border-inline-end-color" | "border-inline-start-color"
            | "border-left-color" | "border-right-color" | "border-top-color" | "content-visibility"
            | "corner-bottom-left-shape" | "corner-bottom-right-shape" | "corner-end-end-shape"
            | "corner-end-start-shape" | "corner-start-end-shape" | "corner-start-start-shape"
            | "corner-top-left-shape" | "corner-top-right-shape" | "d" | "display" | "filter" | "flex-shrink" | "font-size-adjust"
            | "font-style" | "font-variation-settings" | "grid-auto-columns" | "grid-auto-rows"
            | "grid-template-columns" | "grid-template-rows" | "height" | "inline-size"
            | "max-block-size" | "max-height" | "max-inline-size" | "max-width" | "min-block-size"
            | "min-height" | "min-inline-size" | "min-width" | "object-position" | "object-view-box"
            | "rotate" | "scale" | "shape-outside" | "text-shadow" | "transform" | "translate" | "width" => PropertySpecific,
        "-webkit-background-clip" | "-webkit-mask-size" | "background-clip" | "background-origin"
            | "background-position" | "background-position-x" | "background-position-y"
            | "background-size" | "column-rule-color" | "column-rule-width" | "mask-position"
            | "mask-size" | "stroke-dasharray" | "stroke-dashoffset" => RepeatableList,
        _ => return None,
    })
}

pub(crate) fn keyframe_property(name: &str) -> Option<&str> {
    if animation_type(name)? == AnimationType::NotAnimatable { return None; }
    Some(match name {
        "grid-gap" => "gap",
        "grid-row-gap" => "row-gap",
        "grid-column-gap" => "column-gap",
        "word-wrap" => "overflow-wrap",
        _ => name,
    })
}

#[cfg(all(test, feature = "render"))]
mod tests {
    #[test]
    fn every_supported_keyframe_property_has_an_animation_type() {
        let missing: Vec<_> = obscura_render::style::supported_property_names().iter().copied()
            .filter(|name| !name.starts_with('-') && super::animation_type(name).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
