//! Computed-style lite: parse inline CSS declarations plus a small UA default
//! sheet into the layout-relevant subset of [`crate::LayoutStyle`].
//!
//! This is deliberately not a full CSS cascade. It handles the properties that
//! influence phase-1 box layout (display, width/height, margin, padding, border
//! width) from inline `style="..."` attributes, layered on a tiny built-in UA
//! sheet. A real cascade with selector matching and `cssparser` can harden this
//! later; for inline-style attributes a compact tokenizer is enough and keeps
//! the crate dependency-light.

pub(crate) mod alignment;
pub(crate) mod aspect_ratio;
pub(crate) mod intrinsic_size;
pub(crate) mod cssom;
pub(crate) mod filter_math;
pub(crate) mod shadow;
pub(crate) mod rotation;
pub(crate) mod transform_box;
pub(crate) mod transform_axis;
pub(crate) mod transform_inheritance;
pub(crate) mod transform_metrics;
#[cfg(feature = "paint")]
mod canvas_font;
#[cfg(feature = "paint")]
pub use canvas_font::{canvas_font, CanvasFont};
mod container;
use container::{parse_container_names, parse_container_shorthand, parse_container_type};
pub(crate) use container::container_names_css;
pub use cssom::{specified_value, SPECIFIED_PROPERTIES};
pub(crate) use cssom::grid_auto_flow_css;
use crate::css::{substitution_syntax as supports_variable_substitution_syntax, VariableSubstitutionSyntax};
mod properties;
pub use properties::{computed_flow_aliases, computed_property_names, computed_property_surrogates, is_computed_longhand, is_repeated_typed_property, supported_property_names, typed_numeric_dimensions};
pub(crate) mod math;
#[cfg(feature = "paint")]
pub use math::{typed_calculation, NumericNode};
pub use math::resolve_intrinsic_size;
pub(crate) mod border_lengths;
pub(crate) mod border_values;
pub(crate) mod decoration;
pub(crate) mod grid_serialization;
pub(crate) mod longhands;
mod list_style;
pub(crate) mod containment;
pub(crate) mod content;
pub(crate) mod overflow_clip_margin;
pub(crate) mod text_decoration;
pub(crate) mod logical_flow;
pub(crate) mod scroll_snap;
mod display;
pub(crate) mod quotes;
mod gradient;
pub(crate) mod html_hints;
pub(crate) mod size_keyword;
pub(crate) mod flow_size;
mod grid_template;
pub use grid_template::{expand_grid, serialize_grid};
fn column_rule(value: &str) -> Option<Vec<(&'static str, String)>> {
    let names = ["column-rule-width", "column-rule-style", "column-rule-color"];
    let mut values = [None, None, None];
    for token in split_ws_paren(value) {
        let (index, parsed) = names.iter().enumerate().find_map(|(i, name)|
            if values[i].is_none() { longhands::specified(name, token).map(|value| (i, value)) } else { None })?;
        values[index] = Some(parsed);
    }
    if values.iter().all(Option::is_none) { return None; }
    Some(names.into_iter().zip(values).zip(["medium", "none", "currentcolor"])
        .map(|((name, value), initial)| (name, value.unwrap_or_else(|| initial.into()))).collect())
}

pub fn expand_layout_shorthand(name: &str, value: &str) -> Option<Vec<String>> {
    match name {
        _ if scroll_snap::edges(name).is_some() => scroll_snap::expand(name, value),
        "list-style" => Some(list_style::parts(value)?.into_iter().collect()),
        "inset-inline" | "inset-block" | "margin-inline" | "margin-block" | "padding-inline" | "padding-block" => {
            let css = cssom::specified_value(name, value)?;
            let parts = split_ws_paren(&css);
            let first = *parts.first()?;
            Some(vec![first.to_owned(), parts.get(1).copied().unwrap_or(first).to_owned()])
        }
        "text-decoration" | "text-emphasis" => Some(text_decoration::shorthand(name,value)?.into_iter().map(|(_,v)| v).collect()),
        "column-rule" => Some(column_rule(value)?.into_iter().map(|(_, v)| v).collect()),
        "place-items" | "place-content" | "place-self" => alignment::expand(name,value),
        "contain-intrinsic-size" => intrinsic_size::expand(name,value),
        "container" => {
            let (names, kind) = parse_container_shorthand(value)?;
            Some(vec![container_names_css(&names), kind.css().to_owned()])
        }
        "grid-area" | "grid-row" | "grid-column" => cssom::expand_grid_placement(name, value),
        _ => expand_grid(name,value),
    }
}
pub(crate) use gradient::animation_position;
#[cfg(feature = "paint")]
pub(crate) use gradient::fraction as gradient_fraction;


pub(crate) fn animation_length(value: &str) -> Option<String> { gradient::length(value, None) }

pub(crate) fn computed_animation_length(value: &str, style: &LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    if let Some(css) = math::computed_intrinsic(value, style, root, viewport) { return Some(css); }
    computed_length_percentage(value, style, root, viewport)
}

fn computed_length_percentage(value: &str, style: &LayoutStyle, root: f32, viewport: (f32, f32)) -> Option<String> {
    let font = style.font_size.unwrap_or(16.);
    gradient::length(value, Some(gradient::Context { font, root, viewport, zero_advance: None, line: &|| font * 1.2, dark: style.color_scheme_dark,
        base: None, current: style.color.unwrap_or(crate::color::BLACK) }))
}
pub(crate) use math::{pixel_percentage, pixel_percentage_css};
mod image_shorthand;
pub(crate) mod shape;
pub(crate) mod border_shape;
pub(crate) mod shape_commands;
pub(crate) mod image_values;
pub(crate) mod motion;

use crate::{Display, Edges, LayoutStyle};
use std::collections::BTreeMap;

fn close_image_functions(name: &str, value: &str) -> Option<String> {
    if !matches!(name, "mask" | "-webkit-mask" | "background" | "background-image" | "mask-image" | "-webkit-mask-image"
        | "clip-path" | "-webkit-clip-path" | "border-image" | "border-image-source") || !value.contains('(') {
        return None;
    }
    let mut depth = 0usize;
    let mut quote = None;
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' { chars.next(); continue; }
        if quote.is_some() {
            if quote == Some(c) { quote = None; }
        } else {
            match c {
                '\'' | '"' => quote = Some(c),
                '/' if chars.next_if_eq(&'*').is_some() => {
                    loop {
                        if chars.next()? == '*' && chars.next_if_eq(&'/').is_some() { break; }
                    }
                }
                '(' => depth += 1,
                ')' => depth = depth.checked_sub(1)?,
                _ => {}
            }
        }
    }
    (depth > 0 && quote.is_none()).then(|| format!("{value}{}", ")".repeat(depth)))
}

pub fn specified_image_value(name: &str, value: &str) -> Option<String> {
    image_values::serialize(name, value, None).or_else(|| image_values::serialize(name, &close_image_functions(name, value)?, None))
}

pub fn image_shorthand_components(
    name: &str,
    value: &str,
) -> Option<BTreeMap<&'static str, String>> {
    match name {
        "border-image" => image_shorthand::border(value),
        "mask" | "-webkit-mask" | "background" => {
            image_shorthand::expand(value, name != "background").or_else(||
                image_shorthand::expand(&close_image_functions(name, value)?, name != "background"))
        }
        _ => border_values::expand(name, value),
    }
}

/// Compute the layout-relevant style for an element: UA defaults for its tag,
/// overridden by its inline `style="..."` declarations.
pub fn compute_style(tag: &str, inline_css: Option<&str>) -> LayoutStyle {
    let mut style = ua_style(tag);
    if let Some(css) = inline_css {
        apply_inline(&mut style, css);
        restore_font_size_origin(&mut style, tag);
    }
    style
}

/// Built-in UA defaults. Inline elements currently map to block layout; real
/// inline/text layout arrives with the text/paint phase.
pub fn ua_style(tag: &str) -> LayoutStyle {
    let mut style = LayoutStyle::default();
    if matches!(tag, "button" | "input" | "select" | "textarea") {
        apply_system_font(&mut style, true);
    }
    if tag == "b" || tag == "strong" {
        style.font_weight = Some("bold".into());
    }

    style.is_list_item = tag == "li";
    style.display = match tag {
        // Phrasing / inline-level content defaults to inline so a paragraph
        // that mixes these with text stays one inline formatting context that
        // cosmic-text can shape and wrap as a whole, instead of each element
        // becoming its own block box (which forces the flex word-promotion
        // fallback and its fragile one-word-per-line wrapping). Author CSS
        // (e.g. `code{display:block}`) still overrides this in the cascade.
        "span" | "a" | "b" | "i" | "strong" | "em" | "font" | "code" | "small" | "sub" | "sup"
        | "mark" | "abbr" | "cite" | "var" | "dfn" | "kbd" | "samp" | "q" | "time" | "s" | "u"
        | "del" | "ins" | "tt" | "big" | "bdi" | "bdo" | "br" | "wbr" | "data" | "output"
        | "label" | "ruby" | "rt" | "rp" | "picture" | "svg" | "iframe" => Display::Inline,
        "tr" => Display::Flex,
        _ => Display::Block,
    };
    match tag {
        "ruby" => {
            style.ruby_display = crate::RubyDisplay::Container;
            style.text_indent = Some(crate::Dimension::Px(0.0));
        }
        "rb" | "rbc" | "rtc" => style.display = Display::Inline,
        "rt" => {
            style.line_height = Some(crate::LineHeight::Normal);
            style.text_indent = Some(crate::Dimension::Px(0.0));
        }
        "rp" => style.display = Display::None,
        _ => {}
    }
    if tag == "slot" {
        // HTML's UA sheet makes a slot transparent to box generation; its
        // assigned nodes or fallback children participate at the slot's
        // position in the flattened tree. Author `display` declarations may
        // still replace this default through the normal declaration parser.
        style.display = Display::Block;
        style.display_contents = true;
    } else if tag == "center" {
        // Browser UA sheets keep <center> block-level and give it a special
        // inherited text alignment which also centers fixed-width block
        // descendants. Keep that provenance separate from ordinary authored
        // text-align:center.
        style.text_align = Some(taffy::AlignItems::CENTER);
        style.legacy_center = true;
    } else if tag == "head"
        || tag == "script"
        || tag == "style"
        || tag == "title"
        || tag == "meta"
        || tag == "link"
        || tag == "noscript"
        || tag == "template"
        || tag == "desc"
        || tag == "metadata"
        || tag == "option"
        || tag == "optgroup"
        || tag == "source"
        || tag == "track"
        || tag == "param"
        || tag == "area"
    {
        // `noscript` content is only for scripting-disabled agents; with JS on
        // (as here) the parser keeps it as raw text and the browser hides it,
        // so a site's no-JS nav fallback must not paint as literal markup.
        // `template` content is inert and never rendered. svg `title`/`desc`/
        // `metadata` are AX/tooltip metadata, never rendered in flow (an inline
        // <svg> we cannot rasterize would otherwise leak its `<desc>` text).
        // `option`/`optgroup` render only inside the native select popup, so a
        // closed <select> must not paint every option label stacked.
        // `source`/`track`/`param`/`area` are metadata-only children of
        // picture/video/object/map; a `<picture><source width= height=>` must
        // not lay out as a real box (news CDNs put dimensions on `<source>`,
        // which otherwise paints an empty box the size of the image).
        style.display = crate::Display::None;
    } else if tag == "pre" {
        // HTML's UA sheet preserves source whitespace in preformatted blocks.
        style.white_space = Some(crate::WhiteSpace::Pre);
    } else if tag == "body" {
        style.margin = Edges {
            top: 8.0,
            right: 8.0,
            bottom: 8.0,
            left: 8.0,
        };
    } else if tag == "h1" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(2.0));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(0.67));
        style.margin_relative[2] = Some(crate::Dimension::Em(0.67));
    } else if tag == "h2" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(1.5));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(0.83));
        style.margin_relative[2] = Some(crate::Dimension::Em(0.83));
    } else if tag == "h3" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(1.17));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(1.0));
        style.margin_relative[2] = Some(crate::Dimension::Em(1.0));
    } else if tag == "h4" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(1.0));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(1.33));
        style.margin_relative[2] = Some(crate::Dimension::Em(1.33));
    } else if tag == "h5" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(0.83));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(1.67));
        style.margin_relative[2] = Some(crate::Dimension::Em(1.67));
    } else if tag == "h6" {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(0.67));
        style.font_weight = Some("bold".to_string());
        style.margin_relative[0] = Some(crate::Dimension::Em(2.33));
        style.margin_relative[2] = Some(crate::Dimension::Em(2.33));
    } else if matches!(tag, "p" | "dl" | "ul" | "ol" | "menu" | "dir") {
        style.margin_relative[0] = Some(crate::Dimension::Em(1.0));
        style.margin_relative[2] = Some(crate::Dimension::Em(1.0));
        if matches!(tag, "ul" | "menu" | "dir") {
            style.list_style = Some(crate::ListStyle::Disc);
            style.padding.left = 40.0;
        } else if tag == "ol" {
            style.list_style = Some(crate::ListStyle::Decimal);
            style.padding.left = 40.0;
        }
    } else if tag == "hr" {
        apply_inline(&mut style, "display:block;unicode-bidi:isolate;color:gray;border:1px inset;margin:0.5em auto;overflow:hidden");
    } else if tag == "b" || tag == "strong" {
        style.font_weight = Some("bold".to_string());
    } else if tag == "i"
        || tag == "em"
        || tag == "cite"
        || tag == "var"
        || tag == "dfn"
        || tag == "address"
    {
        style.font_style_italic = Some(true);
    } else if tag == "a" {
        style.color = Some(crate::color::CssColor::Rgba([0, 0, 238, 255])); // blue
        style.underline = Some(true); // UA default: links are underlined
    } else if tag == "iframe" {
        // HTML's UA sheet gives frames a two-pixel inset border. The paint
        // and geometry models share the same four-side used state.
        style.border = Edges {
            top: 2.0,
            right: 2.0,
            bottom: 2.0,
            left: 2.0,
        };
        style.border_model.specified_widths = crate::Sides::all(2.0);
        style.border_model.styles = crate::Sides::all(crate::BorderStyle::Inset);
    } else if tag == "button" {
        // HTML buttons are inline-block controls whose anonymous inner
        // content is centered by the browser UA sheet. Keep the atomic outer
        // participation separate from the internal text alignment: authored
        // display/text-align declarations still cascade over both values.
        style.display = Display::Inline;
        style.is_inline_block = true;
        style.text_align = Some(taffy::AlignItems::CENTER);
        style.box_sizing = crate::BoxSizing::BorderBox;
        // Chromium's native button content box keeps one pixel of block-axis
        // and six pixels of inline-axis padding. Framework resets commonly
        // remove the native border/background but intentionally retain this
        // padding; percentage-height icon children therefore resolve against
        // the padded content box (44px border box -> 42px content box).
        style.padding = Edges {
            top: 1.0,
            right: 6.0,
            bottom: 1.0,
            left: 6.0,
        };
    } else if tag == "select" {
        // A closed native select is an atomic inline control. Its option
        // children belong to the popup (and remain display:none in our frame
        // tree); the select itself gets intrinsic geometry and paints the
        // selected label.
        style.display = Display::Inline;
        style.is_inline_block = true;
        style.padding = Edges {
            top: 1.0,
            right: 20.0,
            bottom: 1.0,
            left: 2.0,
        };
        style.border = Edges {
            top: 1.0,
            right: 1.0,
            bottom: 1.0,
            left: 1.0,
        };
        style.border_model.specified_widths = crate::Sides::all(1.0);
        style.border_model.styles = crate::Sides::all(crate::BorderStyle::Solid);
        style.border_model.colors = crate::Sides::all(Some(crate::color::CssColor::Rgba([118, 118, 118, 255])));
        style.border_color = Some(crate::color::CssColor::Rgba([118, 118, 118, 255]));
        style.background_color = Some(crate::color::CssColor::Rgba([255, 255, 255, 255]));
    } else if tag == "input" {
        // Native text controls are atomic inline-level boxes with their own
        // platform font and intrinsic border-box dimensions; they do not
        // inherit the page's font shorthand by default. The declared CSS box
        // remains content-box in standards mode and switches in quirks mode.
        // Size-dependent geometry is resolved after cascading, once the input
        // type and `size` attribute are available (dom::layout_dom).
        style.display = Display::Inline;
        style.is_inline_block = true;
        style.padding = Edges {
            top: 1.0,
            right: 2.0,
            bottom: 1.0,
            left: 2.0,
        };
        style.border = Edges {
            top: 2.0,
            right: 2.0,
            bottom: 2.0,
            left: 2.0,
        };
        style.border_model.specified_widths = crate::Sides::all(2.0);
        style.border_model.styles = crate::Sides::all(crate::BorderStyle::Solid);
        style.border_model.colors = crate::Sides::all(Some(crate::color::CssColor::Rgba([118, 118, 118, 255])));
        style.border_color = Some(crate::color::CssColor::Rgba([118, 118, 118, 255]));
        style.background_color = Some(crate::color::CssColor::Rgba([255, 255, 255, 255]));
    } else if tag == "textarea" {
        // A native textarea is an atomic inline-block control whose
        // intrinsic box comes from rows/cols (resolved in dom.rs once the
        // attributes are readable), not from its text content. Unlike the
        // other controls it keeps its content in the tree (the value is the
        // text child), laid out inside the sized box; line breaks in the
        // value must survive, hence pre-wrap. Chromium defaults the control
        // to the fixed-pitch face and to border-box sizing.
        style.display = Display::Inline;
        style.is_inline_block = true;
        style.font_family = Some("monospace".to_string());
        style.white_space = Some(crate::WhiteSpace::PreWrap);
        style.box_sizing = crate::BoxSizing::BorderBox;
        style.padding = Edges {
            top: 2.0,
            right: 2.0,
            bottom: 2.0,
            left: 2.0,
        };
        style.border = Edges {
            top: 1.0,
            right: 1.0,
            bottom: 1.0,
            left: 1.0,
        };
        style.border_model.specified_widths = crate::Sides::all(1.0);
        style.border_model.styles = crate::Sides::all(crate::BorderStyle::Solid);
        style.border_model.colors = crate::Sides::all(Some(crate::color::CssColor::Rgba([118, 118, 118, 255])));
        style.border_color = Some(crate::color::CssColor::Rgba([118, 118, 118, 255]));
        style.background_color = Some(crate::color::CssColor::Rgba([255, 255, 255, 255]));
    } else if matches!(tag, "table" | "tbody" | "thead" | "tfoot") {
        style.display = Display::Flex;
        style.internal_flex_container = true;
        style.flex_direction = Some(taffy::FlexDirection::Column);
        style.align_items = Some(taffy::AlignItems::STRETCH); // stretch rows to fill table width
                                                              // Rows fill the table width and may shrink below their content's
                                                              // min-content size (the flexbox automatic-minimum-size gotcha), so a
                                                              // width-constrained taxobox contains its content instead of blowing
                                                              // out sideways. (Fully matching CSS auto table layout, where a table
                                                              // grows to fit unshrinkable content, needs real table layout.)
        style.min_width = crate::Dimension::Px(0.0);
        if tag == "table" {
            style.is_table_box = true;
            // Chromium's HTML UA sheet makes the table grid border-box and
            // supplies the traditional two-pixel separate-border spacing.
            // Author declarations and the legacy `cellspacing` hint cascade
            // over these values.
            style.box_sizing = crate::BoxSizing::BorderBox;
            style.border_spacing = Some((2.0, 2.0));
            style.border_collapse = Some(false);
        } else {
            style.table_row_display = Some(match tag {
                "thead" => crate::TableRowDisplay::Header,
                "tfoot" => crate::TableRowDisplay::Footer,
                _ => crate::TableRowDisplay::Group,
            });
            style.width = crate::Dimension::Percent(1.0);
            // The row-group UA rule is the source of the effective default
            // middle alignment; rows and cells inherit it below.
            style.vertical_align = Some(crate::VerticalAlign::Middle);
        }
    } else if tag == "tr" {
        style.table_row_display = Some(crate::TableRowDisplay::Row);
        style.internal_flex_container = true;
        // Rows fill the table width and can shrink below content min-content;
        // this is exactly why Wikipedia's own responsive CSS uses
        // `tr{min-width:100%}`. `align-items:stretch` alone did not pin them
        // once a cell's content (a 250px no-wrap widget) exceeded the box.
        style.min_width = crate::Dimension::Px(0.0);
        style.width = crate::Dimension::Percent(1.0);
    } else if tag == "td" || tag == "th" {
        style.display = Display::Flex;
        style.internal_flex_container = true;
        style.is_table_cell_box = true;
        style.flex_direction = Some(taffy::FlexDirection::Column);
        style.align_items = Some(taffy::AlignItems::FLEX_START);
        style.padding = Edges {
            top: 1.0,
            right: 1.0,
            bottom: 1.0,
            left: 1.0,
        };
        style.min_width = crate::Dimension::Px(0.0);
        if tag == "th" {
            style.font_weight = Some("bold".to_string());
        }
    } else if tag == "img" {
        // Images are inline-level replaced elements by default. Replacement
        // already makes the box atomic; `is_inline_block` is reserved for an
        // authored inline-block outer display and native controls. Chromium's
        // UA sheet does not impose a responsive max-width: author/reset CSS
        // must opt into that. A synthetic `max-width:100%` here distorts
        // deliberately oversized art whose height and intrinsic ratio
        // establish its width.
        style.display = Display::Inline;
    }
    style
}

pub fn apply_inline(style: &mut LayoutStyle, css: &str) {
    let (normal, important) = partition_style_rule(css);
    let inherited_scheme = style.color_scheme_dark;
    apply_color_scheme_declarations_from(style, &normal, inherited_scheme);
    apply_color_scheme_declarations_from(style, &important, inherited_scheme);
    apply_declarations_with_locked_color_scheme(style, &normal);
    apply_declarations_with_locked_color_scheme(style, &important);
}

/// Split a declaration block into normal and `!important` declarations while
/// preserving source order inside each priority. The returned declarations
/// have the priority marker removed, ready for the computed-style pass.
pub(crate) fn partition_declarations(css: &str) -> (String, String) {
    partition_block(css, false)
}

pub(crate) fn partition_style_rule(css: &str) -> (String, String) {
    partition_block(css, true)
}

fn partition_block(css: &str, rule: bool) -> (String, String) {
    let mut normal = String::new();
    let mut important = String::new();
    for raw in split_declarations(css) {
        let decl = raw.trim();
        if decl.is_empty() {
            continue;
        }
        let Some((name, value)) = declaration_parts(decl) else {
            continue;
        };
        let mut value = value.trim();
        let mut is_important = false;
        if let Some(bang) = value.rfind('!') {
            if value[bang + 1..].trim().eq_ignore_ascii_case("important") {
                value = value[..bang].trim_end();
                is_important = true;
            }
        }
        if rule && value.eq_ignore_ascii_case("revert-rule") {
            let remove = |block: &mut String| {
                let mut kept = String::new();
                for decl in split_declarations(block) {
                    let Some((key, _)) = declaration_parts(decl) else { continue };
                    if !(if key.starts_with("--") { key == name } else { key.eq_ignore_ascii_case(&name) }) {
                        kept.push_str(decl);
                        kept.push(';');
                    }
                }
                *block = kept;
            };
            remove(&mut normal);
            if is_important { remove(&mut important); }
            continue;
        }
        let out = if is_important {
            &mut important
        } else {
            &mut normal
        };
        if matches!(name, std::borrow::Cow::Owned(_)) {
            cssparser::serialize_identifier(&name, out).unwrap();
        } else { out.push_str(&name); }
        out.push(':');
        out.push_str(value);
        out.push(';');
    }
    (normal, important)
}

/// Apply only `color-scheme` from a declaration list. The stylesheet cascade
/// runs this over every matching block before resolving color-valued
/// declarations, because `light-dark()` selects from the element's final used
/// scheme regardless of whether `color-scheme` appears before or after the
/// color in source order.
pub(crate) fn apply_color_scheme_declarations_from(
    style: &mut LayoutStyle,
    css: &str,
    inherited_scheme: bool,
) {
    for raw in split_declarations(css) {
        let Some((name, value)) = declaration_parts(raw) else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("color-scheme") {
            apply_color_scheme(style, value.trim(), inherited_scheme);
        }
    }
}

pub(crate) fn apply_declarations_with_locked_color_scheme(style: &mut LayoutStyle, css: &str) {
    for raw in split_declarations(css) {
        let decl = raw.trim();
        if decl.is_empty() {
            continue;
        }
        let Some((name, value)) = declaration_parts(decl) else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        if name != "color-scheme" {
            apply_value(style, &name, value.trim());
        }
    }
}

pub(crate) fn apply_animation_declarations(style: &mut LayoutStyle, css: &str) {
    for raw in split_declarations(css) {
        let Some((name, value)) = declaration_parts(raw) else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        // display:none determines whether a CSS animation can exist, even
        // when an important declaration overrides the normal display value.
        if name == "display" || name == "animation" || name.starts_with("animation-") {
            apply_value(style, &name, value.trim());
        }
    }
}

/// Apply one already-cascaded keyframe declaration through the ordinary
/// computed-style parser. The animation sampler deliberately reuses this
/// path instead of maintaining a second, subtly different value parser.
pub(crate) fn apply_animation_property_value(style: &mut LayoutStyle, name: &str, value: &str) {
    apply_value(style, name, value);
}

fn apply_color_scheme(style: &mut LayoutStyle, value: &str, inherited_scheme: bool) {
    let tokens: Vec<String> = value
        .split_whitespace()
        .map(|token| token.to_ascii_lowercase())
        .collect();
    if tokens
        .iter()
        .any(|token| token == "inherit" || token == "unset")
    {
        style.color_scheme_dark = inherited_scheme;
        return;
    }
    if tokens
        .iter()
        .any(|token| matches!(token.as_str(), "initial" | "revert" | "revert-layer"))
    {
        style.color_scheme_dark = false;
        return;
    }
    // The current browser/user preference is light. A scheme list that admits
    // light therefore uses light; a dark-only list uses dark. `normal`,
    // initial/revert, and malformed values retain the default/inherited light
    // behavior used by this compact computed-style model.
    if tokens.iter().any(|token| token == "light") || tokens.iter().any(|token| token == "normal") {
        style.color_scheme_dark = false;
    } else if tokens.iter().any(|token| token == "dark") {
        style.color_scheme_dark = true;
    }
}

pub fn declaration_parts(css: &str) -> Option<(std::borrow::Cow<'_, str>, &str)> {
    let (raw_name, value) = css.split_once(':')?;
    let name = raw_name.trim();
    if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return Some((std::borrow::Cow::Borrowed(name), value));
    }
    let mut tokens = cssparser::ParserInput::new(css);
    let mut p = cssparser::Parser::new(&mut tokens);
    let name = p.expect_ident_cloned().ok()?;
    p.expect_colon().ok()?;
    Some((std::borrow::Cow::Owned(name.to_string()), &css[p.position().byte_index()..]))
}

/// Split a declaration list on top-level semicolons, respecting `url(...)`
/// and quoted strings. A data: URI (`url(data:image/svg+xml;utf8,...)`, an
/// extremely common way to inline small icon SVGs) or a quoted string
/// (`content: "a; b"`) routinely contains a literal semicolon that is not a
/// declaration separator; splitting on every `;` blindly corrupts the
/// declaration into two malformed halves and silently drops it.
pub(crate) fn split_declarations(css: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut start = 0;
    for (i, c) in css.char_indices() {
        if escaped { escaped = false; continue; }
        if c == '\\' { escaped = true; continue; }
        if let Some(q) = in_quote {
            if c == q {
                in_quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => in_quote = Some(c),
            // Track `{...}` too: once @layer bodies are admitted, CSS-nested
            // rules (`&:hover{a:b}`, nested @media) appear inside declaration
            // lists. Keeping a nested block as one chunk makes it a single
            // unparseable declaration that is dropped, rather than leaking its
            // inner declarations into the parent rule at the first `;`.
            '(' | '{' => depth += 1,
            ')' | '}' => depth = (depth - 1).max(0),
            ';' if depth == 0 => {
                parts.push(&css[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&css[start..]);
    parts
}

/// Declarations that cannot change CSSOM View box metrics. `transform` is
/// here because it moves visual rectangles only; the rest are paint-only (or
/// stacking/blending) properties that never resize or reposition a box.
/// `filter` and `backdrop-filter` establish containing blocks for fixed
/// descendants; `visibility: collapse` can change table and flex layout.
fn is_paint_only_property(name: &str) -> bool {
    [
        "transform",
        "-webkit-transform",
        "opacity",
        "color",
        "background-color",
        "background-image",
        "background-position",
        "background-repeat",
        "background-size",
        "background-attachment",
        "background-blend-mode",
        "box-shadow",
        "text-shadow",
        "mix-blend-mode",
        "outline-color",
        "outline-style",
        "outline-offset",
        "text-decoration-color",
        "caret-color",
        "accent-color",
    ]
    .iter()
    .any(|paint_only| name.eq_ignore_ascii_case(paint_only))
}

/// Whether an inline-style edit can leave CSSOM View's untransformed box
/// metrics intact. This is deliberately narrower than "paint only": callers
/// use it only for `client*`/`offset*`, while transformed visual rectangles
/// still force an exact render. Comparing every other declaration in source
/// order keeps shorthands, custom properties, priorities, and duplicate
/// declarations conservative without maintaining a second CSS cascade.
/// `same_faces` compares two `font-family` values.
pub(crate) fn inline_style_change_preserves_box_metrics(
    old: Option<&str>,
    new: Option<&str>,
    same_faces: impl Fn(&str, &str) -> bool,
) -> bool {
    fn next_layout_declaration<'a>(
        declarations: &mut impl Iterator<Item = &'a str>,
    ) -> Option<(&'a str, &'a str)> {
        loop {
            let raw = declarations.next()?;
            let Some((name, value)) = raw.trim().split_once(':') else {
                continue;
            };
            let name = name.trim();
            if is_paint_only_property(name) {
                continue;
            }
            return Some((name, value.trim()));
        }
    }

    let mut old = old.into_iter().flat_map(split_declarations);
    let mut new = new.into_iter().flat_map(split_declarations);
    loop {
        match (
            next_layout_declaration(&mut old),
            next_layout_declaration(&mut new),
        ) {
            (Some((old_name, old_value)), Some((new_name, new_value)))
                if old_name.eq_ignore_ascii_case(new_name)
                    && (old_value == new_value
                        || old_name.eq_ignore_ascii_case("font-family") && same_faces(old_value, new_value)) => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}



#[derive(Clone, Copy)]
struct ParsedOverflowAxis {
    specified: u8,
    inherit: bool,
}

const OVERFLOW_VISIBLE: u8 = 0;
const OVERFLOW_CLIP: u8 = 1;
const OVERFLOW_HIDDEN: u8 = 2;
const OVERFLOW_SCROLL: u8 = 3;
const OVERFLOW_AUTO: u8 = 4;

fn parse_overflow_axis(value: &str) -> Option<ParsedOverflowAxis> {
    let lower = value.trim().to_ascii_lowercase();
    let (specified, inherit) = match lower.as_str() {
        "visible" => (OVERFLOW_VISIBLE, false),
        "clip" => (OVERFLOW_CLIP, false),
        "hidden" => (OVERFLOW_HIDDEN, false),
        "scroll" => (OVERFLOW_SCROLL, false),
        "auto" | "overlay" => (OVERFLOW_AUTO, false),
        "inherit" => (OVERFLOW_VISIBLE, true),
        "initial" | "unset" | "revert" | "revert-layer" => (OVERFLOW_VISIBLE, false),
        _ => return None,
    };
    Some(ParsedOverflowAxis { specified, inherit })
}

fn parse_overflow_declaration(
    name: &str,
    value: &str,
) -> Option<(Option<ParsedOverflowAxis>, Option<ParsedOverflowAxis>)> {
    match name {
        "overflow-x" => Some((Some(parse_overflow_axis(value)?), None)),
        "overflow-y" => Some((None, Some(parse_overflow_axis(value)?))),
        "overflow" => {
            let values = split_ws_paren(value);
            if values.is_empty() || values.len() > 2 {
                return None;
            }
            // CSS-wide keywords apply to the whole shorthand and cannot be
            // mixed with another component.
            let first = parse_overflow_axis(values[0])?;
            if first.inherit
                || matches!(
                    values[0].to_ascii_lowercase().as_str(),
                    "initial" | "unset" | "revert" | "revert-layer"
                )
            {
                return (values.len() == 1).then_some((Some(first), Some(first)));
            }
            let second = if let Some(value) = values.get(1) {
                let parsed = parse_overflow_axis(value)?;
                if parsed.inherit
                    || matches!(
                        value.to_ascii_lowercase().as_str(),
                        "initial" | "unset" | "revert" | "revert-layer"
                    )
                {
                    return None;
                }
                parsed
            } else {
                first
            };
            Some((Some(first), Some(second)))
        }
        _ => None,
    }
}

pub(crate) fn computed_overflow_axes(style: &LayoutStyle) -> (u8, u8) {
    let mut computed_x = style.overflow_specified_x;
    let mut computed_y = style.overflow_specified_y;
    if computed_x <= OVERFLOW_CLIP && computed_y > OVERFLOW_CLIP {
        computed_x = if computed_x == OVERFLOW_VISIBLE {
            OVERFLOW_AUTO
        } else {
            OVERFLOW_HIDDEN
        };
    }
    if computed_y <= OVERFLOW_CLIP && computed_x > OVERFLOW_CLIP {
        computed_y = if computed_y == OVERFLOW_VISIBLE {
            OVERFLOW_AUTO
        } else {
            OVERFLOW_HIDDEN
        };
    }
    (computed_x, computed_y)
}

pub(crate) fn wheel_axes(style: &LayoutStyle) -> (bool, bool) {
    let (x, y) = computed_overflow_axes(style);
    let enabled = |axis| matches!(axis, OVERFLOW_SCROLL | OVERFLOW_AUTO)
        || (style.overflow_propagated_to_viewport && axis == OVERFLOW_VISIBLE);
    (enabled(x), enabled(y))
}

pub(crate) fn recompute_overflow(style: &mut LayoutStyle) {
    // CSS Overflow computed-value coupling: if exactly one axis is scrollable,
    // `visible` on the other computes to `auto` and `clip` computes to
    // `hidden`. A clip/visible pair remains genuinely axis-specific.
    let (computed_x, computed_y) = computed_overflow_axes(style);
    style.overflow_clip_x = computed_x != OVERFLOW_VISIBLE;
    style.overflow_clip_y = computed_y != OVERFLOW_VISIBLE;
    style.overflow_scroll_x = computed_x > OVERFLOW_CLIP;
    style.overflow_scroll_y = computed_y > OVERFLOW_CLIP;
    style.overflow_hidden = style.overflow_clip_x || style.overflow_clip_y;
    style.overflow_scroll_container = style.overflow_scroll_x || style.overflow_scroll_y;
}

fn parse_font_variation_settings(value: &str) -> Option<Vec<crate::FontVariationSetting>> {
    font_variation_settings_in(value, Default::default())
}

pub(crate) fn font_variation_settings_in(value: &str, lengths: crate::color::ColorLengths) -> Option<Vec<crate::FontVariationSetting>> {
    let mut input = cssparser::ParserInput::new(value.trim());
    let mut parser = cssparser::Parser::new(&mut input);
    if parser.is_exhausted() {
        return None;
    }

    // A map both implements CSS's "last duplicate wins" rule and gives the
    // inline engine a stable tag order independent of author ordering.
    let mut settings = BTreeMap::new();
    loop {
        let tag = parser.expect_string_cloned().ok()?;
        let bytes = tag.as_bytes();
        if bytes.len() != 4 || !bytes.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
            return None;
        }
        let value = parse_font_variation_number_in(&mut parser, lengths)?;
        if !value.is_finite() {
            return None;
        }
        let tag = [bytes[0], bytes[1], bytes[2], bytes[3]];
        // Keep numerically equivalent signed zeroes canonical for stable cache
        // keys later in the shaping and rasterization pipeline.
        settings.insert(tag, if value == 0.0 { 0.0 } else { value });
        if parser.is_exhausted() {
            break;
        }
        parser.expect_comma().ok()?;
        if parser.is_exhausted() {
            return None;
        }
    }
    Some(
        settings
            .into_iter()
            .map(|(tag, value)| crate::FontVariationSetting { tag, value })
            .collect(),
    )
}

fn parse_font_variation_number(parser: &mut cssparser::Parser<'_, '_>) -> Option<f32> {
    parse_font_variation_number_in(parser, Default::default())
}

fn parse_font_variation_number_in(parser: &mut cssparser::Parser<'_, '_>, lengths: crate::color::ColorLengths) -> Option<f32> {
    if let Ok(value) = parser.try_parse(|input| input.expect_number()) {
        return value.is_finite().then_some(value);
    }
    parser.skip_whitespace();
    let start = parser.position();
    let cssparser::Token::Function(_) = parser.next().ok()? else { return None };
    parser.parse_nested_block(|q| {
        while q.next_including_whitespace_and_comments().is_ok() {}
        Ok::<_, cssparser::ParseError<'_, ()>>(())
    }).ok()?;
    let expression = parser.slice_from(start);
    crate::color::numeric_in(expression, lengths).and_then(|(v, percent)| (!percent).then_some(v))
}

fn blend_keyword(value: &str) -> Option<&'static str> {
    ["normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge",
        "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue",
        "saturation", "color", "luminosity", "plus-lighter"]
        .into_iter().find(|keyword| value.trim().eq_ignore_ascii_case(keyword))
}

pub(crate) fn css_opacity(value: &str) -> Option<f32> {
    crate::color::opacity(value).map(|(number, _)| number)
}

pub(crate) const POINTER_EVENTS: [&str; 11] = ["auto", "none", "bounding-box", "visiblepainted", "visiblefill", "visiblestroke", "visible", "painted", "fill", "stroke", "all"];

pub(crate) fn svg_css_presentation_attribute(name: &str) -> bool {
    matches!(
        name,
        "alignment-baseline"
            | "baseline-shift"
            | "buffered-rendering"
            | "clip"
            | "clip-path"
            | "clip-rule"
            | "color"
            | "color-interpolation"
            | "color-interpolation-filters"
            | "color-rendering"
            | "cursor"
            | "direction"
            | "display"
            | "dominant-baseline"
            | "fill"
            | "fill-opacity"
            | "fill-rule"
            | "filter"
            | "flood-color"
            | "flood-opacity"
            | "font-family"
            | "font-size"
            | "font-stretch"
            | "font-style"
            | "font-variant"
            | "font-weight"
            | "image-rendering"
            | "letter-spacing"
            | "lighting-color"
            | "marker-end"
            | "marker-mid"
            | "marker-start"
            | "mask"
            | "mask-type"
            | "opacity"
            | "overflow"
            | "paint-order"
            | "pointer-events"
            | "shape-rendering"
            | "stop-color"
            | "stop-opacity"
            | "stroke"
            | "stroke-dasharray"
            | "stroke-dashoffset"
            | "stroke-linecap"
            | "stroke-linejoin"
            | "stroke-miterlimit"
            | "stroke-opacity"
            | "stroke-width"
            | "text-anchor"
            | "text-decoration"
            | "text-rendering"
            | "transform-origin"
            | "unicode-bidi"
            | "vector-effect"
            | "visibility"
            | "word-spacing"
            | "writing-mode"
            | "x"
            | "y"
            | "cx"
            | "cy"
            | "r"
            | "rx"
            | "ry"
            | "width"
            | "height"
    )
}

fn canonical_property_name(name: &str) -> &str {
    properties::canonical(name)
}

pub(crate) fn computed_display(style: &crate::LayoutStyle) -> &'static str {
    let active_webkit_clamp = style.webkit_box_display.is_some()
        && style.webkit_box_orient_vertical
        && style.webkit_line_clamp.is_some();
    if style.is_list_item && style.display != crate::Display::None {
        return match (style.display == crate::Display::Inline,style.flow_root) {
            (true,true) => "inline flow-root list-item", (true,false) => "inline list-item",
            (false,true) => "flow-root list-item", (false,false) => "list-item",
        };
    }
    if let Some(role) = style.display_role { return role; }
    if style.is_table_box { return if style.is_inline_block { "inline-table" } else { "table" }; }
    if style.is_table_cell_box { return "table-cell"; }
    if style.flow_root && !style.is_inline_block && style.display == crate::Display::Block { return "flow-root"; }
    if style.display_contents {
        "contents"
    } else if style.display == crate::Display::None {
        "none"
    } else if let Some(display) = style.ruby_display.css() {
        display
    } else if let Some(display) = style.table_row_display {
        match display {
            crate::TableRowDisplay::Row => "table-row",
            crate::TableRowDisplay::Group => "table-row-group",
            crate::TableRowDisplay::Header => "table-header-group",
            crate::TableRowDisplay::Footer => "table-footer-group",
        }
    } else if active_webkit_clamp && style.webkit_box_display == Some(false) {
        "flow-root"
    } else if style.webkit_box_display == Some(false) && !active_webkit_clamp {
        "-webkit-box"
    } else if style.webkit_box_display == Some(true) && !active_webkit_clamp {
        "-webkit-inline-box"
    } else if style.internal_flex_container {
        "block"
    } else {
        match (style.display, style.is_inline_block) {
            (crate::Display::Flex, true) => "inline-flex",
            (crate::Display::Grid, true) => "inline-grid",
            (crate::Display::Block | crate::Display::Inline, true) => "inline-block",
            (crate::Display::Flex, false) => "flex",
            (crate::Display::Grid, false) => "grid",
            (crate::Display::Inline, false) => "inline",
            _ => "block",
        }
    }
}


pub(crate) fn apply_value(style: &mut LayoutStyle, name: &str, value: &str) {
    let name = canonical_property_name(name);
    if name == "all" {
        if ["initial", "inherit", "unset"].iter().any(|keyword| value.eq_ignore_ascii_case(keyword)) {
            for &property in supported_property_names() {
                if is_computed_longhand(property) && !matches!(property, "direction" | "unicode-bidi") && canonical_property_name(property) == property {
                    apply_value(style, property, value);
                }
            }
        }
        return;
    }
    if transform_inheritance::defer(style, name, value) { return; }
    let value = if value.eq_ignore_ascii_case("unset") { transform_inheritance::initial(name).unwrap_or(value) } else { value };
    let value = if value.eq_ignore_ascii_case("initial")
        || (name.starts_with("grid") && value.eq_ignore_ascii_case("unset")) {
        properties::initial_value(name).unwrap_or(value)
    } else { value };
    if matches!(name, "grid-area" | "grid-row" | "grid-column") && (value.contains('(') || style.pending_math.is_some()) {
        let value = if matches!(value, "initial" | "unset" | "revert" | "revert-layer") { "auto" } else { value };
        let Some(css) = cssom::grid_declaration(name, value) else { return };
        let parts = split_top_level(&css, '/');
        let first = parts[0].trim();
        if name == "grid-area" {
            let edges = grid_area_edges(&parts);
            style.grid_area_name = (parts.len() == 1 && is_grid_custom_ident(first)).then(|| first.into());
            for (name, edge) in ["grid-row-start", "grid-column-start", "grid-row-end", "grid-column-end"].into_iter().zip(edges) {
                apply_value(style, name, edge);
            }
        } else {
            let (start, end) = if name == "grid-row" { ("grid-row-start", "grid-row-end") } else { ("grid-column-start", "grid-column-end") };
            apply_value(style, start, first);
            apply_value(style, end, parts.get(1).map_or_else(|| grid_area_omitted_side(first), |s| s.trim()));
        }
        return;
    }
    if !math::allows_numeric_literal(name, value) { return; }
    let normalized;
    let scalar = if transform_metrics::uses_font_metrics(name, value) { None } else { math::computed_scalar(name, value) };
    let value = match scalar {
        Some(Ok(css)) if math::contains_function(&css) => {
            std::sync::Arc::make_mut(style.pending_math.get_or_insert_with(Default::default))
                .insert(name.to_owned(), value.to_owned());
            return;
        }
        Some(Ok(css)) => { normalized = css; normalized.as_str() }
        Some(Err(())) => return,
        None => value,
    };
    if let Some(pending) = &mut style.pending_math {
        if pending.contains_key(name) && supports_declaration(name, value) {
            std::sync::Arc::make_mut(pending).remove(name);
            if pending.is_empty() { style.pending_math = None; }
        }
    }
    apply_resolved_value(style, name, value);
}

fn update_background_layer_geometry(style: &mut LayoutStyle) {
    if let Some(image) = &style.background_image_css {
        if image_values::uses_layer_geometry(style) {
            if style.background_images.is_some() { return; }
            style.background_images =
                image_values::sources(image, style);
        } else if style.background_images.as_deref().is_some_and(|layers| !layers.iter().any(|s|
            matches!(s, image_values::ImageSource::Gradient(_))))
            && !image_values::needs_layer(image, image_values::selected_image(image, style.image_device_scale).as_ref())
            && split_top_level(image, ',').len() == 1
        {
            style.background_images = None;
        }
    }
}

fn apply_resolved_value(style: &mut LayoutStyle, name: &str, value: &str) {
    if name.starts_with("corner-") {
        let lower = value.trim().to_ascii_lowercase();
        let value = if matches!(lower.as_str(), "unset" | "initial" | "revert" | "revert-layer") { "round" } else { &lower };
        border_shape::apply_corner(style, name, value);
        return;
    }
    if matches!(name, "background" | "background-image" | "mask-image" | "border-image-source" | "box-shadow") {
        style.image_uses_line_units |= image_values::may_use_line_units(value);
    }
    if logical_flow::apply(style, name, value) { return; }
    if scroll_snap::edges(name).is_some() { scroll_snap::apply_edges(style, name, value); return; }
    if name.starts_with("contain-intrinsic-") {
        intrinsic_size::apply(style, name, value);
        return;
    }
    let inherited_bit = match name { "order" => 16, "position" => 32, "z-index" => 64, _ => 0 };
    if inherited_bit != 0 {
        if value.eq_ignore_ascii_case("inherit") { style.inherited_layout_properties |= inherited_bit; return; }
        if !supports_declaration(name, value) { return; }
        style.inherited_layout_properties &= !inherited_bit;
    }
    if let Some(property) = longhands::property(name) {
        longhands::apply(style, property, value);
        return;
    }
    if value.eq_ignore_ascii_case("inherit") {
        let bit = match name {
            "clip-path" | "-webkit-clip-path" => image_values::CLIP_SOURCE,
            "mask-image" | "-webkit-mask-image" => image_values::MASK_SOURCE,
            "background-image" => image_values::BACKGROUND_SOURCE,
            "border-image-source" => image_values::BORDER_SOURCE,
            _ => 0,
        };
        if bit != 0 { style.inherited_image_sources |= bit; return; }
    }
    let value = match name {
        "order" if matches!(value, "initial" | "unset" | "revert" | "revert-layer") => "0",
        "position" if matches!(value, "initial" | "unset" | "revert" | "revert-layer") => "static",
        "background-image" | "mask-image" | "-webkit-mask-image" | "border-image-source" | "clip-path" | "-webkit-clip-path"
            if matches!(value.trim(), "initial" | "unset" | "revert" | "revert-layer") => "none",
        "filter" | "backdrop-filter" | "-webkit-backdrop-filter"
            if matches!(value.trim(), "initial" | "unset" | "revert" | "revert-layer") => "none",
        _ => value,
    };
    if decoration::is_radius(name) {
        decoration::apply_radius(style, name, value);
        return;
    }
    if let Some((property, initial)) = decoration::property(name) {
        let lower = value.trim().to_ascii_lowercase();
        let normalized = match lower.as_str() {
            "unset"
                if matches!(
                    property,
                    "image-orientation" | "image-rendering" | "mask-type" | "clip-rule"
                ) =>
            {
                Some("inherit".into())
            }
            "initial" | "unset" | "revert" | "revert-layer" => Some(initial.into()),
            "inherit" => Some(lower),
            _ if matches!(property, "shape-outside" | "border-shape") => decoration::serialize(property, value.trim(), None),
            _ => decoration::serialize(property, &lower, None),
        };
        let Some(normalized) = normalized else { return };
        style.image_uses_line_units |= image_values::may_use_line_units(&normalized);
        if normalized != initial
            || matches!(
                property,
                "image-rendering" | "image-orientation" | "clip-rule" | "mask-type"
            )
        {
            let values = style.image_longhands.get_or_insert_with(Default::default);
            std::sync::Arc::make_mut(values).insert(property, normalized);
        } else if let Some(values) = &mut style.image_longhands {
            std::sync::Arc::make_mut(values).remove(property);
        }
    }
    if name.starts_with("animation") {
        crate::css::animation_controls::note_inheritance(style, name, value);
        apply_animation_lists(style, name, value);
    }
    match name {
        "writing-mode" => {
            match value.trim().to_ascii_lowercase().as_str() {
                "initial" | "revert" | "revert-layer" => style.writing_mode = Some(crate::WritingMode::HorizontalTb),
                "unset" | "inherit" => style.writing_mode = None,
                v => if let Some(mode) = crate::WritingMode::parse(v) { style.writing_mode = Some(mode); },
            }
            logical_flow::resolve(style);
            resolve_logical_borders(style);
        }
        "direction" => {
            match value.trim().to_ascii_lowercase().as_str() {
                "ltr" | "initial" | "revert" | "revert-layer" => {
                    style.direction = Some(taffy::Direction::Ltr);
                }
                "rtl" => style.direction = Some(taffy::Direction::Rtl),
                "inherit" | "unset" => style.direction = None,
                _ => return,
            }
            logical_flow::resolve(style);
            resolve_logical_borders(style);
        }
        "display" => {
            let authored = value.trim().to_ascii_lowercase();
            if authored == "revert-layer" { return; }
            let canonical = display::specified(&authored);
            let value = canonical.unwrap_or(&authored);
            let ruby = crate::RubyDisplay::parse(value);
            if canonical.is_some() || matches!(value,"inherit" | "unset" | "initial" | "revert" | "revert-layer") {
                style.is_list_item = value.ends_with("list-item");
                style.display_role = match value {
                    "ruby" | "block ruby" | "ruby-text" | "table-caption" | "table-column" | "table-column-group" => canonical,
                    _ => None,
                };
                style.internal_flex_container = false;
                style.is_table_box = false;
                style.is_table_cell_box = false;
                style.table_row_display = None;
                style.ruby_display = ruby.unwrap_or_default();
                style.is_inline_block = false;
                style.flow_root = false;
                style.display_contents = false;
                style.display_inherit = false;
                style.webkit_box_display = None;
            }
            match value {
                _ if ruby.is_some() => {
                    style.display = if ruby == Some(crate::RubyDisplay::Block) { Display::Block } else { Display::Inline };
                }
                "math" | "inline list-item" => style.display = crate::Display::Inline,
                "block math" | "table-caption" | "table-column" | "table-column-group" | "list-item" => style.display = crate::Display::Block,
                "flow-root list-item" => { style.display = crate::Display::Block; style.flow_root = true; }
                "inline flow-root list-item" => { style.display = crate::Display::Inline; style.flow_root = true; style.is_inline_block = true; }
                "none" => style.display = crate::Display::None,
                "flex" => style.display = crate::Display::Flex,
                "inline-flex" => {
                    style.display = crate::Display::Flex;
                    style.is_inline_block = true;
                }
                "inline" => style.display = crate::Display::Inline,
                "inline-block" => {
                    style.display = crate::Display::Inline;
                    style.is_inline_block = true;
                }
                "grid" => style.display = crate::Display::Grid,
                "inline-grid" => {
                    style.display = crate::Display::Grid;
                    style.is_inline_block = true;
                }
                "block" => style.display = crate::Display::Block,
                "flow-root" => {
                    style.display = crate::Display::Block;
                    style.flow_root = true;
                }
                // Taffy has no table formatting mode. Preserve the important
                // outer-display and BFC semantics instead of ignoring these
                // values and retaining a stale earlier `display` winner.
                // Native HTML tables still take the dedicated table builder.
                "table" => {
                    style.display = crate::Display::Block;
                    style.flow_root = true;
                    style.is_table_box = true;
                }
                "inline-table" => {
                    style.display = crate::Display::Inline;
                    style.is_inline_block = true;
                    style.flow_root = true;
                    style.is_table_box = true;
                }
                "table-row" | "table-row-group" | "table-header-group" | "table-footer-group" => {
                    style.table_row_display = Some(match value {
                        "table-row" => crate::TableRowDisplay::Row,
                        "table-header-group" => crate::TableRowDisplay::Header,
                        "table-footer-group" => crate::TableRowDisplay::Footer,
                        _ => crate::TableRowDisplay::Group,
                    });
                    style.display = crate::Display::Block;
                }
                "table-cell" => {
                    // A table cell establishes an internal flow container. A
                    // column flexbox is our cell-content wrapper stand-in; it
                    // is marked internal so descendants do not become CSS flex
                    // items and the table grid owns the cell's inline size.
                    style.display = crate::Display::Flex;
                    style.internal_flex_container = true;
                    style.flex_direction = Some(taffy::FlexDirection::Column);
                    style.align_items = Some(taffy::AlignItems::FLEX_START);
                    style.is_table_cell_box = true;
                }
                "-webkit-box" => {
                    // The unclamped legacy display is an old flexbox. When it
                    // forms a vertical line-clamp root, the post-declaration
                    // adjustment below converts it to a flow-root just as
                    // Blink and Gecko do at computed-value time.
                    style.display = crate::Display::Flex;
                    style.webkit_box_display = Some(false);
                }
                "-webkit-inline-box" => {
                    style.display = crate::Display::Flex;
                    style.is_inline_block = true;
                    style.webkit_box_display = Some(true);
                }
                "contents" => {
                    // `display:contents` can override an earlier `display:none`
                    // in the cascade (responsive desktop/mobile wrappers do
                    // this constantly). It suppresses only this element's box;
                    // its children remain generated and are flattened into the
                    // parent formatting context.
                    style.display = crate::Display::Block;
                    style.display_contents = true;
                }
                "inherit" => {
                    // Keep a valid initial-display placeholder until the
                    // parent computed style is available. The top-down pass
                    // copies the parent's outer and inner display provenance,
                    // but never its engine-only native-layout flags.
                    style.display = crate::Display::Inline;
                    style.display_inherit = true;
                }
                "initial" | "unset" => {
                    // `display` is not inherited and its CSS initial value is
                    // `inline`, independent of the element's HTML UA display.
                    style.display = crate::Display::Inline;
                }
                _ => {}
            }
        }
        "container-type" => {
            if value.eq_ignore_ascii_case("inherit") {
                style.container_type = crate::ContainerType::Normal;
                style.container_type_inherit = true;
            } else if let Some(kind) = parse_container_type(value) {
                style.container_type = kind;
                style.container_type_inherit = false;
            }
        }
        "container-name" => {
            if value.eq_ignore_ascii_case("inherit") {
                style.container_names.clear();
                style.container_names_inherit = true;
            } else if let Some(names) = parse_container_names(value) {
                style.container_names = names;
                style.container_names_inherit = false;
            }
        }
        "container" => {
            if value.eq_ignore_ascii_case("inherit") {
                style.container_names.clear();
                style.container_type = crate::ContainerType::Normal;
                style.container_names_inherit = true;
                style.container_type_inherit = true;
            } else if let Some((names, kind)) = parse_container_shorthand(value) {
                style.container_names = names;
                style.container_type = kind;
                style.container_names_inherit = false;
                style.container_type_inherit = false;
            }
        }
        "width" | "inline-size" => flow_size::apply(style,0,name.ends_with("size"),value),
        "height" | "block-size" => flow_size::apply(style,1,name.ends_with("size"),value),
        "box-sizing" => {
            let value = value.trim();
            style.box_sizing = if value.eq_ignore_ascii_case("border-box") {
                crate::BoxSizing::BorderBox
            } else if value.eq_ignore_ascii_case("content-box") {
                crate::BoxSizing::ContentBox
            } else if value.eq_ignore_ascii_case("initial")
                || value.eq_ignore_ascii_case("unset")
                || value.eq_ignore_ascii_case("revert")
                || value.eq_ignore_ascii_case("revert-layer")
            {
                // `box-sizing` is not inherited, so both its initial value and
                // `unset` compute to content-box. The compact cascade cannot
                // recover a declaration from a lower origin/layer after it has
                // applied an author winner; consistently with the other
                // non-inherited properties here, approximate both revert
                // forms with the initial value rather than retaining an
                // earlier declaration from the same author origin.
                crate::BoxSizing::ContentBox
            } else if value.eq_ignore_ascii_case("inherit") {
                // Preserve the specified inherit marker until the DOM's
                // top-down computed-style pass can resolve it from the parent.
                crate::BoxSizing::Inherit
            } else {
                style.box_sizing
            };
        }
        "min-width" | "min-inline-size" => flow_size::apply(style,2,name.ends_with("size"),value),
        "min-height" | "min-block-size" => flow_size::apply(style,3,name.ends_with("size"),value),
        "max-width" | "max-inline-size" => flow_size::apply(style,4,name.ends_with("size"),value),
        "max-height" | "max-block-size" => flow_size::apply(style,5,name.ends_with("size"),value),
        "aspect-ratio" => {
            if let Some(ratio) = aspect_ratio::AspectRatio::parse(value) { ratio.apply(style); }
            else if matches!(value, "initial" | "unset" | "revert" | "revert-layer") {
                aspect_ratio::AspectRatio::default().apply(style);
            }
        }
        "margin" => apply_margin_shorthand(style, value),
        "margin-top" => set_margin_side(style, 0, value),
        "margin-right" => set_margin_side(style, 1, value),
        "margin-bottom" => set_margin_side(style, 2, value),
        "margin-left" => set_margin_side(style, 3, value),
        // Logical margins (LTR: inline = left/right, block = top/bottom).
        "margin-inline" => {
            let (s, e) = two(value);
            set_margin_side(style, 3, s);
            set_margin_side(style, 1, e);
        }
        "margin-inline-start" => set_margin_side(style, 3, value),
        "margin-inline-end" => set_margin_side(style, 1, value),
        "margin-block" => {
            let (s, e) = two(value);
            set_margin_side(style, 0, s);
            set_margin_side(style, 2, e);
        }
        "margin-block-start" => set_margin_side(style, 0, value),
        "margin-block-end" => set_margin_side(style, 2, value),
        "padding" => apply_padding_shorthand(style, value),
        "padding-top" => set_padding_side(style, 0, value),
        "padding-right" => set_padding_side(style, 1, value),
        "padding-bottom" => set_padding_side(style, 2, value),
        "padding-left" => set_padding_side(style, 3, value),
        "padding-inline" => {
            let (s, e) = two(value);
            set_padding_side(style, 3, s);
            set_padding_side(style, 1, e);
        }
        "padding-inline-start" => set_padding_side(style, 3, value),
        "padding-inline-end" => set_padding_side(style, 1, value),
        "padding-block" => {
            let (s, e) = two(value);
            set_padding_side(style, 0, s);
            set_padding_side(style, 2, e);
        }
        "padding-block-start" => set_padding_side(style, 0, value),
        "padding-block-end" => set_padding_side(style, 2, value),
        "border-shape" => {
            style.border_shape = border_shape::BorderShape::specified(value).map(std::sync::Arc::new);
            update_background_layer_geometry(style);
        }
        "clip-path" | "-webkit-clip-path" => {
            let lower = value.trim().to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "none" | "initial" | "unset" | "revert" | "revert-layer"
            ) {
                style.clip_path = None;
                style.clip_shape = None;
                style.inherited_image_sources &= !image_values::CLIP_SOURCE;
                style.clip_reference = None;
            } else if let Some(url) = image_values::clip_reference(value) {
                style.inherited_image_sources &= !image_values::CLIP_SOURCE;
                style.clip_reference = Some(url.into());
                style.clip_path = None;
                style.clip_shape = None;
            } else if let Some(shape) = shape::Shape::parse(value, None) {
                style.inherited_image_sources &= !image_values::CLIP_SOURCE;
                style.clip_reference = None;
                style.clip_path = parse_clip_path_polygon(value);
                style.clip_shape = Some(std::sync::Arc::new(shape));
            }
        }
        "border" => apply_border_shorthand(style, None, value),
        "border-top" => apply_border_shorthand(style, Some(Side::Top), value),
        "border-right" => apply_border_shorthand(style, Some(Side::Right), value),
        "border-bottom" => apply_border_shorthand(style, Some(Side::Bottom), value),
        "border-left" => apply_border_shorthand(style, Some(Side::Left), value),
        "border-width" => apply_border_widths(style, value),
        "border-top-width" => set_border_width(style, Side::Top, value),
        "border-right-width" => set_border_width(style, Side::Right, value),
        "border-bottom-width" => set_border_width(style, Side::Bottom, value),
        "border-left-width" => set_border_width(style, Side::Left, value),
        "border-style" => apply_border_styles(style, value),
        "border-top-style" => set_border_style(style, Side::Top, value),
        "border-right-style" => set_border_style(style, Side::Right, value),
        "border-bottom-style" => set_border_style(style, Side::Bottom, value),
        "border-left-style" => set_border_style(style, Side::Left, value),
        "border-color" => apply_border_colors(style, value),
        "border-top-color" => set_border_color(style, Side::Top, value),
        "border-right-color" => set_border_color(style, Side::Right, value),
        "border-bottom-color" => set_border_color(style, Side::Bottom, value),
        "border-left-color" => set_border_color(style, Side::Left, value),
        "border-inline"
        | "border-block"
        | "border-inline-start"
        | "border-inline-end"
        | "border-block-start"
        | "border-block-end"
        | "border-inline-width"
        | "border-inline-style"
        | "border-inline-color"
        | "border-block-width"
        | "border-block-style"
        | "border-block-color"
        | "border-inline-start-width"
        | "border-inline-start-style"
        | "border-inline-start-color"
        | "border-inline-end-width"
        | "border-inline-end-style"
        | "border-inline-end-color"
        | "border-block-start-width"
        | "border-block-start-style"
        | "border-block-start-color"
        | "border-block-end-width"
        | "border-block-end-style"
        | "border-block-end-color" => apply_logical_border(style, name, value),
        "outline" => apply_outline_shorthand(style, value),
        "outline-width" => set_outline_width(style, value),
        "outline-style" => set_outline_style(style, value),
        "outline-color" => set_outline_color(style, value),
        "outline-offset" => set_outline_offset(style, value),
        "background-color" => {
            crate::color::set_background(style, value)
        }
        "background" => {
            if let Some((color, dependent)) = crate::color::CssColor::parse_declaration(value, style.color_scheme_dark, style.color.unwrap_or(crate::color::BLACK))
            {
                if style.background_image.is_none()
                    && style.background_image_css.is_none()
                    && style.image_longhands.is_none()
                    && style.background_gradient_layers.is_empty()
                    && style.background_clip == crate::BackgroundClip::default()
                    && style.background_size_expression.is_none()
                {
                    style.background_color = Some(color);
                    style.background_ink_source = dependent.then(|| value.into());
                    return;
                }
            }
            if let Some(values) = image_shorthand_components("background", value) {
                for (key, component) in values {
                    if key == "background-color" && component == "transparent" {
                        style.background_color = None;
                        style.background_ink_source = None;
                    } else {
                        apply_value(style, key, &component);
                    }
                }
            }
        }
        "border-image" => {
            if let Some(values) = image_shorthand::border(value) {
                for (key, component) in values {
                    apply_value(style, key, &component)
                }
            }
        }
        "border-image-source" => {
            if image_values::image(value, None).is_some()
            {
                style.border_image =
                    image_values::sources(value, style);
                style.inherited_image_sources &= !image_values::BORDER_SOURCE;
                style.border_image_css = Some(value.into());
            }
        }
        "background-image" => {
            if image_values::images(value, None).is_some() {
                let selected = image_values::selected_image(value, style.image_device_scale);
                let source = selected.as_ref().map_or(value, |(s, _)| s.as_str());
                style.background_image = parse_url(source);
                let gradient = set_background_gradients(style, source);
                style.background_images = if let Some(gradient) = gradient { Some(vec![gradient].into()) }
                else if split_top_level(value, ',').len() > 1
                    || image_values::needs_layer(value, selected.as_ref())
                    || image_values::uses_layer_geometry(style)
                {
                    image_values::sources(value, style)
                } else {
                    None
                };
                style.inherited_image_sources &= !image_values::BACKGROUND_SOURCE;
                style.background_image_css = Some(value.into());
            }
        }
        "background-size" => {
            style.background_size = parse_background_size(value);
            style.background_size_expression =
                (!value.trim().is_empty() && value.trim() != "auto").then(|| value.trim().to_string());
            style.background_size_fit = parse_background_size_fit(value);
        }
        "background-position" | "background-position-x" | "background-position-y" => {
            decoration::apply_position(style, name, value);
        }
        "background-repeat" | "background-attachment" | "background-blend-mode" => {
            if name == "background-repeat" {
                style.background_repeat = parse_image_repeat(value);
            }
            update_background_layer_geometry(style);
        }
        "background-origin" => {
            style.background_origin = parse_background_origin(value).unwrap_or_default();
        }
        "mask" | "-webkit-mask" => {
            if let Some(values) = image_shorthand_components(name, value) {
                for (key, component) in values {
                    apply_value(style, key, &component);
                }
            }
        }
        "mask-image" | "-webkit-mask-image" => {
            if image_values::images(value, None).is_some() {
                let selected = image_values::selected_image(value, style.image_device_scale);
                style.mask_image = parse_url(selected.as_ref().map_or(value, |(s, _)| s.as_str()));
                style.mask_images =
                    image_values::sources(value, style);
                style.inherited_image_sources &= !image_values::MASK_SOURCE;
                style.mask_image_css = Some(value.into());
            }
        }
        "mask-size" | "-webkit-mask-size" => style.mask_size = parse_background_size(value),
        "mask-repeat" | "-webkit-mask-repeat" => {
            style.mask_repeat = parse_image_repeat(value);
        }
        "background-clip" | "-webkit-background-clip" => {
            style.background_clip = parse_background_clip(value).unwrap_or_default();
            style.background_clip_text = style.background_clip == crate::BackgroundClip::Text
                || style.image_longhands.as_ref().and_then(|v| v.get("background-clip")).is_some_and(|v| v.split(',').any(|v| v.trim() == "border-area text"));
            update_background_layer_geometry(style);
        }
        // Blink/WebKit gradient text commonly makes the glyph fill
        // transparent through this inherited property while clipping a
        // background gradient to the text. We model one effective text color,
        // so the vendor fill color is the paint-time color winner.
        "color" | "-webkit-text-fill-color" => {
            let ink = value.trim();
            match ink.to_ascii_lowercase().as_str() {
                "currentcolor" | "inherit" | "unset" | "revert" | "revert-layer" => { style.color = None; style.foreground_source = None; }
                "initial" => { style.foreground_source = None; style.color = crate::color::parse_style_color("canvastext", style.color_scheme_dark); }
                _ => if let Some((color, dependent)) = crate::color::CssColor::parse_declaration(ink, style.color_scheme_dark, crate::color::BLACK) {
                    style.foreground_source = dependent.then(|| ink.into());
                    style.color = Some(color);
                },
            }
        }
        // Inline SVG is rasterized as a standalone SVG document. Preserve
        // author-CSS presentation values verbatim so paint can carry the
        // computed cascade into that document (including currentColor,
        // `none`, and paint-server URLs).
        "fill" => {
            style.svg_fill = Some(resolve_svg_presentation_color(
                value,
                style.color_scheme_dark,
            ))
        }
        "stroke" => {
            style.svg_stroke = Some(resolve_svg_presentation_color(
                value,
                style.color_scheme_dark,
            ))
        }
        "stroke-width" => style.svg_stroke_width = Some(value.trim().to_string()),
        "font-size" => {
            // Absolute lengths resolve now; font/viewport-relative ones defer
            // to the inheritance pass (they need parent/root font-size).
            apply_font_size(style, value);
        }
        "letter-spacing" | "word-spacing" => apply_text_spacing(style, name, value),
        "font" => { apply_font_shorthand(style, value); }
        "font-weight" => {
            let lower = value.trim().to_ascii_lowercase();
            match lower.as_str() {
                // font-weight is inherited. Preserve the inherited marker
                // until the DOM's top-down computed-style pass can see the
                // parent's numeric weight. `unset` has the same behavior for
                // an inherited property.
                "inherit" | "unset" => {
                    style.font_weight = Some("inherit".to_string());
                }
                // The initial font weight is normal, independent of both the
                // parent and a heading's bold UA rule.
                "initial" => {
                    style.font_weight = Some("400".to_string());
                }
                // The compact cascade does not retain origin/layer history,
                // so leave its current state unchanged instead of pretending
                // the revert forms mean inherit or initial.
                "revert" | "revert-layer" => {}
                _ => {
                    if let Some(weight) = specified_font_weight(&lower) {
                        style.font_weight = Some(weight);
                    }
                }
            }
        }
        "font-family" => {
            match value.trim().to_ascii_lowercase().as_str() {
                "inherit" | "unset" | "revert" | "revert-layer" => style.font_family = None,
                "initial" => style.font_family = Some("initial".into()),
                _ => if let Some(family) = serialize_font_family(value) { style.font_family = Some(family); },
            }
        }
        "font-optical-sizing" => {
            let parsed = match value.trim().to_ascii_lowercase().as_str() {
                "inherit" | "unset" | "revert" | "revert-layer" => Some(None),
                "auto" | "initial" => Some(Some(crate::FontOpticalSizing::Auto)),
                "none" => Some(Some(crate::FontOpticalSizing::None)),
                _ => None,
            };
            if let Some(value) = parsed {
                style.font_optical_sizing = value;
            }
        }
        "font-variation-settings" => {
            let lower = value.trim().to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.variation_source = None;
                style.font_variation_settings = None;
            } else if matches!(lower.as_str(), "normal" | "initial") {
                style.variation_source = None;
                style.font_variation_settings = Some(Vec::new());
            } else if let Some(settings) = parse_font_variation_settings(value) {
                style.variation_source = crate::color::context_dependent(value).then(|| value.into());
                style.font_variation_settings = Some(settings);
            }
        }
        "text-align-last" => {
            if matches!(value, "inherit" | "unset" | "revert" | "revert-layer") { style.text_align_last = None; }
            else if let Some(align) = crate::LastLineAlign::parse(&value.to_ascii_lowercase()) { style.text_align_last = Some(align); }
        }
        "text-indent" => apply_text_indent(style, value),
        "place-content" | "place-items" | "place-self" | "align-items" | "justify-items" |
        "align-content" | "justify-content" | "align-self" | "justify-self" => alignment::apply(style,name,value),
        "flex-flow" => {
            if let Some((direction, wrap)) = parse_flex_flow_shorthand(value) {
                // A shorthand always assigns both longhands. In particular,
                // `flex-flow: column` resets an earlier flex-wrap to nowrap,
                // while `flex-flow: wrap` resets direction to row.
                style.flex_direction = Some(direction);
                style.flex_wrap = Some(wrap);
            }
        }
        "flex-direction" => match value {
            "row" => style.flex_direction = Some(taffy::FlexDirection::Row),
            "row-reverse" => style.flex_direction = Some(taffy::FlexDirection::RowReverse),
            "column" => style.flex_direction = Some(taffy::FlexDirection::Column),
            "column-reverse" => style.flex_direction = Some(taffy::FlexDirection::ColumnReverse),
            _ => {}
        },
        "flex-wrap" => match value {
            "wrap" => style.flex_wrap = Some(taffy::FlexWrap::Wrap),
            "nowrap" => style.flex_wrap = Some(taffy::FlexWrap::NoWrap),
            "wrap-reverse" => style.flex_wrap = Some(taffy::FlexWrap::WrapReverse),
            _ => {}
        },
        "flex-grow" | "flex-shrink" => {
            let mut input = cssparser::ParserInput::new(value);
            let mut parser = cssparser::Parser::new(&mut input);
            let factor = parse_font_variation_number(&mut parser)
                .or_else(|| value.contains('(').then(|| math::number(value)).flatten())
                .filter(|n| parser.is_exhausted() && (*n >= 0. || value.contains('(')));
            let target = if name == "flex-grow" { &mut style.flex_grow } else { &mut style.flex_shrink };
            if let Some(factor) = factor { *target = Some(factor.max(0.)); }
            else if matches!(value, "initial" | "unset" | "revert" | "revert-layer") { *target = None; }
        }
        "order" => {
            if let Ok(order) = value.trim().parse::<i32>() {
                style.order = order;
            }
        }
        "flex-basis" => set_flex_basis(style, value),
        "flex" => parse_flex_shorthand(style, value),
        "position" => match value {
            "absolute" => {
                style.position = Some(taffy::Position::Absolute);
                style.position_fixed = false;
                style.position_sticky = false;
            }
            "fixed" => {
                style.position = Some(taffy::Position::Absolute);
                style.position_fixed = true;
                style.position_sticky = false;
            }
            "relative" => {
                style.position = Some(taffy::Position::Relative);
                style.position_fixed = false;
                style.position_sticky = false;
            }
            "sticky" => {
                style.position = Some(taffy::Position::Relative);
                style.position_fixed = false;
                style.position_sticky = true;
            }
            "static" => {
                style.position = None;
                style.position_fixed = false;
                style.position_sticky = false;
            }
            _ => {}
        },
        "float" => match value {
            "left" => style.float = Some(crate::Float::Left),
            "right" => style.float = Some(crate::Float::Right),
            "none" => style.float = None,
            _ => {}
        },
        "counter-reset" => {
            if let Some(counters) = parse_counter_directives(value, 0) {
                style.counter_reset = counters;
            }
        }
        "counter-increment" => {
            if let Some(counters) = parse_counter_directives(value, 1) {
                style.counter_increment = counters;
            }
        }
        "counter-set" => {
            if let Some(counters) = parse_counter_directives(value, 0) {
                style.counter_set = counters;
            }
        }
        "object-fit" => match value.trim().to_ascii_lowercase().as_str() {
            "fill" => style.object_fit = crate::ObjectFit::Fill,
            "contain" => style.object_fit = crate::ObjectFit::Contain,
            "cover" => style.object_fit = crate::ObjectFit::Cover,
            "scale-down" => style.object_fit = crate::ObjectFit::ScaleDown,
            "none" => style.object_fit = crate::ObjectFit::None,
            _ => {}
        },
        "object-position" => {
            let position = parse_background_position(value);
            style.object_position = crate::ObjectPosition::new(position.x, position.y);
        }
        "top" => set_inset_side(style, 0, value),
        "right" => set_inset_side(style, 1, value),
        "bottom" => set_inset_side(style, 2, value),
        "left" => set_inset_side(style, 3, value),
        // Logical insets in the engine's current horizontal LTR writing mode.
        // Utility frameworks prefer these over left/right (for example,
        // Tailwind's `inset-x-0` emits `inset-inline:0`), so dropping them
        // turns stretched fixed overlays into shrink-to-fit boxes.
        "inset-inline" => {
            let (start, end) = two(value);
            set_inset_side(style, 3, start);
            set_inset_side(style, 1, end);
        }
        "inset-inline-start" => set_inset_side(style, 3, value),
        "inset-inline-end" => set_inset_side(style, 1, value),
        "inset-block" => {
            let (start, end) = two(value);
            set_inset_side(style, 0, start);
            set_inset_side(style, 2, end);
        }
        "inset-block-start" => set_inset_side(style, 0, value),
        "inset-block-end" => set_inset_side(style, 2, value),
        "inset" => {
            // 1-4 values, CSS shorthand order: all / v h / t h b / t r b l.
            let parts = split_ws_paren(value);
            let (t, r, b, l) = match parts.as_slice() {
                [a] => (*a, *a, *a, *a),
                [v, h] => (*v, *h, *v, *h),
                [t, h, b] => (*t, *h, *b, *h),
                [t, r, b, l, ..] => (*t, *r, *b, *l),
                [] => return,
            };
            set_inset_side(style, 0, t);
            set_inset_side(style, 1, r);
            set_inset_side(style, 2, b);
            set_inset_side(style, 3, l);
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            let Some((x, y)) = parse_overflow_declaration(name, value) else {
                return;
            };
            if let Some(x) = x {
                style.overflow_specified_x = x.specified;
                style.overflow_inherit_x = x.inherit;
            }
            if let Some(y) = y {
                style.overflow_specified_y = y.specified;
                style.overflow_inherit_y = y.inherit;
            }
            style.overflow_axes_set = true;
            recompute_overflow(style);
        }
        "scrollbar-gutter" => {
            let lower = value.to_ascii_lowercase();
            style.scrollbar_gutters = if lower
                .split_ascii_whitespace()
                .any(|token| token == "stable")
            {
                if lower
                    .split_ascii_whitespace()
                    .any(|token| token == "both-edges")
                {
                    2
                } else {
                    1
                }
            } else {
                0
            };
        }
        "visibility" => style.visibility_hidden = Some(value.eq_ignore_ascii_case("hidden")),
        "pointer-events" => {
            if let Some(index) = POINTER_EVENTS.iter().position(|keyword| value.eq_ignore_ascii_case(keyword)) {
                style.svg_pointer_events = Some(index as u8);
                style.pointer_events_none = Some(index == 1);
            }
        }
        "opacity" => {
            if let Some(opacity) = css_opacity(value) {
                style.opacity = Some(opacity);
                style.inherit_opacity = false;
            } else if matches!(value.to_ascii_lowercase().as_str(), "initial" | "unset" | "inherit" | "revert" | "revert-layer") {
                style.opacity = None;
                style.inherit_opacity = value.eq_ignore_ascii_case("inherit");
            }
        }
        "mix-blend-mode" => {
            if let Some(mode) = blend_keyword(value) {
                style.mix_blend_mode = (mode != "normal").then_some(mode);
                style.inherit_mix_blend_mode = false;
            } else if matches!(value.to_ascii_lowercase().as_str(), "initial" | "unset" | "inherit") {
                style.mix_blend_mode = None;
                style.inherit_mix_blend_mode = value.eq_ignore_ascii_case("inherit");
            }
        }
        "isolation" => {
            if matches!(value.to_ascii_lowercase().as_str(), "isolate" | "auto" | "initial" | "unset" | "inherit") {
                style.isolation_isolate = value.eq_ignore_ascii_case("isolate");
                style.inherit_isolation = value.eq_ignore_ascii_case("inherit");
            }
        }
        "transition" | "transition-property" | "transition-duration" | "transition-delay" | "transition-timing-function" | "transition-behavior" => {
            style.transitions.get_or_insert_with(Default::default).apply(name, value);
        }
        "animation-range" | "animation-range-start" | "animation-range-end" => {
            let range = style.animation_range.get_or_insert_with(Default::default);
            range.apply(name, if matches!(value,"initial" | "unset") { "normal" } else { value });
        }
        "animation-composition" => {
            if let Some(mode) = crate::css::composition::Composite::parse(value) { style.animation_composite = mode; }
        }
        "animation-timing-function" => {
            if matches!(value, "unset" | "initial" | "revert" | "revert-layer" | "inherit") {
                style.animation_curve = None;
                style.animation_curve_text = None;
            } else if let Some(first) = split_top_level(value, ',').first() {
                if let Some(parsed) = crate::css::easing::parse(first) {
                    style.animation_curve_text = Some(crate::css::easing::css(&parsed, first, false));
                    style.animation_curve = Some(Box::new(parsed));
                }
            }
        }
        "animation" => apply_animation_shorthand(style, value),
        "animation-name" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            style.animation_name = if first.is_empty()
                || matches!(
                    first.to_ascii_lowercase().as_str(),
                    "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer"
                ) {
                None
            } else {
                keyframe_name(first)
            };
        }
        "animation-duration" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "auto" | "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.duration_ms = 0.0;
            } else if let Some(milliseconds) =
                parse_animation_time_ms(first).filter(|time| *time >= 0.0)
            {
                style.animation_timing.duration_ms = milliseconds;
            }
        }
        "animation-delay" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.delay_ms = 0.0;
            } else if let Some(milliseconds) = parse_animation_time_ms(first) {
                style.animation_timing.delay_ms = milliseconds;
            }
        }
        "animation-fill-mode" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.fill_mode = crate::AnimationFillMode::None;
            } else if let Some(fill) = parse_animation_fill_mode(first) {
                style.animation_timing.fill_mode = fill;
            }
        }
        "animation-iteration-count" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.iteration_count = 1.0;
            } else if let Some(iterations) = parse_animation_iteration_count(first) {
                style.animation_timing.iteration_count = iterations;
            }
        }
        "animation-direction" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.direction = crate::AnimationDirection::Normal;
            } else if let Some(direction) = parse_animation_direction(first) {
                style.animation_timing.direction = direction;
            }
        }
        "animation-play-state" => {
            let first = split_top_level(value, ',')
                .into_iter()
                .next()
                .unwrap_or("")
                .trim();
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "initial" | "inherit" | "unset" | "revert" | "revert-layer"
            ) {
                style.animation_timing.play_state = crate::AnimationPlayState::Running;
            } else if let Some(play_state) = parse_animation_play_state(first) {
                style.animation_timing.play_state = play_state;
            }
        }
        "z-index" => {
            style.z_index = match value.trim() {
                "auto" | "inherit" | "initial" => None,
                v => v.parse::<i32>().ok(),
            };
        }
        "clear" => {
            style.clear = match value.trim().to_ascii_lowercase().as_str() {
                "left" | "inline-start" => Some(crate::Clear::Left),
                "right" | "inline-end" => Some(crate::Clear::Right),
                "both" => Some(crate::Clear::Both),
                _ => None,
            };
        }
        "vertical-align" => {
            match value.trim().to_ascii_lowercase().as_str() {
                "sub" => style.inline_baseline_shift = Some(crate::Dimension::Em(-0.2)),
                "super" => style.inline_baseline_shift = Some(crate::Dimension::Em(1.0 / 3.0)),
                "baseline" | "top" | "middle" | "bottom" | "text-top" | "text-bottom" => style.inline_baseline_shift = None,
                value => if let Some(length) = inset_dim(value) { style.inline_baseline_shift = Some(length); },
            }
            style.vertical_align = match value.trim().to_ascii_lowercase().as_str() {
                "top" | "baseline" | "text-top" => Some(crate::VerticalAlign::Top),
                "middle" => Some(crate::VerticalAlign::Middle),
                "bottom" | "text-bottom" => Some(crate::VerticalAlign::Bottom),
                // sub/super/lengths are text-level; leave the cell default.
                _ => style.vertical_align,
            };
        }
        "list-style-type" => {
            let value = value.trim();
            if let Some(marker) = list_style_keyword(value) {
                style.list_style = Some(marker);
                if let Some(map) = &mut style.longhands { std::sync::Arc::make_mut(map).remove("list-style-type"); }
            } else if let Some(name) = crate::css::counter_style::type_name(value) {
                style.list_style = Some(crate::ListStyle::Decimal);
                std::sync::Arc::make_mut(style.longhands.get_or_insert_with(Default::default)).insert("list-style-type",name);
            }
        }
        "list-style" => {
            if let Some(values) = list_style::parts(value) {
                for (key, css) in ["list-style-position", "list-style-image", "list-style-type"].into_iter().zip(values) {
                    apply_value(style, key, &css);
                }
            }
        }
        "line-height" => {
            let v = value.trim();
            if v.contains('(') {
                style.line_height = None;
                style.line_height_expression = Some(v.to_string());
                return;
            }
            style.line_height_expression = None;
            style.line_height = if v.eq_ignore_ascii_case("normal") {
                Some(crate::LineHeight::Normal)
            } else if let Some(pct) = v.strip_suffix('%') {
                pct.trim().parse::<f32>().ok().map(|number| {
                    crate::LineHeight::Relative(crate::Dimension::Percent(number / 100.0))
                })
            } else if v.ends_with("px") || v.ends_with("pt") {
                px_value(v).map(crate::LineHeight::Px)
            } else if ["rem", "em", "ex", "vw", "vh", "vmin", "vmax"]
                .iter()
                .any(|unit| v.ends_with(unit))
            {
                Some(crate::LineHeight::Relative(dimension_value(v)))
            } else {
                // Unitless number: a multiple of font-size (the common case).
                v.parse::<f32>().ok().map(crate::LineHeight::Ratio)
            };
        }
        "white-space" | "white-space-collapse" | "text-wrap" | "text-wrap-mode" | "text-wrap-style" =>
            crate::white_space::apply(style, name, value),
        "text-overflow" => {
            style.text_overflow = match value.trim().to_ascii_lowercase().as_str() {
                "ellipsis" => crate::TextOverflow::Ellipsis,
                "clip" | "initial" | "unset" | "revert" | "revert-layer" => {
                    crate::TextOverflow::Clip
                }
                _ => style.text_overflow,
            };
        }
        "-webkit-line-clamp" => {
            if let Some(lines) = webkit_line_clamp_value(value) {
                style.webkit_line_clamp = lines;
            }
        }
        "-webkit-box-orient" => {
            style.webkit_box_orient_vertical = match value.trim().to_ascii_lowercase().as_str() {
                "vertical" | "block-axis" => true,
                "horizontal" | "inline-axis" | "initial" | "unset" | "revert" | "revert-layer" => {
                    false
                }
                _ => style.webkit_box_orient_vertical,
            };
        }
        "overflow-wrap" | "word-wrap" => {
            style.overflow_wrap = match value.trim().to_ascii_lowercase().as_str() {
                "normal" | "initial" => Some(crate::OverflowWrap::Normal),
                "break-word" => Some(crate::OverflowWrap::BreakWord),
                "anywhere" => Some(crate::OverflowWrap::Anywhere),
                // Both properties inherit. With no lower-origin declaration
                // in the compact cascade, revert also exposes the inherited
                // value, as Blink and Gecko do for these inherited longhands.
                "inherit" | "unset" | "revert" | "revert-layer" => None,
                _ => style.overflow_wrap,
            };
        }
        "line-break" => {
            let lower = value.trim().to_ascii_lowercase();
            match lower.as_str() {
                "inherit" | "unset" | "revert" | "revert-layer" => style.line_break = None,
                "initial" => style.line_break = Some(crate::LineBreak::Auto),
                v => if let Some(rule) = crate::LineBreak::parse(v) { style.line_break = Some(rule); },
            }
        }
        "word-break" => {
            style.word_break = match value.trim().to_ascii_lowercase().as_str() {
                "normal" | "initial" => Some(crate::WordBreak::Normal),
                "break-all" => Some(crate::WordBreak::BreakAll),
                "keep-all" => Some(crate::WordBreak::KeepAll),
                "break-word" => Some(crate::WordBreak::BreakWord),
                "inherit" | "unset" | "revert" | "revert-layer" => None,
                _ => style.word_break,
            };
        }
        "font-variant" => {
            let lower = value.trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer") {
                for key in crate::fonts::VARIANTS { crate::fonts::set(style, key, &lower); }
            } else if let Some(groups) = crate::fonts::variants(&lower) {
                for (key, v) in crate::fonts::VARIANTS.iter().zip(groups) { crate::fonts::set(style, key, &v); }
            }
        }
        key if key.starts_with("font-") && crate::fonts::descriptor(key).is_some() =>
            crate::fonts::set(style, key, value),
        "text-transform" => {
            style.text_transform = Some(match value.trim().to_ascii_lowercase().as_str() {
                "uppercase" => crate::TextTransform::Uppercase,
                "lowercase" => crate::TextTransform::Lowercase,
                "capitalize" => crate::TextTransform::Capitalize,
                _ => crate::TextTransform::None,
            });
        }
        "column-rule" => {
            if let Some(parts) = column_rule(value) {
                for (key, css) in parts { apply_value(style, key, &css); }
            }
        }
        "text-decoration" | "text-emphasis" => {
            if let Some(parts) = text_decoration::shorthand(name, value) {
                for (key, css) in parts { apply_value(style, key, &css); }
            }
        }
        "gap" | "grid-gap" => {
            let values = split_ws_paren(value);
            if let Some(row) = values.first() {
                apply_gap_value(style, true, row);
                apply_gap_value(style, false, values.get(1).copied().unwrap_or(row));
            }
        }
        "row-gap" | "grid-row-gap" => apply_gap_value(style, true, value),
        "column-gap" | "grid-column-gap" | "-webkit-column-gap" => {
            apply_gap_value(style, false, value)
        }
        "column-count" | "-webkit-column-count" => {
            style.column_count = parse_column_count(value);
        }
        "columns" | "-webkit-columns" => {
            if let Some((width, count)) = parse_columns(value) {
                apply_value(style, "column-width", width);
                style.column_count = count;
            }
        }
        "break-inside" => {
            style.break_inside_avoid = matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "avoid" | "avoid-column"
            );
        }
        "-webkit-column-break-inside" => {
            style.break_inside_avoid = value.trim().eq_ignore_ascii_case("avoid");
        }
        "border-spacing" => border_lengths::apply_spacing(style, value),
        "border-collapse" => {
            style.border_collapse = match value.trim().to_ascii_lowercase().as_str() {
                "collapse" => Some(true),
                "separate" | "initial" | "revert" | "revert-layer" => Some(false),
                // This is an inherited property, so both an omitted value and
                // an explicit inherit/unset are resolved in the top-down pass.
                "inherit" | "unset" => None,
                _ => style.border_collapse,
            };
        }
        "table-layout" => match value.trim().to_ascii_lowercase().as_str() {
            "fixed" => style.table_layout_fixed = true,
            "auto" | "initial" | "unset" | "revert" | "revert-layer" => {
                style.table_layout_fixed = false;
            }
            _ => {}
        },
        "grid-template-columns" | "grid-template-rows" if !valid_template_declaration(value) => {}
        "grid-template-columns" => {
            let (tracks, names, calc_expressions) = parse_track_list_named(value);
            style.grid_template_columns_subgrid = is_subgrid_track_list(value);
            style.grid_template_columns = tracks;
            style.grid_calc_expressions[0] = calc_expressions;
            style.grid_col_line_names = (!names.is_empty()).then_some(names);
        }
        "grid-template-rows" => {
            let (tracks, names, calc_expressions) = parse_track_list_named(value);
            style.grid_template_rows = tracks;
            style.grid_calc_expressions[1] = calc_expressions;
            style.grid_row_line_names = (!names.is_empty()).then_some(names);
        }
        "grid-auto-columns" => apply_grid_auto_tracks(style, value, true),
        "grid-auto-rows" => apply_grid_auto_tracks(style, value, false),
        "grid-template-areas" => style.grid_areas = Some(parse_grid_areas(value)),
        "grid-template" | "grid" => {
            if let Some(longhands) = expand_grid(name, value) {
                for (property, value) in grid_template::NAMES.iter().zip(longhands) {
                    apply_value(style, property, &value);
                }
            }
        }
        "grid-auto-flow" => {
            if let Some(flow) = parse_grid_auto_flow(value) { style.grid_auto_flow = Some(flow); }
            else if matches!(value, "initial" | "unset" | "revert" | "revert-layer") { style.grid_auto_flow = None; }
        }
        "grid-area" | "grid-column" | "grid-row" | "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
            let value = if matches!(value, "initial" | "unset" | "revert" | "revert-layer") { "auto" } else { value };
            if let Some(value) = cssom::grid_declaration(name, value) {
                match name {
                    "grid-area" => set_grid_area(style, &value),
                    "grid-column" | "grid-row" => set_grid_placement(style, &value, name == "grid-column"),
                    _ => set_grid_placement_side(style, &value, name.starts_with("grid-column"), name.ends_with("start")),
                }
            }
        }
        "transform" => parse_transform(style, value),
        "transform-box" => {
            if let Some(reference) = transform_box::TransformBox::parse(value) { style.transform_box = reference; }
        }
        "transform-origin" | "perspective-origin" => {
            if let Some((axes,z)) = parse_transform_origin(value, name == "transform-origin") {
                if name == "perspective-origin" {
                    style.perspective_origin = Some(Box::new(axes));
                } else {
                    style.transform_origin = Some((axes[0].value,axes[1].value));
                    style.transform_origin_expressions = axes.iter().any(|v| v.expression.is_some())
                        .then(|| Box::new(axes.map(|v| v.expression)));
                    style.transform_origin_z = z;
                }
            }
        }
        "backface-visibility" => match value.to_ascii_lowercase().as_str() {
            "hidden" => style.backface_hidden = true,
            "visible" => style.backface_hidden = false,
            _ => {}
        },
        "transform-style" => match value.to_ascii_lowercase().as_str() {
            "preserve-3d" | "flat" => {
                style.preserve_3d = value.eq_ignore_ascii_case("preserve-3d");
                set_containing_block_trigger(style, crate::CB_TRIGGER_PRESERVE_3D, style.preserve_3d);
            }
            _ => {}
        },
        "translate" => parse_individual_translate(style, value),
        "rotate" => parse_individual_rotate(style, value),
        "scale" => parse_individual_scale(style, value),
        "filter" if value.eq_ignore_ascii_case("inherit") => style.inherit_filter = true,
        "filter" => {
            if let Some((blur, color_ops)) = parse_filter_list(value, style.color_scheme_dark) {
                set_containing_block_trigger(style, crate::CB_TRIGGER_FILTER, blur.is_some());
                style.inherit_filter = false;
                style.filter_blur = blur;
                style.filter_color_ops = color_ops;
            }
        }
        "backdrop-filter" | "-webkit-backdrop-filter" if value.eq_ignore_ascii_case("inherit") => style.inherit_backdrop_filter = true,
        "backdrop-filter" | "-webkit-backdrop-filter" => {
            if let Some((blur, ops)) = parse_filter_list(value, style.color_scheme_dark) {
                style.inherit_backdrop_filter = false;
                style.backdrop_filter = ops.or_else(|| blur.map(|radii|
                    radii.iter().copied().map(crate::FilterOperation::Blur).collect()));
                set_containing_block_trigger(style, crate::CB_TRIGGER_BACKDROP_FILTER, style.backdrop_filter.is_some());
            }
        }
        "perspective" => {
            let distance = parse_perspective(value);
            if distance.is_some() || value.eq_ignore_ascii_case("none") {
                style.perspective = distance;
                set_containing_block_trigger(style, crate::CB_TRIGGER_PERSPECTIVE, style.perspective.is_some());
            }
        }
        "contain" => {
            if let Some(flags) = containment::parse(value) {
                style.containment = flags;
                set_containing_block_trigger(style, crate::CB_TRIGGER_CONTAIN,
                    flags & (crate::CONTAIN_LAYOUT | crate::CONTAIN_PAINT) != 0);
            }
        }
        "will-change" => {
            style.will_change_transform = value.split(',').any(|v| matches!(v.trim().to_ascii_lowercase().as_str(),
                "transform" | "transform-style" | "perspective"));
            style.will_change_backdrop_root = value.split(',').any(|v| matches!(v.trim().to_ascii_lowercase().as_str(),
                "opacity" | "filter" | "backdrop-filter" | "mask" | "mask-image" | "mask-border" | "clip-path" | "mix-blend-mode"));
            let establishes = value.split([',', ' ']).map(str::trim).any(|v| {
                matches!(
                    v.to_ascii_lowercase().as_str(),
                    "transform" | "filter" | "backdrop-filter" | "perspective" | "contain"
                )
            });
            set_containing_block_trigger(style, crate::CB_TRIGGER_WILL_CHANGE, establishes);
        }
        "offset-path" | "offset-distance" | "offset-rotate" | "offset-anchor" | "offset-position" => motion::apply(style, name, value),
        "content-visibility" => {
            if matches!(value, "visible" | "auto" | "hidden" | "unset" | "initial" | "revert" | "revert-layer") {
                style.content_hidden = value == "hidden";
                set_containing_block_trigger(style, crate::CB_TRIGGER_CONTENT_VISIBILITY, matches!(value, "auto" | "hidden"));
            }
        }
        "box-shadow" | "-webkit-box-shadow" => {
            if image_values::serialize("box-shadow", value, None).is_some() {
                set_shadow_layers(style, value, None);
                style.box_shadow_css = Some(value.into());
            }
        }
        "text-shadow" => {
            if let Some(shadows) = parse_text_shadow(value, style.color_scheme_dark) {
                style.text_shadow = Some(shadows);
            }
        }
        _ => {
            if let Some(property) = crate::svg_style::property(name) {
                if let Some(value) = property.parse(value) {
                    if property.name == "text-rendering" {
                        style.geometric_text_rendering = match value.as_str() {
                            "inherit" | "unset" | "revert" | "revert-layer" => None,
                            value => Some(value == "geometricPrecision"),
                        };
                    }
                    style.svg_paint.get_or_insert_with(Default::default).insert(property.name, value);
                }
            }
        }
    }
    normalize_webkit_line_clamp_display(style);
}

/// Apply the legacy WebKit line-clamp display adjustment from specified
/// provenance. Calling this after every accepted declaration makes the result
/// independent of whether display, orientation, or clamp appeared first.
pub(crate) fn normalize_webkit_line_clamp_display(style: &mut LayoutStyle) {
    let Some(inline) = style.webkit_box_display else {
        return;
    };
    if style.webkit_box_orient_vertical && style.webkit_line_clamp.is_some() {
        style.display = crate::Display::Block;
        style.is_inline_block = inline;
        style.flow_root = true;
    } else {
        style.display = crate::Display::Flex;
        style.is_inline_block = inline;
        style.flow_root = false;
    }
}

/// Parse the legacy positive-integer clamp and match Chromium's saturation at
/// the signed 32-bit maximum. CSS accepts arbitrarily long integer tokens;
/// rejecting them because a Rust integer conversion overflowed would make
/// both `CSS.supports()` and the cascade diverge from the browser.
fn webkit_line_clamp_value(value: &str) -> Option<Option<u32>> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none")
        || matches!(
            value.to_ascii_lowercase().as_str(),
            "initial" | "unset" | "revert" | "revert-layer"
        )
    {
        return Some(None);
    }
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let first_nonzero = value.bytes().find(|byte| *byte != b'0')?;
    debug_assert!(first_nonzero.is_ascii_digit());
    let lines = value
        .parse::<u64>()
        .unwrap_or(u64::MAX)
        .min(i32::MAX as u64) as u32;
    Some(Some(lines))
}

/// Whether a declaration is syntactically supported by the renderer's CSS
/// property/value implementation. `@supports` and the JavaScript-facing
/// capability model must not treat every non-empty declaration as valid:
/// modern framework sheets use negative feature probes to isolate legacy
/// browser fallbacks, and activating those fallbacks corrupts the modern
/// cascade.
/// Return whether the renderer accepts and faithfully implements a CSS
/// declaration. This is also exposed to the JavaScript runtime so
/// `CSS.supports(property, value)` and stylesheet `@supports` cannot drift.
pub fn specified_text_paint_value(name: &str, value: &str) -> Option<String> {
    let value = value.trim();
    if name == "src" { return crate::fonts::source_css(value); }
    if has_invalid_supports_value_syntax(value) { return None; }
    let lower = value.to_ascii_lowercase();
    if matches!(lower.as_str(), "inherit" | "unset" | "revert" | "revert-layer" | "initial") {
        return Some(lower);
    }
    if crate::color::attributes::contains(value) && crate::color::attributes::consumes_color(name)
        && crate::color::attributes::substitute(value, |_| Some("black".into())).is_some()
    {
        return Some(value.to_owned());
    }
    match supports_variable_substitution_syntax(value) {
        VariableSubstitutionSyntax::Valid => return Some(value.to_string()),
        VariableSubstitutionSyntax::Invalid => return None,
        _ => {}
    }
    match name {
        "contain" if matches!(lower.as_str(), "strict" | "content") => Some(lower),
        "contain" => containment::parse(value).map(|flags| containment::css(flags, false)),
        "content-visibility" => matches!(lower.as_str(), "auto" | "visible" | "hidden").then_some(lower),
        "display" => display::specified(value).map(str::to_string),
        "overflow-clip-margin" | "quotes" | "list-style-position" | "list-style-image" | "column-span" | "break-before" | "break-after" |
        "accent-color" | "caret-color" | "column-rule-color" | "hyphenate-limit-chars" | "text-decoration-line" | "text-decoration-color" | "text-decoration-style" | "text-decoration-skip-ink"
        | "text-decoration-thickness" | "text-underline-offset" | "text-emphasis-style" | "text-emphasis-position"
        | "text-emphasis-color" | "text-underline-position" | "text-orientation" | "text-combine-upright" => longhands::specified(name, value),
        "text-emphasis" | "text-decoration" => text_decoration::serialize(name, value),
        "list-style-type" if value.trim().eq_ignore_ascii_case("none") => Some("none".into()),
        "list-style-type" => crate::css::counter_style::type_name(value),
        "list-style" => {
            let [position, image, kind] = list_style::parts(value)?;
            Some(list_style::serialize([&position, &image, &kind]))
        }
        "text-shadow" => specified_text_shadow(value),
        "color" | "background-color" | "-webkit-text-fill-color" => crate::color::specified(value),
        "opacity" => {
            if value.contains('(') { return math::declaration(name, value, true)?.ok(); }
            crate::color::opacity(value).map(|(n, _)| n.to_string())
        }
        "letter-spacing" | "word-spacing" => {
            if value.parse::<f32>() == Ok(0.) { return Some("0px".to_string()); }
            if value.contains('(') {
                resolve_contextual_length(value, 16., 16., 1., 1., 100.)?;
                return math::specified_channel_math(value, true);
            }
            if lower == "normal" || parse_spacing_length(value).is_some() {
                Some(value.to_string())
            } else { None }
        }
        "white-space" | "white-space-collapse" | "text-wrap" | "text-wrap-mode" | "text-wrap-style" =>
            crate::white_space::specified(name, value),
        "line-break" => crate::LineBreak::parse(&lower).map(|v| v.css().to_string()),
        "font" => apply_font_shorthand(&mut LayoutStyle::default(), value).then(|| value.to_string()),
        "font-variant" => Some(crate::fonts::variant_shorthand(crate::fonts::variants(&lower)?.iter().map(String::as_str))),
        "font-family" => serialize_font_family(value),
        "font-optical-sizing" => matches!(lower.as_str(), "auto" | "none").then_some(lower),
        "text-align" => matches!(lower.as_str(), "start" | "end" | "left" | "right" | "center" | "justify" | "-webkit-match-parent" | "-webkit-left" | "-webkit-right" | "-webkit-center").then_some(lower),
        "text-group-align" => matches!(lower.as_str(), "none" | "start" | "end" | "left" | "right" | "center").then_some(lower),
        "hyphenate-character" if lower == "auto" => Some(lower),
        "hyphenate-character" => {
            let mut input = cssparser::ParserInput::new(value);
            let mut p = cssparser::Parser::new(&mut input);
            let text = p.expect_string_cloned().ok()?;
            let mut out = String::new();
            cssparser::serialize_string(&text, &mut out).ok()?;
            p.is_exhausted().then_some(out)
        }
        "font-variation-settings" => {
            if lower == "normal" { return Some(lower); }
            let mut input = cssparser::ParserInput::new(value);
            let mut parser = cssparser::Parser::new(&mut input);
            let axes = parser.parse_comma_separated::<_, _, ()>(|p| {
                let tag = p.expect_string_cloned()?;
                if tag.len() != 4 || !tag.bytes().all(|b| (32..=126).contains(&b)) { return Err(p.new_custom_error(())); }
                let start = p.position();
                let n = parse_font_variation_number(p).ok_or_else(|| p.new_custom_error(()))?;
                let raw = p.slice_from(start).trim();
                let text = if !raw.contains('(') { n.to_string() }
                    else { math::specified_channel_math(raw, false).unwrap_or_else(|| raw.into()) };
                let mut out = String::new();
                cssparser::serialize_string(&tag, &mut out).unwrap();
                Ok(format!("{out} {text}"))
            }).ok()?;
            Some(axes.join(", "))
        }
        _ => crate::fonts::specified(name, value),
    }
}

pub(crate) fn ordered_keywords(value: &str, initial: &str, groups: &[&str]) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if lower == initial { return Some(lower); }
    let mut values = vec![None; groups.len()];
    for word in lower.split_ascii_whitespace() {
        let index = groups.iter().position(|group| group.split_ascii_whitespace().any(|w| w == word))?;
        if values[index].replace(word).is_some() { return None; }
    }
    let result = values.into_iter().flatten().collect::<Vec<_>>().join(" ");
    (!result.is_empty()).then_some(result)
}

fn serialize_font_family(value: &str) -> Option<String> {
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let families: Vec<String> = parser.parse_comma_separated(|p| -> Result<_, cssparser::ParseError<'_, ()>> {
        let mut text = String::new();
        if let Ok(s) = p.try_parse(|p| p.expect_string_cloned()) {
            cssparser::serialize_string(&s, &mut text).unwrap();
        } else {
            while !p.is_exhausted() {
                let name = p.expect_ident()?;
                if matches!(name.to_ascii_lowercase().as_str(), "inherit" | "unset" | "revert" | "revert-layer" | "initial" | "default") {
                    return Err(p.new_custom_error(()));
                }
                if !text.is_empty() { text.push(' '); }
                cssparser::serialize_identifier(name, &mut text).unwrap();
            }
        }
        if text.is_empty() { return Err(p.new_custom_error(())); }
        Ok(text)
    }).ok()?;
    Some(families.join(", "))
}

pub fn specified_declaration_value(name: &str, value: &str) -> Option<String> {
    if !math::allows_numeric_literal(name, value.trim()) { return None; }
    match supports_variable_substitution_syntax(value) {
        VariableSubstitutionSyntax::Invalid => None,
        VariableSubstitutionSyntax::Valid => Some(value.into()),
        VariableSubstitutionSyntax::None if name.starts_with("--") => Some(value.into()),
        VariableSubstitutionSyntax::None => specified_math_value(name, value),
    }
}

pub fn specified_math_value(name: &str, value: &str) -> Option<String> {
    match math::declaration(name, value, true) {
        Some(result) => result.ok(),
        None => Some(value.into()),
    }
}

pub fn supports_declaration(name: &str, value: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let name = canonical_property_name(&name);
    let value = value.trim();
    if value.is_empty() || !math::allows_numeric_literal(&name, value) { return false; }
    let normalized;
    let value = match math::support_value(&name, value) {
        Some(Ok(css)) => { normalized = css; normalized.as_str() }
        Some(Err(())) => return false,
        None => value,
    };
    if has_invalid_supports_value_syntax(value) {
        return close_image_functions(&name, value).is_some_and(|closed| supports_declaration(&name, &closed));
    }
    if crate::color::attributes::contains(value) && crate::color::attributes::consumes_color(&name) {
        return specified_text_paint_value(&name, value).is_some();
    }
    let variable_syntax = supports_variable_substitution_syntax(value);
    if variable_syntax == VariableSubstitutionSyntax::Invalid {
        return false;
    }
    if name.starts_with("--") {
        return valid_custom_property_name(&name);
    }
    if !properties::supported(&name) { return false; }
    let css_wide = matches!(
        value.to_ascii_lowercase().as_str(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule"
    );
    if name == "all" { return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid; }
    if name == "contain-intrinsic-size" || intrinsic_size::NAMES.contains(&name) {
        return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid || intrinsic_size::expand(name,value).is_some();
    }
    if matches!(name, "mask" | "-webkit-mask" | "background") {
        return css_wide
            || variable_syntax == VariableSubstitutionSyntax::Valid
            || image_shorthand::expand(value, name != "background").is_some();
    }
    if name == "cursor" && value.to_ascii_lowercase().contains("image-set(") { return image_values::cursor_images(value, None).is_some(); }
    if motion::PROPERTIES.iter().any(|p| p.0 == name) {
        return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid || motion::supports(&name, value);
    }
    if longhands::property(&name).is_some() {
        return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid || longhands::specified(&name, value).is_some();
    }
    if name == "border-image" {
        return css_wide
            || variable_syntax == VariableSubstitutionSyntax::Valid
            || image_shorthand::border(value).is_some();
    }
    if decoration::is_radius(&name) {
        return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid || decoration::radius(&name, value, None).is_some();
    }
    if name == "border-image-source" {
        return css_wide
            || variable_syntax == VariableSubstitutionSyntax::Valid
            || image_values::image(value, None).is_some();
    }
    if decoration::property(&name).is_some() {
        return css_wide
            || variable_syntax == VariableSubstitutionSyntax::Valid
            || decoration::serialize(&name, &value.to_ascii_lowercase(), None).is_some();
    }
    if let Some(property) = crate::svg_style::property(&name) {
        return css_wide || variable_syntax == VariableSubstitutionSyntax::Valid || property.parse(value).is_some();
    }
    // A syntactically valid var() makes the declaration valid at parse time;
    // its substituted value is checked later at computed-value time. Keep the
    // deliberately unadvertised effect stubs false: accepting a variable for
    // those properties would activate framework branches that we cannot paint.
    if variable_syntax == VariableSubstitutionSyntax::Valid && name != "filter" {
        return true;
    }
    if css_wide {
        return true;
    }
    match name {
        key if key.starts_with("font-") && crate::fonts::descriptor(key).is_some() => crate::fonts::specified(key, value).is_some(),
        "line-break" | "font-family" | "font-variant" | "letter-spacing" =>
            specified_text_paint_value(&name, value).is_some(),
        "display" => display::specified(value).is_some(),
        "writing-mode" => crate::WritingMode::parse(&value.to_ascii_lowercase()).is_some(),
        _ if scroll_snap::edges(name).is_some() => scroll_snap::expand(name, value).is_some(),
        "direction" => matches!(value.to_ascii_lowercase().as_str(), "ltr" | "rtl"),
        "position" => matches!(
            value.to_ascii_lowercase().as_str(),
            "static" | "relative" | "absolute" | "fixed" | "sticky"
        ),
        "box-sizing" => matches!(
            value.to_ascii_lowercase().as_str(),
            "content-box" | "border-box"
        ),
        "table-layout" => matches!(value.to_ascii_lowercase().as_str(), "auto" | "fixed"),
        "container-type" | "container-name" | "container" => cssom::specified_value(&name, value).is_some(),
        "font-optical-sizing" => matches!(value.to_ascii_lowercase().as_str(), "auto" | "none"),
        "font-variation-settings" => {
            value.eq_ignore_ascii_case("normal") || parse_font_variation_settings(value).is_some()
        }
        "white-space" | "white-space-collapse" | "text-wrap-mode" =>
            crate::white_space::specified(&name, value).is_some(),
        "text-overflow" => matches!(value.to_ascii_lowercase().as_str(), "clip" | "ellipsis"),
        "-webkit-line-clamp" => webkit_line_clamp_value(value).is_some(),
        "-webkit-box-orient" => matches!(
            value.to_ascii_lowercase().as_str(),
            "horizontal" | "vertical" | "inline-axis" | "block-axis"
        ),
        "overflow-wrap" | "word-wrap" => matches!(
            value.to_ascii_lowercase().as_str(),
            "normal" | "break-word" | "anywhere"
        ),
        "word-break" => matches!(
            value.to_ascii_lowercase().as_str(),
            "normal" | "break-all" | "keep-all" | "break-word"
        ),
        "text-wrap" | "text-wrap-style" => crate::white_space::specified(&name, value).is_some(),
        "text-indent" => parse_text_indent(value).is_some(),
        "animation-range" | "animation-range-start" | "animation-range-end" =>
            crate::css::serialize_animation_range(&name, value, &name).is_some(),
        "transition" | "transition-property" | "transition-delay" | "transition-duration" | "transition-timing-function" | "transition-behavior" =>
            crate::css::transitions::TransitionList::default().apply(&name, value).is_some(),
        "animation-composition" => crate::css::composition::Composite::parse(value).is_some(),
        "animation-timing-function" => split_top_level(value, ',').iter().all(|v| math::timing_function(v).is_some()),
        "animation-duration" => split_top_level(value, ',').iter().all(|v|
            v.trim().eq_ignore_ascii_case("auto") || parse_animation_time_ms(v).is_some_and(|t| t >= 0.0)),
        "animation-delay" => split_top_level(value, ',').iter().all(|v| parse_animation_time_ms(v).is_some()),
        "animation-iteration-count" => split_top_level(value, ',').iter()
            .all(|part| parse_animation_iteration_count(part).is_some()),
        "animation-direction" => split_top_level(value, ',').iter()
            .all(|part| parse_animation_direction(part).is_some()),
        "clip-path" | "-webkit-clip-path" => {
            value.eq_ignore_ascii_case("none")
                || shape::Shape::parse(value, None).is_some()
                || image_values::clip_reference(value).is_some()
        }
        "filter" => parse_filter_list(value, false).is_some(),
        "text-shadow" => parse_text_shadow(value, false).is_some(),
        "backdrop-filter" | "-webkit-backdrop-filter" => parse_filter_list(value, false).is_some(),
        "perspective" => value.eq_ignore_ascii_case("none") || parse_perspective(value).is_some(),
        "transform-box" => transform_box::TransformBox::parse(value).is_some(),
        "transform-style" => matches!(value.to_ascii_lowercase().as_str(), "preserve-3d" | "flat"),
        "backface-visibility" => matches!(value.to_ascii_lowercase().as_str(), "visible" | "hidden"),
        "perspective-origin" => parse_transform_origin(value,false).is_some(),
        "contain" => containment::parse(value).is_some(),
        "content-visibility" => specified_text_paint_value(name, value).is_some(),
        "animation-fill-mode" => split_top_level(value, ',').iter()
            .all(|part| parse_animation_fill_mode(part).is_some()),
        "animation-play-state" => split_top_level(value, ',').iter()
            .all(|part| parse_animation_play_state(part).is_some()),
        "float" => matches!(
            value.to_ascii_lowercase().as_str(),
            "none" | "left" | "right"
        ),
        "object-fit" => matches!(
            value.to_ascii_lowercase().as_str(),
            "fill" | "contain" | "cover" | "none" | "scale-down"
        ),
        "object-position" => {
            let tokens = split_ws_paren(value);
            !tokens.is_empty()
                && tokens.len() <= 4
                && tokens.iter().all(|token| {
                    matches!(*token, "left" | "right" | "top" | "bottom" | "center")
                        || token
                            .strip_suffix('%')
                            .and_then(|number| number.parse::<f32>().ok())
                            .is_some_and(f32::is_finite)
                        || px_value(token).is_some_and(f32::is_finite)
                })
        }
        "visibility" => matches!(
            value.to_ascii_lowercase().as_str(),
            "visible" | "hidden" | "collapse"
        ),
        "pointer-events" => POINTER_EVENTS.iter().any(|keyword| value.eq_ignore_ascii_case(keyword)),
        "scrollbar-gutter" => matches!(
            value.to_ascii_lowercase().as_str(),
            "auto" | "stable" | "stable both-edges"
        ),
        "overflow" | "overflow-x" | "overflow-y" => {
            parse_overflow_declaration(&name, value).is_some()
        }
        "grid-area" => {
            let parts = split_top_level(value, '/')
                .into_iter()
                .map(str::trim)
                .collect::<Vec<_>>();
            !parts.is_empty()
                && parts.len() <= 4
                && parts
                    .iter()
                    .all(|part| !part.is_empty() && parse_grid_line_kind(part).is_some())
        }
        "grid-auto-columns" | "grid-auto-rows" => parse_grid_auto_track_list(value).is_some(),
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            parse_border_shorthand(value, false).is_some()
        }
        "border-inline"
        | "border-block"
        | "border-inline-start"
        | "border-inline-end"
        | "border-block-start"
        | "border-block-end"
        | "border-inline-width"
        | "border-inline-style"
        | "border-inline-color"
        | "border-block-width"
        | "border-block-style"
        | "border-block-color"
        | "border-inline-start-width"
        | "border-inline-start-style"
        | "border-inline-start-color"
        | "border-inline-end-width"
        | "border-inline-end-style"
        | "border-inline-end-color"
        | "border-block-start-width"
        | "border-block-start-style"
        | "border-block-start-color"
        | "border-block-end-width"
        | "border-block-end-style"
        | "border-block-end-color" => supports_logical_border_declaration(&name, value),
        "border-width" => {
            let values = split_ws_paren(value)
                .iter()
                .map(|token| border_width(token))
                .collect::<Option<Vec<_>>>();
            values
                .and_then(|values| crate::border::expand_sides(&values))
                .is_some()
        }
        "border-top-width"
        | "border-right-width"
        | "border-bottom-width"
        | "border-left-width"
        | "outline-width" => border_width(value).is_some(),
        "border-style" => {
            let values = split_ws_paren(value)
                .iter()
                .map(|token| border_style(token))
                .collect::<Option<Vec<_>>>();
            values
                .and_then(|values| crate::border::expand_sides(&values))
                .is_some()
        }
        "border-top-style" | "border-right-style" | "border-bottom-style" | "border-left-style" => {
            border_style(value).is_some()
        }
        "border-color" => parse_border_colors(value, false).is_some(),
        "border-top-color"
        | "border-right-color"
        | "border-bottom-color"
        | "border-left-color"
        | "outline-color" => border_color(value, false).is_some(),
        "outline" => parse_outline_shorthand(value, false).is_some(),
        "outline-style" => outline_style(value).is_some(),
        "outline-offset" => strict_border_length(value).is_some(),
        "color" | "-webkit-text-fill-color" | "background-color" => parse_color(value).is_some(),
        "color-scheme" => {
            let tokens: Vec<&str> = value.split_whitespace().collect();
            !tokens.is_empty()
                && tokens.iter().all(|token| {
                    matches!(
                        token.to_ascii_lowercase().as_str(),
                        "normal" | "light" | "dark" | "only"
                    )
                })
                && tokens.iter().any(|token| {
                    matches!(
                        token.to_ascii_lowercase().as_str(),
                        "normal" | "light" | "dark"
                    )
                })
        }
        _ => supports_conservative_known_value(&name, value),
    }
}

/// CSS.supports() parses a declaration value, not an entire declaration list.
/// A top-level semicolon, brace, or `!important` therefore makes the overload
/// invalid. Delimiters inside strings or functions remain ordinary tokens.
pub(crate) fn has_invalid_supports_value_syntax(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut depth = 0i32;
    let mut quote = None;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        match byte {
            b'\\' => index += 1,
            b'\'' | b'"' => quote = Some(byte),
            b'(' | b'[' => depth += 1,
            b')' | b']' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            b';' | b'{' | b'}' if depth == 0 => return true,
            b'!' if depth == 0
                && value[index + 1..]
                    .trim_start()
                    .get(..9)
                    .is_some_and(|word| word.eq_ignore_ascii_case("important")) =>
            {
                return true;
            }
            _ => {}
        }
        index += 1;
    }
    depth != 0 || quote.is_some()
}

pub(crate) fn has_top_level_variable_forbidden_token(value: &str) -> Option<bool> {
    let bytes = value.as_bytes();
    let mut stack = Vec::new();
    let mut quote = None;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if let Some(active) = quote {
            if byte == b'\\' {
                index += 2;
                continue;
            }
            if byte == active {
                quote = None;
            }
        } else {
            match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'\\' => {
                    index += 2;
                    continue;
                }
                b'(' | b'[' | b'{' => stack.push(byte),
                close @ (b')' | b']' | b'}') => {
                    let expected = match close {
                        b')' => b'(',
                        b']' => b'[',
                        _ => b'{',
                    };
                    if stack.pop() != Some(expected) {
                        return None;
                    }
                }
                b'!' | b';' if stack.is_empty() => return Some(true),
                _ => {}
            }
        }
        index += 1;
    }
    stack.is_empty().then_some(false)
}

fn valid_custom_property_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("--") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    let mut escaped = false;
    for character in rest.chars() {
        if escaped {
            if matches!(character, '\n' | '\r' | '\u{c}') {
                return false;
            }
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if !(character.is_alphanumeric() || character == '-' || character == '_' || !character.is_ascii()) {
            return false;
        }
    }
    !escaped
}

pub(crate) fn supports_single_url(value: &str) -> bool {
    let value = value.trim();
    if !value
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("url("))
        || !value.ends_with(')')
    {
        return false;
    }
    let mut depth = 0i32;
    let mut quote = None;
    let mut escaped = false;
    for (index, character) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return index + character.len_utf8() == value.len()
                        && parse_url(value).is_some();
                }
            }
            _ => {}
        }
    }
    false
}

fn supports_conservative_known_value(name: &str, value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    let finite_number = |input: &str| {
        input
            .trim()
            .parse::<f32>()
            .ok()
            .is_some_and(|number| number.is_finite())
    };
    let dimension = |input: &str, auto: bool| {
        let input = input.trim();
        (auto && input.eq_ignore_ascii_case("auto"))
            || (!matches!(dimension_value(input), crate::Dimension::Auto)
                && resolve_contextual_length(input, 16.0, 16.0, 1.0, 1.0, 100.0).is_some())
            || (input.contains('(')
                && resolve_contextual_length(input, 16.0, 16.0, 1.0, 1.0, 100.0).is_some())
    };
    let dimensions = |input: &str, auto: bool, max: usize| {
        let tokens = split_ws_paren(input);
        !tokens.is_empty()
            && tokens.len() <= max
            && tokens.iter().all(|token| dimension(token, auto))
    };
    match name {
        "word-spacing" => specified_text_paint_value("word-spacing", value).is_some(),
        "width" | "inline-size" | "height" | "block-size" | "min-width" | "min-inline-size" | "min-height"
        | "min-block-size" | "max-width" | "max-inline-size" | "max-height" | "max-block-size"
        => size_keyword::Keyword::parse(value).is_some() || if name.starts_with("max-") {
            lower == "none" || dimension(value, false)
        } else { dimension(value, true) },
        "flex-basis" => parse_flex_basis(value).is_some(),
        "margin" | "margin-inline" | "margin-block" => dimensions(value, true, 4),
        "margin-top"
        | "margin-right"
        | "margin-bottom"
        | "margin-left"
        | "margin-inline-start"
        | "margin-inline-end"
        | "margin-block-start"
        | "margin-block-end" => dimension(value, true),
        "padding" | "padding-inline" | "padding-block" | "inset" => dimensions(value, false, 4),
        "padding-top"
        | "padding-right"
        | "padding-bottom"
        | "padding-left"
        | "padding-inline-start"
        | "padding-inline-end"
        | "padding-block-start"
        | "padding-block-end" => dimension(value, false),
        "top" | "right" | "bottom" | "left" | "inset-inline" | "inset-block" => {
            dimensions(value, true, 2)
        }
        "inset-inline-start" | "inset-inline-end" | "inset-block-start" | "inset-block-end" => {
            dimension(value, true)
        }
        "aspect-ratio" => aspect_ratio::AspectRatio::parse(value).is_some(),
        name if alignment::property(name) => alignment::expand(name,value).is_some(),
        "flex-flow" => parse_flex_flow_shorthand(value).is_some(),
        "flex-direction" => matches!(
            lower.as_str(),
            "row" | "row-reverse" | "column" | "column-reverse"
        ),
        "flex-wrap" => matches!(lower.as_str(), "nowrap" | "wrap" | "wrap-reverse"),
        "flex-grow" | "flex-shrink" => {
            finite_number(value)
                && value
                    .trim()
                    .parse::<f32>()
                    .is_ok_and(|number| number >= 0.0)
        }
        "flex" => supports_flex_value(value),
        "order" => value.trim().parse::<i32>().is_ok(),
        "opacity" => css_opacity(value).is_some(),
        "mix-blend-mode" => blend_keyword(value).is_some(),
        "isolation" => matches!(lower.as_str(), "auto" | "isolate"),
        "z-index" => lower == "auto" || value.trim().parse::<i32>().is_ok(),
        "clear" => matches!(
            lower.as_str(),
            "none" | "left" | "right" | "both" | "inline-start" | "inline-end"
        ),
        "vertical-align" => matches!(
            lower.as_str(),
            "top" | "baseline" | "text-top" | "middle" | "bottom" | "text-bottom"
        ),
        "border-collapse" => matches!(lower.as_str(), "collapse" | "separate"),
        "border-spacing" => dimensions(value, false, 2),
        "column-count" | "-webkit-column-count" => {
            lower == "auto" || parse_column_count(value).is_some()
        }
        "columns" | "-webkit-columns" => parse_columns(value).is_some(),
        "break-inside" => matches!(lower.as_str(), "auto" | "avoid" | "avoid-column"),
        "-webkit-column-break-inside" => matches!(lower.as_str(), "auto" | "avoid"),
        "grid-auto-flow" => parse_grid_auto_flow(value).is_some(),
        "grid-template-columns" | "grid-template-rows" | "grid-template-areas" => {
            grid_template::longhand(name, value).is_some()
        }
        "grid-column" | "grid-row" => grid_placement_declaration_is_valid(value, true),
        "grid-column-start" | "grid-column-end" | "grid-row-start" | "grid-row-end" => {
            parse_grid_line_kind(value).is_some()
        }
        "transform-origin" => parse_transform_origin(value,true).is_some(),
        "translate" => lower == "none" || translate_components(value).is_some(),
        "rotate" => lower == "none" || rotation::Rotation::parse(value).is_some(),
        "scale" => lower == "none" || scale_components(value).is_some(),
        "transform" => supports_transform_value(value),
        "background-color" | "color" | "-webkit-text-fill-color" => parse_color(value).is_some(),
        "background-image" | "mask-image" | "-webkit-mask-image" => {
            image_values::images(value, None).is_some()
        }
        "background-repeat" | "mask-repeat" | "-webkit-mask-repeat" => {
            parse_image_repeat(value).is_some()
        }
        "background-size" | "mask-size" | "-webkit-mask-size" => {
            matches!(lower.as_str(), "auto" | "cover" | "contain")
                || parse_background_size(value).is_some()
        }
        "background-origin" => parse_background_origin(value).is_some(),
        "background-clip" | "-webkit-background-clip" => parse_background_clip(value).is_some(),
        "font-size" => is_font_size_token(value),
        "font-weight" => specified_font_weight(value).is_some(),
        "font-family" => !value.trim().is_empty(),
        "font-style" => lower == "normal" || lower == "italic" || lower.starts_with("oblique"),
        "text-align" => matches!(
            lower.as_str(),
            "left" | "right" | "start" | "end" | "center" | "justify"
        ),
        "text-transform" => matches!(
            lower.as_str(),
            "none" | "uppercase" | "lowercase" | "capitalize"
        ),
        "column-rule" => column_rule(value).is_some(),
        "text-decoration" | "text-emphasis" => text_decoration::shorthand(&name, value).is_some(),
        "line-height" => lower == "normal" || finite_number(value) || dimension(value, false),
        "gap" | "grid-gap" => {
            let parts = split_ws_paren(value);
            (1..=2).contains(&parts.len()) && parts.iter().all(|part| part.eq_ignore_ascii_case("normal") || dimension(part, false))
        }
        "row-gap" | "grid-row-gap" | "column-gap" | "grid-column-gap" | "-webkit-column-gap" => {
            lower == "normal" || dimension(value, false)
        }
        "counter-reset" | "counter-increment" | "counter-set" => {
            parse_counter_directives(value, 0).is_some()
        }
        "list-style-type" => list_style_keyword(value.trim()).is_some() || crate::css::counter_style::type_name(value).is_some(),
        "list-style" => list_style::parts(value).is_some(),
        "animation-name" => split_top_level(value, ',').iter().all(|part|
            part.trim().eq_ignore_ascii_case("none") || keyframe_name(part).is_some()),
        "animation" => !value.trim().is_empty(),
        "font" => apply_font_shorthand(&mut LayoutStyle::default(), value),
        "box-shadow" | "-webkit-box-shadow" => image_values::serialize("box-shadow", value, None).is_some(),
        "grid-template" | "grid" => expand_grid(name, value).is_some(),
        "fill" | "stroke" => parse_color(value).is_some() || svgtypes::Paint::from_str(value).is_ok(),
        "background" | "stroke-width" | "letter-spacing" | "will-change" => false,
        _ => false,
    }
}

fn supports_flex_value(value: &str) -> bool {
    flex_shorthand_value(value).is_some()
}

fn supports_transform_value(value: &str) -> bool {
    if value.trim().eq_ignore_ascii_case("none") {
        return true;
    }
    parse_transform_ops(value).is_some()
}

// Keep each longhand list independently: CSS repeats shorter lists to match
// animation-name, and later declarations may replace only one list.
fn apply_animation_lists(style: &mut LayoutStyle, name: &str, value: &str) {
    if !matches!(name, "animation" | "animation-name" | "animation-duration" | "animation-delay"
        | "animation-iteration-count" | "animation-direction" | "animation-fill-mode" | "animation-play-state" | "animation-timing-function") {
        return;
    }
    let parts = if value.contains(',') { split_top_level(value, ',') } else { vec![value] };
    if name == "animation" && parts.len() == 1 {
        style.animation_lists = None;
        return;
    }
    if parts.len() == 1 && style.animation_lists.is_none() { return; }
    let mut lists = style.animation_lists.take()
        .unwrap_or_else(|| Box::new(crate::AnimationLists::from_style(style)));
    let collect_curves = matches!(name, "animation" | "animation-timing-function");
    if collect_curves { lists.curves.clear(); }
    let values: Vec<_> = parts.iter().map(|part| {
        let mut entry = LayoutStyle::default();
        apply_value(&mut entry, name, part.trim());
        if collect_curves { lists.curves.push((entry.animation_curve, entry.animation_curve_text)); }
        (entry.animation_name, entry.animation_timing)
    }).collect();
    match name {
        "animation" => {
            lists.names = values.iter().map(|(name, _)| name.clone()).collect();
            lists.durations = values.iter().map(|(_, t)| t.duration_ms).collect();
            lists.delays = values.iter().map(|(_, t)| t.delay_ms).collect();
            lists.iterations = values.iter().map(|(_, t)| t.iteration_count).collect();
            lists.directions = values.iter().map(|(_, t)| t.direction).collect();
            lists.fills = values.iter().map(|(_, t)| t.fill_mode).collect();
            lists.states = values.iter().map(|(_, t)| t.play_state).collect();
        }
        "animation-name" => lists.names = values.iter().map(|(name, _)| name.clone()).collect(),
        "animation-duration" => lists.durations = values.iter().map(|(_, t)| t.duration_ms).collect(),
        "animation-delay" => lists.delays = values.iter().map(|(_, t)| t.delay_ms).collect(),
        "animation-iteration-count" => lists.iterations = values.iter().map(|(_, t)| t.iteration_count).collect(),
        "animation-direction" => lists.directions = values.iter().map(|(_, t)| t.direction).collect(),
        "animation-fill-mode" => lists.fills = values.iter().map(|(_, t)| t.fill_mode).collect(),
        "animation-play-state" => lists.states = values.iter().map(|(_, t)| t.play_state).collect(),
        _ => {}
    }
    style.animation_lists = Some(lists);
}

fn apply_animation_shorthand(style: &mut LayoutStyle, value: &str) {
    let first = split_top_level(value, ',')
        .into_iter()
        .next()
        .unwrap_or("")
        .trim();
    if first.is_empty() {
        return;
    }
    if matches!(
        first.to_ascii_lowercase().as_str(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer"
    ) {
        style.animation_name = None;
        style.animation_timing = crate::AnimationTiming::default();
        return;
    }

    let mut name = None;
    let mut timing = crate::AnimationTiming::default();
    let mut time_count = 0usize;
    let (mut direction_set, mut fill_set, mut play_set, mut iterations_set) = (false,false,false,false);
    let mut curve = None;
    for token in split_ws_paren(first) {
        let lower = token.to_ascii_lowercase();
        let timing_keyword = matches!(
            lower.as_str(),
            "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out"
        ) || lower.starts_with("cubic-bezier(")
            || lower.starts_with("steps(")
            || lower.starts_with("linear(");
        if lower == "auto" && time_count == 0 {
            time_count = 1;
        } else if let Some(time) = parse_animation_time_ms(&lower) {
            if time_count == 0 {
                if time < 0.0 {
                    return;
                }
                timing.duration_ms = time;
            } else if time_count == 1 {
                timing.delay_ms = time;
            } else {
                return;
            }
            time_count += 1;
        } else if let Some(direction) = parse_animation_direction(&lower).filter(|_| !direction_set) {
            direction_set = true;
            timing.direction = direction;
        } else if let Some(fill) = parse_animation_fill_mode(&lower).filter(|_| !fill_set) {
            fill_set = true;
            timing.fill_mode = fill;
        } else if let Some(play_state) = parse_animation_play_state(&lower).filter(|_| !play_set) {
            play_set = true;
            timing.play_state = play_state;
        } else if let Some(iterations) = parse_animation_iteration_count(&lower).filter(|_| !iterations_set) {
            iterations_set = true;
            timing.iteration_count = iterations;
        } else if curve.is_none() && (timing_keyword || lower == "step-start" || lower == "step-end") {
            let Some(parsed) = crate::css::easing::parse(&lower) else { return; };
            let text = crate::css::easing::css(&parsed, &lower, false);
            curve = Some((parsed, text));
        } else if lower == "none" {
            if name.is_some() {
                return;
            }
        } else if name.is_none() {
            let Some(parsed) = keyframe_name(token) else { return; };
            name = Some(parsed);
        } else {
            return;
        }
    }
    let (curve, text) = curve.unwrap_or((crate::css::easing::Easing::Bezier([0.25,0.1,0.25,1.0]), "ease".into()));
    style.animation_curve = Some(Box::new(curve));
    style.animation_curve_text = Some(text);
    style.animation_name = name;
    style.animation_timing = timing;
}

#[cfg(feature = "paint")]
pub fn expand_animation_shorthand(value: &str) -> Option<Vec<String>> {
    let names = ["animation-duration", "animation-timing-function", "animation-delay", "animation-iteration-count",
        "animation-direction", "animation-fill-mode", "animation-play-state", "animation-name"];
    let mut columns = vec![String::new(); names.len()];
    for part in split_top_level(value, ',') {
        let mut style = LayoutStyle::default();
        apply_animation_shorthand(&mut style, part);
        style.animation_curve.as_ref()?;
        let tokens = split_ws_paren(part);
        let mut times = tokens.iter().copied().filter(|token| token.eq_ignore_ascii_case("auto") || parse_animation_time_ms(token).is_some());
        for (column, name) in columns.iter_mut().zip(names) {
            let text = match name {
                "animation-duration" => times.next().unwrap_or("auto").to_ascii_lowercase(),
                "animation-delay" => times.next().unwrap_or("0s").to_ascii_lowercase(),
                _ => crate::css::animation_controls::computed(&style, name)?,
            };
            if !column.is_empty() { column.push_str(", "); }
            column.push_str(&text);
        }
    }
    columns.extend(["auto".into(), "normal".into(), "normal".into()]);
    Some(columns)
}

#[cfg(feature = "paint")]
pub fn serialize_animation_control(property: &str, value: &str, requested: &str) -> Option<String> {
    if !supports_declaration(property,value) { return None; }
    if property == "animation-timing-function" && requested == property {
        return split_top_level(value, ',').into_iter().map(|part| {
            math::timing_function(part)?.specified(crate::color::number, math::easing_argument_css)
        }).collect::<Option<Vec<_>>>().map(|items| items.join(", "));
    }
    let mut style = LayoutStyle::default();
    apply_value(&mut style,property,value);
    crate::css::animation_controls::computed(&style,requested)
}

pub fn keyframe_number(input: &str) -> Option<f32> {
    let mut source = cssparser::ParserInput::new(input);
    let mut parser = cssparser::Parser::new(&mut source);
    let value = parse_font_variation_number(&mut parser)?;
    parser.expect_exhausted().ok()?;
    Some(value)
}

pub fn serialize_easing(input: &str) -> Option<String> {
    let curve = crate::css::easing::parse(input)?;
    Some(crate::css::easing::css(&curve, input, false))
}

pub fn keyframe_rule_name(input: &str) -> Option<String> {
    parse_keyframe_name(input, true)
}

pub(crate) fn keyframe_name(input: &str) -> Option<String> {
    parse_keyframe_name(input, false)
}

fn parse_keyframe_name(input: &str, rule: bool) -> Option<String> {
    let mut source = cssparser::ParserInput::new(input);
    let mut parser = cssparser::Parser::new(&mut source);
    let name = match parser.next().ok()? {
        cssparser::Token::QuotedString(value) if !value.is_empty() => value.to_string(),
        cssparser::Token::Ident(value) if !matches!(value.to_ascii_lowercase().as_str(),
            "none" | "default" | "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule"
        ) => value.to_string(),
        _ => return None,
    };
    if rule { parser.expect_curly_bracket_block().ok()?; }
    parser.expect_exhausted().ok()?;
    Some(name)
}

fn parse_animation_direction(value: &str) -> Option<crate::AnimationDirection> {
    match value.trim().to_ascii_lowercase().as_str() {
        "normal" => Some(crate::AnimationDirection::Normal),
        "reverse" => Some(crate::AnimationDirection::Reverse),
        "alternate" => Some(crate::AnimationDirection::Alternate),
        "alternate-reverse" => Some(crate::AnimationDirection::AlternateReverse),
        _ => None,
    }
}

fn parse_animation_fill_mode(value: &str) -> Option<crate::AnimationFillMode> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => Some(crate::AnimationFillMode::None),
        "forwards" => Some(crate::AnimationFillMode::Forwards),
        "backwards" => Some(crate::AnimationFillMode::Backwards),
        "both" => Some(crate::AnimationFillMode::Both),
        _ => None,
    }
}

fn parse_animation_play_state(value: &str) -> Option<crate::AnimationPlayState> {
    match value.trim().to_ascii_lowercase().as_str() {
        "running" => Some(crate::AnimationPlayState::Running),
        "paused" => Some(crate::AnimationPlayState::Paused),
        _ => None,
    }
}

fn parse_animation_iteration_count(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("infinite") {
        return Some(f32::INFINITY);
    }
    value
        .parse::<f32>()
        .ok()
        .filter(|count| count.is_finite() && *count >= 0.0)
}

pub(crate) fn parse_animation_time_ms(value: &str) -> Option<f32> {
    let value = value.trim();
    if value.contains('(') {
        return math::seconds(value).map(|s| (s * 1000.).clamp(-f32::MAX, f32::MAX));
    }
    let end = value.len();
    let ms = value.get(end.saturating_sub(2)..)?.eq_ignore_ascii_case("ms");
    let suffix = if ms { 2 } else { 1 };
    if !ms && !value.get(end.checked_sub(1)?..)?.eq_ignore_ascii_case("s") { return None; }
    let n = value[..end - suffix].parse::<f32>().ok()?;
    n.is_finite().then_some(if ms { n } else { n * 1000. })
}

/// Parse the common CSS Box Alignment values that taffy can represent.
///
/// The outer option distinguishes an invalid declaration from `auto`, which
/// resets a preceding declaration to the inherited item-alignment behavior.
fn self_alignment_value(value: &str) -> Option<Option<taffy::AlignSelf>> {
    let normalized = value.trim().to_ascii_lowercase();
    let alignment = match normalized.as_str() {
        "auto" => return Some(None),
        "normal" => taffy::AlignSelf::NORMAL,
        "start" | "self-start" => taffy::AlignSelf::START,
        "end" | "self-end" => taffy::AlignSelf::END,
        "flex-start" => taffy::AlignSelf::FLEX_START,
        "flex-end" => taffy::AlignSelf::FLEX_END,
        "center" => taffy::AlignSelf::CENTER,
        "baseline" | "first baseline" => taffy::AlignSelf::BASELINE,
        "last baseline" => taffy::AlignSelf::LAST_BASELINE,
        "stretch" => taffy::AlignSelf::STRETCH,
        "safe start" | "safe self-start" => taffy::AlignSelf::SAFE_START,
        "safe end" | "safe self-end" => taffy::AlignSelf::SAFE_END,
        "safe flex-start" => taffy::AlignSelf::SAFE_FLEX_START,
        "safe flex-end" => taffy::AlignSelf::SAFE_FLEX_END,
        "safe center" => taffy::AlignSelf::SAFE_CENTER,
        "unsafe start" | "unsafe self-start" => taffy::AlignSelf::START,
        "unsafe end" | "unsafe self-end" => taffy::AlignSelf::END,
        "unsafe flex-start" => taffy::AlignSelf::FLEX_START,
        "unsafe flex-end" => taffy::AlignSelf::FLEX_END,
        "unsafe center" => taffy::AlignSelf::CENTER,
        _ => return None,
    };
    Some(Some(alignment))
}

fn content_alignment_value(value: &str) -> Option<taffy::AlignContent> {
    let normalized = value.trim().to_ascii_lowercase();
    Some(match normalized.as_str() {
        "normal" | "stretch" => taffy::AlignContent::STRETCH,
        "start" => taffy::AlignContent::START,
        "end" => taffy::AlignContent::END,
        "flex-start" => taffy::AlignContent::FLEX_START,
        "flex-end" => taffy::AlignContent::FLEX_END,
        "center" => taffy::AlignContent::CENTER,
        "space-between" => taffy::AlignContent::SPACE_BETWEEN,
        "space-around" => taffy::AlignContent::SPACE_AROUND,
        "space-evenly" => taffy::AlignContent::SPACE_EVENLY,
        "safe start" => taffy::AlignContent::SAFE_START,
        "safe end" => taffy::AlignContent::SAFE_END,
        "safe flex-start" => taffy::AlignContent::SAFE_FLEX_START,
        "safe flex-end" => taffy::AlignContent::SAFE_FLEX_END,
        "safe center" => taffy::AlignContent::SAFE_CENTER,
        "unsafe start" => taffy::AlignContent::START,
        "unsafe end" => taffy::AlignContent::END,
        "unsafe flex-start" => taffy::AlignContent::FLEX_START,
        "unsafe flex-end" => taffy::AlignContent::FLEX_END,
        "unsafe center" => taffy::AlignContent::CENTER,
        _ => return None,
    })
}

fn parse_transform(style: &mut LayoutStyle, value: &str) {
    let v = value.trim();
    if v.is_empty() {
        return;
    }
    if matches!(
        v.to_ascii_lowercase().as_str(),
        "none" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        style.transform_declared = true;
        style.transform_ops.clear();
        set_containing_block_trigger(style, crate::CB_TRIGGER_TRANSFORM, false);
        return;
    }
    let Some(operations) = parse_transform_ops(v) else {
        return;
    };
    style.transform_declared = true;
    style.transform_ops = operations;
    set_containing_block_trigger(style, crate::CB_TRIGGER_TRANSFORM, true);
}

pub(crate) fn svg_transform_ops(value: &str) -> Option<Vec<crate::TransformOp>> {
    use crate::{Affine2, TransformLength, TransformOp};
    use svgtypes::TransformListToken;
    let px = |value: f64| TransformLength::px(value as f32);
    svgtypes::TransformListParser::from(value).map(|token| {
        Some(match token.ok()? {
            TransformListToken::Matrix { a, b, c, d, e, f } => TransformOp::Matrix(Affine2 {
                a: a as f32, b: b as f32, c: c as f32, d: d as f32, e: e as f32, f: f as f32,
            }),
            TransformListToken::Translate { tx, ty } => TransformOp::Translate(px(tx), px(ty)),
            TransformListToken::Scale { sx, sy } => TransformOp::Scale(sx as f32, sy as f32),
            TransformListToken::Rotate { angle } => TransformOp::Rotate(angle as f32),
            TransformListToken::SkewX { angle } => TransformOp::SkewX(angle),
            TransformListToken::SkewY { angle } => TransformOp::SkewY(angle),
        })
    }).collect()
}

pub(crate) fn apply_svg_transform_ops(style: &mut LayoutStyle, ops: Vec<crate::TransformOp>) {
    set_containing_block_trigger(style, crate::CB_TRIGGER_TRANSFORM, !ops.is_empty());
    style.transform_ops = ops;
}

fn parse_transform_length(value: &str) -> Option<crate::TransformLength> {
    let value = value.trim();
    if !value.contains('(') {
        let dimension = dimension_value(value);
        if dimension != crate::Dimension::Auto {
            return Some(crate::TransformLength { value: dimension, expression: None });
        }
    }
    if let Some(px) = math::Calculation::parse(value, math::Grammar::Length).and_then(|c| c.absolute()) {
        return Some(crate::TransformLength::px(px as f32));
    }
    if let Some(calculation) = math::Calculation::parse(value, math::Grammar::LengthPercent) {
        if value.contains('\\') {
            return Some(crate::TransformLength { value: crate::Dimension::Px(0.), expression: Some(calculation.css(None)?) });
        }
    } else {
        let functions = obscura_dom::matrix::functions(value)?;
        let [(name, arguments)] = functions.as_slice() else { return None };
        if !name.eq_ignore_ascii_case("var") { return None; }
        let parts = split_top_level(arguments, ',');
        if !(1..=2).contains(&parts.len()) || !parts[0].trim().starts_with("--") || parts[0].trim().len() <= 2
            || parts.get(1).is_some_and(|fallback| parse_transform_length(fallback).is_none()) {
            return None;
        }
    }
    Some(crate::TransformLength { value: crate::Dimension::Px(0.), expression: Some(value.to_owned()) })
}

fn parse_transform_z_length(value: &str) -> Option<crate::TransformLength> {
    // The Z coordinate is `<length>`, not `<length-percentage>`.
    if value.contains('%') {
        return None;
    }
    parse_transform_length(value)
}

fn parse_perspective(value: &str) -> Option<crate::TransformLength> {
    if value.trim().parse::<f32>().is_ok_and(|v| v != 0.) { return None; }
    let length = parse_transform_z_length(value)?;
    match length.value.resolve(1., 1., 1., 1.) {
        crate::Dimension::Px(v) if v >= 0. && v.is_finite() => Some(length),
        _ => None,
    }
}

mod transform_functions;
pub use transform_functions::dom_matrix;

fn parse_transform_ops(value: &str) -> Option<Vec<crate::TransformOp>> {
    obscura_dom::matrix::transform_list(value, math::absolute_number, |(m, is_2d)| {
        let m = m.map(|v| v as f32);
        if is_2d {
            crate::TransformOp::Matrix(crate::Affine2 { a: m[0], b: m[1], c: m[4], d: m[5], e: m[12], f: m[13] })
        } else { crate::TransformOp::Matrix3d(crate::Matrix4(m)) }
    }, transform_functions::retained)
}

pub(crate) fn angle_degrees(value: &str) -> Option<f32> {
    fn primitive(value: &str) -> Option<f32> {
        let value = value.trim().to_ascii_lowercase();
        if let Some(number) = value.strip_suffix("deg") {
            number.trim().parse().ok()
        } else if let Some(number) = value.strip_suffix("grad") {
            number.trim().parse::<f32>().ok().map(|value| value * 0.9)
        } else if let Some(number) = value.strip_suffix("rad") {
            number.trim().parse::<f32>().ok().map(f32::to_degrees)
        } else if let Some(number) = value.strip_suffix("turn") {
            number.trim().parse::<f32>().ok().map(|value| value * 360.0)
        } else if value == "0" {
            Some(0.0)
        } else {
            None
        }
    }

    let value = value.trim();
    if value.contains('(') { return math::degrees(value); }
    primitive(value).filter(|value| value.is_finite())
}

fn origin_tokens(value: &str, allow_z: bool) -> Option<(&str, &str, Option<&str>)> {
    let tokens = split_ws_paren(value);
    let (x, y, z) = match tokens.as_slice() {
        [single] if matches!(*single, "top" | "bottom") => ("center", *single, None),
        [single] => (*single, "center", None),
        [x, y] => (*x, *y, None),
        [x, y, z] if allow_z => (*x, *y, Some(*z)),
        _ => return None,
    };
    let keyword = |v| matches!(v, "left" | "right" | "center" | "top" | "bottom");
    let swapped = matches!(x, "top" | "bottom") || matches!(y, "left" | "right");
    if swapped && !(keyword(x) && keyword(y)) { return None; }
    Some(if swapped { (y, x, z) } else { (x, y, z) })
}

fn parse_transform_origin(value: &str, allow_z: bool) -> Option<([crate::TransformLength;2], Option<crate::TransformLength>)> {
    let lower = value.to_ascii_lowercase();
    if !allow_z {
        let words = split_ws_paren(&lower);
        if words.len() == 3 { return None; }
        let (x, y) = gradient::position_components(&words, None, true)?;
        return Some(([parse_transform_length(&x)?, parse_transform_length(&y)?], None));
    }
    let (x, y, z) = origin_tokens(&lower, allow_z)?;
    let z = match z { Some(token) => Some(parse_transform_z_length(token)?), None => None };
    let axis = |token: &str, low: &str, high: &str| {
        let fraction = match token.to_ascii_lowercase().as_str() {
            "center" => 0.5,
            v if v == low => 0.,
            v if v == high => 1.,
            _ => return parse_transform_length(token),
        };
        Some(crate::TransformLength { value:crate::Dimension::Percent(fraction), expression:None })
    };
    let axes = [axis(x, "left", "right")?, axis(y, "top", "bottom")?];
    Some((axes,z))
}

fn scale_components(value: &str) -> Option<[f32; 3]> {
    let tokens = split_ws_paren(value);
    match tokens.as_slice() {
        [x] => { let x = scale_number(x)?; Some([x, x, 1.]) }
        [x, y] => Some([scale_number(x)?, scale_number(y)?, 1.]),
        [x, y, z] => Some([scale_number(x)?, scale_number(y)?, scale_number(z)?]),
        _ => None,
    }
}

fn translate_components(value: &str) -> Option<[crate::TransformLength; 3]> {
    let tokens = split_ws_paren(value);
    let (x, y, z) = match tokens.as_slice() {
        [x] => (*x, "0px", "0px"),
        [x, y] => (*x, *y, "0px"),
        [x, y, z] => (*x, *y, *z),
        _ => return None,
    };
    Some([parse_transform_length(x)?, parse_transform_length(y)?, parse_transform_z_length(z)?])
}

fn parse_individual_scale(style: &mut LayoutStyle, value: &str) {
    if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "none" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        style.individual_scale = None;
        style.individual_scale_z = None;
        set_containing_block_trigger(style, crate::CB_TRIGGER_SCALE, false);
        return;
    }
    let Some([x, y, z]) = scale_components(value) else { return; };
    style.individual_scale = Some((x, y));
    style.individual_scale_z = (z != 1.).then_some(z);
    set_containing_block_trigger(style, crate::CB_TRIGGER_SCALE, true);
}

fn parse_individual_rotate(style: &mut LayoutStyle, value: &str) {
    let value = value.trim();
    if matches!(
        value.to_ascii_lowercase().as_str(),
        "none" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        style.individual_rotate = None;
        style.individual_rotate_axis = None;
        set_containing_block_trigger(style, crate::CB_TRIGGER_ROTATE, false);
        return;
    }
    let Some(rotation) = rotation::Rotation::parse(value) else {
        return;
    };
    style.individual_rotate = Some(rotation.degrees);
    style.individual_rotate_axis = (rotation.axis != rotation::Z).then_some(rotation.axis);
    set_containing_block_trigger(style, crate::CB_TRIGGER_ROTATE, true);
}

fn parse_individual_translate(style: &mut LayoutStyle, value: &str) {
    let value = value.trim();
    if matches!(
        value.to_ascii_lowercase().as_str(),
        "none" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        style.individual_translate = None;
        style.individual_translate_z = None;
        style.individual_translate_expressions = [None, None];
        set_containing_block_trigger(style, crate::CB_TRIGGER_TRANSLATE, false);
        return;
    }

    let Some([x, y, z]) = translate_components(value) else { return; };
    style.individual_translate = Some((x.value, y.value));
    style.individual_translate_expressions = [x.expression, y.expression];
    style.individual_translate_z = (z != crate::TransformLength::px(0.)).then(|| Box::new(z));
    set_containing_block_trigger(style, crate::CB_TRIGGER_TRANSLATE, true);
}

fn set_containing_block_trigger(style: &mut LayoutStyle, trigger: u16, enabled: bool) {
    if enabled {
        style.containing_block_triggers |= trigger;
    } else {
        style.containing_block_triggers &= !trigger;
    }
}

/// Parse a unitless scale factor. A trailing `%` (`scale(50%)`) is accepted and
/// divided by 100, matching the individual `scale` property's percentage form.
fn scale_number(s: &str) -> Option<f32> {
    let t = s.trim();
    if t.contains('(') { return math::number_percentage(t); }
    if let Some(p) = t.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .map(|value| value / 100.0)
            .filter(|value| value.is_finite());
    }
    t.parse::<f32>().ok().filter(|value| value.is_finite())
}

/// Parse a CSS grid track list (`min-content 1fr min-content`, `12.25rem
/// minmax(0,1fr)`) into taffy sizing functions. Tokenizes respecting the
/// parentheses in `minmax(...)` / `fit-content(...)`.
#[repr(align(8))]
#[derive(Debug)]
pub(crate) struct GridCalcExpression {
    pub(crate) expression: String,
    em_px: std::sync::atomic::AtomicU32,
    rem_px: std::sync::atomic::AtomicU32,
    vw: std::sync::atomic::AtomicU32,
    vh: std::sync::atomic::AtomicU32,
    context_initialized: std::sync::atomic::AtomicBool,
    signed: bool,
}

impl PartialEq for GridCalcExpression {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl GridCalcExpression {
    fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        if !(value.starts_with("calc(")
            || value.starts_with("min(")
            || value.starts_with("max(")
            || value.starts_with("clamp(")
            || value.starts_with("round("))
        {
            return None;
        }

        // Track math is resolved late against the actual grid-axis basis.
        // Accept only supported length units, numbers, and math function
        // names. The computed font and viewport contexts are attached by the
        // top-down style pass before Taffy resolves the percentage basis.
        for word in value
            .split(|character: char| !character.is_ascii_alphabetic() && character != '-')
            .filter(|word| !word.is_empty() && *word != "-")
        {
            if !matches!(
                word,
                "calc"
                    | "min"
                    | "max"
                    | "clamp"
                    | "round"
                    | "nearest"
                    | "up"
                    | "down"
                    | "to-zero"
                    | "px"
                    | "pt"
                    | "em"
                    | "rem"
                    | "ex"
                    | "vw"
                    | "vh"
                    | "dvw"
                    | "dvh"
                    | "svw"
                    | "svh"
                    | "lvw"
                    | "lvh"
                    | "vmin"
                    | "vmax"
            ) {
                return None;
            }
        }

        // Probe more than one basis so malformed expressions and non-finite
        // arithmetic never become an opaque Taffy handle.
        for basis in [0.0, 100.0] {
            let resolved = resolve_contextual_length(&value, 16.0, 16.0, 10.0, 10.0, basis)?;
            if !resolved.is_finite() {
                return None;
            }
        }
        Some(Self {
            expression: value,
            em_px: std::sync::atomic::AtomicU32::new(16.0f32.to_bits()),
            rem_px: std::sync::atomic::AtomicU32::new(16.0f32.to_bits()),
            vw: std::sync::atomic::AtomicU32::new(0.0f32.to_bits()),
            vh: std::sync::atomic::AtomicU32::new(0.0f32.to_bits()),
            context_initialized: std::sync::atomic::AtomicBool::new(false),
            signed: false,
        })
    }

    fn percentage_inset(value: &str) -> Option<std::sync::Arc<Self>> {
        value.contains('%').then(|| Self::parse(value)).flatten().map(|calc| std::sync::Arc::new(Self { signed: true, ..calc }))
    }

    fn set_context(&self, em_px: f32, rem_px: f32, vw: f32, vh: f32) {
        use std::sync::atomic::Ordering;
        // Viewport units are used values and must follow every new layout
        // viewport, including repeated calls through the public LayoutNode API.
        self.vw.store(vw.to_bits(), Ordering::Relaxed);
        self.vh.store(vh.to_bits(), Ordering::Relaxed);
        // A cloned handle represents the same computed track value. In
        // particular, explicit `inherit` must preserve the parent's em basis
        // even when the child has a different font-size.
        if self.context_initialized.load(Ordering::Acquire) {
            return;
        }
        self.em_px.store(em_px.to_bits(), Ordering::Relaxed);
        self.rem_px.store(rem_px.to_bits(), Ordering::Relaxed);
        self.context_initialized.store(true, Ordering::Release);
    }

    fn resolve(&self, basis: f32) -> f32 {
        use std::sync::atomic::Ordering;
        let value = resolve_contextual_length(
            &self.expression,
            f32::from_bits(self.em_px.load(Ordering::Relaxed)),
            f32::from_bits(self.rem_px.load(Ordering::Relaxed)),
            f32::from_bits(self.vw.load(Ordering::Relaxed)),
            f32::from_bits(self.vh.load(Ordering::Relaxed)),
            basis,
        )
            .filter(|value| value.is_finite())
            .unwrap_or(0.0);
        if self.signed { value } else { value.max(0.0) }
    }

    pub(crate) fn fixed_flex_basis(&self) -> Option<f32> {
        (!self.expression.contains('%')).then(|| self.resolve(0.0))
    }

    pub(crate) fn flex_basis_dimension(self: &std::sync::Arc<Self>) -> taffy::Dimension {
        if let Some(length) = self.fixed_flex_basis() {
            taffy::Dimension::length(length)
        } else {
            // The owner is retained in the input style map, as for grid handles.
            taffy::Dimension::calc(std::sync::Arc::as_ptr(self).cast())
        }
    }
}

pub(crate) fn set_grid_calc_context(
    style: &LayoutStyle,
    em_px: f32,
    rem_px: f32,
    vw: f32,
    vh: f32,
) {
    for expression in style.grid_calc_expressions.iter().flatten().chain(style.flex_basis_calc.iter())
        .chain(style.inset_calc.iter().flatten()) {
        expression.set_context(em_px, rem_px, vw, vh);
    }
}

/// Resolve an Arc-backed CSS calc handle installed in Taffy.
///
/// # Safety
///
/// `value` must point to a live `GridCalcExpression`. `LayoutStyle` retains
/// grid and flex-basis Arc owners throughout every layout tree computation.
#[allow(unsafe_code)]
pub(crate) fn resolve_grid_calc(value: *const (), basis: f32) -> f32 {
    // SAFETY: upheld by `new_taffy_tree` and the Arc ownership documented on
    // `LayoutStyle`'s grid and flex-basis expression owners.
    let calc = unsafe { &*value.cast::<GridCalcExpression>() };
    calc.resolve(basis)
}

/// Parse a track list into taffy sizing functions plus the `[line-name]` map
/// (name -> 1-based grid line number). `repeat(n, ...)` is expanded to n copies;
/// auto-fill/auto-fit remain typed repetitions so layout can derive their count
/// from the used container width. `[name]` annotations are captured rather than
/// turned into tracks. First occurrence of a name wins.
pub(crate) fn parse_track_list_named(
    value: &str,
) -> (
    Vec<taffy::GridTemplateComponent<String>>,
    Vec<(String, i16)>,
    Vec<std::sync::Arc<GridCalcExpression>>,
) {
    if value.trim().eq_ignore_ascii_case("none") { return (Vec::new(), Vec::new(), Vec::new()); }
    let tokens = tokenize_tracks(value);
    let mut tracks = Vec::new();
    let mut names = Vec::new();
    let mut calc_expressions = Vec::new();
    let mut line: i16 = 1;
    // A subgridded axis owns line names but no sizing functions. Do not turn
    // the keyword into the generic unknown-token => auto-track fallback.
    let is_subgrid = tokens
        .first()
        .map(|token| token.eq_ignore_ascii_case("subgrid"))
        .unwrap_or(false);
    for tok in tokens.into_iter().skip(usize::from(is_subgrid)) {
        expand_track_token(
            &tok,
            &mut tracks,
            &mut names,
            &mut calc_expressions,
            &mut line,
        );
    }
    (tracks, names, calc_expressions)
}

fn expand_track_token(
    tok: &str,
    tracks: &mut Vec<taffy::GridTemplateComponent<String>>,
    names: &mut Vec<(String, i16)>,
    calc_expressions: &mut Vec<std::sync::Arc<GridCalcExpression>>,
    line: &mut i16,
) {
    let t = tok.trim();
    if t.starts_with('[') {
        let inner = t.trim_start_matches('[').trim_end_matches(']');
        for name in inner.split_whitespace() {
            names.push((name.to_string(), *line));
        }
        return;
    }
    let lower = t.to_ascii_lowercase();
    if lower.starts_with("repeat(") && t.ends_with(')') {
        let inner = &t["repeat(".len()..t.len() - 1];
        if let Some((cnt, sub)) = inner.split_once(',') {
            let subtoks = tokenize_tracks(sub.trim());
            let repetition = match cnt.trim().to_ascii_lowercase().as_str() {
                "auto-fill" => Some(taffy::RepetitionCount::AutoFill),
                "auto-fit" => Some(taffy::RepetitionCount::AutoFit),
                _ => None,
            };
            if let Some(count) = repetition {
                let mut repeated_tracks = Vec::new();
                let mut line_names = vec![Vec::new()];
                for st in &subtoks {
                    let st = st.trim();
                    if st.starts_with('[') {
                        let names = line_names.last_mut().expect("one name list per line");
                        names.extend(st.trim_start_matches('[').trim_end_matches(']').split_whitespace().map(str::to_string));
                    } else {
                        repeated_tracks.push(track(st, calc_expressions));
                        line_names.push(Vec::new());
                    }
                }
                tracks.push(taffy::GridTemplateComponent::Repeat(
                    taffy::GridTemplateRepetition {
                        count,
                        tracks: repeated_tracks,
                        line_names,
                    },
                ));
                *line += 1;
                return;
            }
            let count = cnt.trim().parse::<usize>().unwrap_or(1).min(1000);
            for _ in 0..count {
                for st in &subtoks {
                    expand_track_token(st, tracks, names, calc_expressions, line);
                }
            }
        }
        return;
    }
    tracks.push(taffy::GridTemplateComponent::Single(track(
        t,
        calc_expressions,
    )));
    *line += 1;
}


/// Separate track sizes and line-name lists, even without intervening whitespace,
/// while keeping function arguments and bracket contents intact.
fn tokenize_tracks(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut in_bracket = false;
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            cur.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' => {
                escaped = true;
                cur.push(c);
            }
            '[' => {
                if depth == 0 && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                in_bracket = true;
                cur.push(c);
            }
            ']' => {
                in_bracket = false;
                cur.push(c);
                if depth == 0 {
                    out.push(std::mem::take(&mut cur));
                }
            }
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && depth == 0 && !in_bracket => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn track(
    tok: &str,
    calc_expressions: &mut Vec<std::sync::Arc<GridCalcExpression>>,
) -> taffy::TrackSizingFunction {
    use taffy::MinMax;
    let t = tok.trim();
    let lower = t.to_ascii_lowercase();
    if let Some(inner) = lower
        .strip_prefix("minmax(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let arguments = split_top_level(inner, ',');
        if let [a, b] = arguments.as_slice() {
            return MinMax {
                min: min_track(a.trim(), calc_expressions),
                max: max_track(b.trim(), calc_expressions),
            };
        }
    }
    if let Some(inner) = lower
        .strip_prefix("fit-content(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let limit = inner.trim();
        let max = if let Some(percent) = limit
            .strip_suffix('%')
            .and_then(|number| number.trim().parse::<f32>().ok())
        {
            taffy::MaxTrackSizingFunction::fit_content_percent(percent / 100.0)
        } else if let Some(px) = px_value(limit) {
            taffy::MaxTrackSizingFunction::fit_content_px(px)
        } else {
            // Taffy has no opaque-calc form for fit-content's distinct clamp
            // semantics. Preserve a non-collapsing intrinsic fallback rather
            // than turning a valid expression into fit-content(0px).
            taffy::MaxTrackSizingFunction::auto()
        };
        return MinMax {
            min: taffy::MinTrackSizingFunction::auto(),
            max,
        };
    }
    MinMax {
        min: min_track(t, calc_expressions),
        max: max_track(t, calc_expressions),
    }
}

/// Parse the `<track-size>+` grammar shared by `grid-auto-columns` and
/// `grid-auto-rows`. Unlike template track lists, implicit track lists do not
/// accept line names or `repeat()`: the authored list itself is repeated as
/// needed for successive implicit tracks.
fn parse_grid_auto_track_list(
    value: &str,
) -> Option<(
    Vec<taffy::TrackSizingFunction>,
    Vec<std::sync::Arc<GridCalcExpression>>,
)> {
    let tokens = tokenize_tracks(value);
    if tokens.is_empty()
        || tokens.iter().any(|token| {
            let lower = token.trim().to_ascii_lowercase();
            lower.starts_with('[')
                || lower.starts_with("repeat(")
                || lower == "subgrid"
                || matches!(
                    lower.as_str(),
                    "initial" | "inherit" | "unset" | "revert" | "revert-layer"
                )
                || !valid_grid_auto_track(&lower)
        })
    {
        return None;
    }
    let mut calc_expressions = Vec::new();
    let tracks = tokens
        .iter()
        .map(|token| track(token, &mut calc_expressions))
        .collect();
    Some((tracks, calc_expressions))
}

/// `none`, a subgrid line-name list, or a track list of the grammar below.
fn valid_template_declaration(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower == "none" || lower.starts_with("subgrid") || grid_template::track_list(value)
        || matches!(lower.as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer")
}

fn valid_grid_auto_track(value: &str) -> bool {
    if matches!(value, "auto" | "min-content" | "max-content") {
        return true;
    }
    if let Some(inner) = value
        .strip_prefix("minmax(")
        .and_then(|inner| inner.strip_suffix(')'))
    {
        let Some((min, max)) = inner.split_once(',') else {
            return false;
        };
        return valid_grid_track_breadth(min.trim(), false)
            && valid_grid_track_breadth(max.trim(), true);
    }
    if let Some(inner) = value
        .strip_prefix("fit-content(")
        .and_then(|inner| inner.strip_suffix(')'))
    {
        return valid_grid_track_length_percentage(inner.trim());
    }
    valid_grid_track_breadth(value, true)
}

fn valid_grid_track_breadth(value: &str, flex_allowed: bool) -> bool {
    matches!(value, "auto" | "min-content" | "max-content")
        || (flex_allowed
            && value
                .strip_suffix("fr")
                .and_then(|number| number.trim().parse::<f32>().ok())
                .is_some_and(|number| number.is_finite() && number >= 0.0))
        || valid_grid_track_length_percentage(value)
}

fn valid_grid_track_length_percentage(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if GridCalcExpression::parse(&lower).is_some() {
        return true;
    }
    if lower == "0" {
        return true;
    }
    for suffix in [
        "rem", "vmin", "vmax", "px", "pt", "em", "ex", "vw", "vh", "%",
    ] {
        if let Some(number) = lower.strip_suffix(suffix) {
            return number
                .trim()
                .parse::<f32>()
                .ok()
                .is_some_and(|number| number.is_finite() && number >= 0.0);
        }
    }
    false
}

fn apply_grid_auto_tracks(style: &mut LayoutStyle, value: &str, columns: bool) {
    let lower = value.trim().to_ascii_lowercase();
    let (tracks, inherit, calc_expressions) = match lower.as_str() {
        "inherit" => (Vec::new(), true, Vec::new()),
        // These properties are non-inherited. The compact cascade has no
        // retained lower-origin/layer declaration for revert, so it follows
        // the existing non-inherited-property policy and uses the initial
        // automatic implicit track.
        "auto" | "initial" | "unset" | "revert" | "revert-layer" => {
            (Vec::new(), false, Vec::new())
        }
        _ => {
            let Some((tracks, calc_expressions)) = parse_grid_auto_track_list(value) else {
                return;
            };
            (tracks, false, calc_expressions)
        }
    };
    if columns {
        style.grid_auto_columns = tracks;
        style.grid_calc_expressions[2] = calc_expressions;
        style.grid_auto_columns_inherit = inherit;
    } else {
        style.grid_auto_rows = tracks;
        style.grid_calc_expressions[3] = calc_expressions;
        style.grid_auto_rows_inherit = inherit;
    }
}

fn min_track(
    tok: &str,
    calc_expressions: &mut Vec<std::sync::Arc<GridCalcExpression>>,
) -> taffy::MinTrackSizingFunction {
    use taffy::MinTrackSizingFunction as M;
    let lower = tok.to_ascii_lowercase();
    match lower.as_str() {
        "min-content" => M::min_content(),
        "max-content" => M::max_content(),
        "auto" => M::auto(),
        other => {
            if other.ends_with("fr") {
                // Flexible tracks have an automatic minimum.
                M::auto()
            } else if let Some(p) = other
                .strip_suffix('%')
                .and_then(|n| n.trim().parse::<f32>().ok())
            {
                M::percent(p / 100.0)
            } else if let Some(px) = px_value(other) {
                M::length(px)
            } else if let Some(calc) = GridCalcExpression::parse(other) {
                let calc = std::sync::Arc::new(calc);
                let handle = std::sync::Arc::as_ptr(&calc).cast();
                calc_expressions.push(calc);
                M::calc(handle)
            } else {
                M::auto()
            }
        }
    }
}

fn max_track(
    tok: &str,
    calc_expressions: &mut Vec<std::sync::Arc<GridCalcExpression>>,
) -> taffy::MaxTrackSizingFunction {
    use taffy::MaxTrackSizingFunction as M;
    let lower = tok.to_ascii_lowercase();
    match lower.as_str() {
        "min-content" => M::min_content(),
        "max-content" => M::max_content(),
        "auto" => M::auto(),
        other => {
            if let Some(fr) = other
                .strip_suffix("fr")
                .and_then(|n| n.trim().parse::<f32>().ok())
            {
                M::fr(fr)
            } else if let Some(p) = other
                .strip_suffix('%')
                .and_then(|n| n.trim().parse::<f32>().ok())
            {
                M::percent(p / 100.0)
            } else if let Some(px) = px_value(other) {
                M::length(px)
            } else if let Some(calc) = GridCalcExpression::parse(other) {
                let calc = std::sync::Arc::new(calc);
                let handle = std::sync::Arc::as_ptr(&calc).cast();
                calc_expressions.push(calc);
                M::calc(handle)
            } else {
                M::auto()
            }
        }
    }
}

/// Parse `grid-template-areas: 'a a' 'b c'` into a matrix of cell names.
fn parse_grid_areas(value: &str) -> Vec<Vec<String>> {
    grid_template::area_matrix(value).unwrap_or_default()
}

fn is_subgrid_track_list(value: &str) -> bool {
    tokenize_tracks(value)
        .first()
        .map(|token| token.eq_ignore_ascii_case("subgrid"))
        .unwrap_or(false)
}

fn parse_grid_auto_flow(value: &str) -> Option<taffy::GridAutoFlow> {
    let lower = value.trim().to_ascii_lowercase();
    use taffy::GridAutoFlow::*;
    let mut tokens = lower.split_ascii_whitespace();
    match (tokens.next()?, tokens.next(), tokens.next()) {
        ("row", None, None) => Some(Row),
        ("column", None, None) => Some(Column),
        ("dense", None | Some("row"), None) | ("row", Some("dense"), None) => Some(RowDense),
        ("dense", Some("column"), None) | ("column", Some("dense"), None) => Some(ColumnDense),
        _ => None,
    }
}

/// Expand the `grid-area` shorthand into its row/column placements.
///
/// The four slash-separated components are, in order, row-start,
/// column-start, row-end, and column-end. Missing end values repeat a
/// custom-ident start (the named-area form) and otherwise become `auto`, per
/// CSS Grid. Keeping the expansion in the computed style is important for the
/// common overlay idiom `grid-area: 1 / 1 / 1 / 1`; treating every slash form
/// as unsupported makes each child auto-place into a new implicit row.
fn set_grid_area(style: &mut LayoutStyle, value: &str) {
    if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer"
    ) {
        style.grid_area_name = None;
        set_grid_placement(style, "auto / auto", true);
        set_grid_placement(style, "auto / auto", false);
        return;
    }

    let parts = split_top_level(value, '/')
        .into_iter()
        .map(str::trim)
        .collect::<Vec<_>>();
    if parts.is_empty()
        || parts.len() > 4
        || parts.iter().any(|part| part.is_empty())
        || parts
            .iter()
            .any(|part| parse_grid_line_kind(part).is_none())
    {
        return;
    }

    let [row_start, column_start, row_end, column_end] = grid_area_edges(&parts);
    // Preserve the compact named-area representation used by
    // `resolve_grid_areas`, while also retaining the generated `name-start` /
    // `name-end` line form for grids that expose those named lines directly.
    if parts.len() == 1 && is_grid_custom_ident(row_start) {
        style.grid_area_name = Some(row_start.to_string());
    } else {
        style.grid_area_name = None;
    }

    set_grid_placement(style, &format!("{column_start} / {column_end}"), true);
    set_grid_placement(style, &format!("{row_start} / {row_end}"), false);
}

fn grid_area_edges<'a>(parts: &[&'a str]) -> [&'a str; 4] {
    let row = parts[0].trim();
    let column = parts.get(1).map_or_else(|| grid_area_omitted_side(row), |s| s.trim());
    [row, column, parts.get(2).map_or_else(|| grid_area_omitted_side(row), |s| s.trim()),
        parts.get(3).map_or_else(|| grid_area_omitted_side(column), |s| s.trim())]
}

fn grid_area_omitted_side(start: &str) -> &str {
    if is_grid_custom_ident(start) {
        start
    } else {
        "auto"
    }
}

fn is_grid_custom_ident(value: &str) -> bool {
    matches!(parse_grid_line_kind(value), Some(GridLineKind::IdentOnly))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GridLineKind {
    IdentOnly,
    Other,
}

/// Validate one `<grid-line>` without mutating the computed style. Shorthand
/// declarations are atomic: if any of their one-to-four components is invalid,
/// the entire declaration must be ignored rather than partially resetting
/// earlier winning longhands.
fn parse_grid_line_kind(value: &str) -> Option<GridLineKind> {
    cssom::grid_line(value).map(|(_, ident)| if ident { GridLineKind::IdentOnly } else { GridLineKind::Other })
}

/// Whether a `grid-column`/`grid-row` shorthand (`shorthand`) or one of their
/// longhands is a valid declaration. CSS Grid 1 section 8.3 makes zero and
/// negative spans and a line number of zero invalid (`span 0`, `0`), so the
/// declaration is ignored like any other invalid one, and `var()` values that
/// substitute to one (Shopify's `span var(--menu-content-columns-desktop) / -1`
/// with the variable at 0) get the same treatment here as an unresolvable
/// `var()`. Letting `span 0` through gave taffy a zero-track grid area, which
/// panics in track sizing.
fn grid_placement_declaration_is_valid(value: &str, shorthand: bool) -> bool {
    let value = value.trim();
    if matches!(
        value.to_ascii_lowercase().as_str(),
        "initial" | "inherit" | "unset" | "revert" | "revert-layer"
    ) {
        return true;
    }
    let parts = split_top_level(value, '/');
    if parts.len() > if shorthand { 2 } else { 1 } {
        return false;
    }
    parts
        .iter()
        .all(|part| !part.trim().is_empty() && parse_grid_line_kind(part.trim()).is_some())
}

/// Store a `grid-column`/`grid-row` value. Numeric/`span` forms resolve to a
/// `taffy::Line` now; a value that names a grid line (`content-start /
/// content-end`, or the `grid-column: content` area shorthand) is kept raw and
/// resolved against the parent's line-name map in `dom::resolve_grid_areas`.
/// Numeric values clear the raw placement. Named forms retain numeric/span
/// edges as a fallback while the parent cannot resolve their line names.
fn set_grid_placement(style: &mut LayoutStyle, value: &str, is_col: bool) {
    if grid_line_has_name(value) {
        let raw = Some(value.trim().to_string());
        let line = parse_grid_line(value).filter(|line| {
            line.start != taffy::GridPlacement::Auto || line.end != taffy::GridPlacement::Auto
        });
        if is_col {
            style.grid_column_raw = raw;
            style.grid_column = line;
        } else {
            style.grid_row_raw = raw;
            style.grid_row = line;
        }
    } else {
        let line = parse_grid_line(value);
        if is_col {
            style.grid_column = line;
            style.grid_column_raw = None;
        } else {
            style.grid_row = line;
            style.grid_row_raw = None;
        }
    }
}

/// Apply one grid-placement longhand without clearing the opposite side.
/// Responsive grid systems commonly establish a default span with
/// `.layout > * { grid-column-end: span 4 }` and override only the start/end
/// on selected children; dropping these longhands traps every item in one
/// auto-placed track.
fn set_grid_placement_side(style: &mut LayoutStyle, value: &str, is_col: bool, is_start: bool) {
    let named = grid_line_has_name(value);
    let raw = if is_col { style.grid_column_raw.as_deref() } else { style.grid_row_raw.as_deref() };
    if named || raw.is_some() {
        let (mut start, mut end) = match raw {
            Some(raw) if raw.contains('/') => {
                let (start, end) = raw.split_once('/').unwrap();
                (start.trim().to_string(), end.trim().to_string())
            }
            // A single area name contributes both edges until one is overridden.
            Some(raw) => (raw.trim().to_string(), raw.trim().to_string()),
            None => {
                let line = if is_col { style.grid_column.as_ref() } else { style.grid_row.as_ref() };
                match line {
                    Some(line) => (grid_serialization::placement(&line.start), grid_serialization::placement(&line.end)),
                    None => ("auto".to_string(), "auto".to_string()),
                }
            }
        };
        let value = if named { value.trim().to_string() } else { grid_serialization::placement(&parse_grid_placement(value)) };
        if is_start {
            start = value;
        } else {
            end = value;
        }
        // Convert back to native placement once neither side needs named-line resolution.
        set_grid_placement(style, &format!("{start} / {end}"), is_col);
        return;
    }

    let placement = parse_grid_placement(value);
    let line_slot = if is_col {
        style.grid_column_raw = None;
        &mut style.grid_column
    } else {
        style.grid_row_raw = None;
        &mut style.grid_row
    };
    let mut line = line_slot.clone().unwrap_or(taffy::Line {
        start: taffy::GridPlacement::Auto,
        end: taffy::GridPlacement::Auto,
    });
    if is_start {
        line.start = placement;
    } else {
        line.end = placement;
    }
    *line_slot = Some(line);
}

/// True when a `grid-column`/`grid-row` value references a named line (any
/// alphabetic token that is not a bare `span <n>` count), so it must defer to
/// the parent's line-name map.
fn grid_line_has_name(value: &str) -> bool {
    let value = value.trim();
    // `auto` is a grid-placement keyword, not a custom-ident. Sending
    // `auto / span 4` down the named-line path loses the span whenever the
    // parent has no named-line map. CSS-wide keywords likewise cannot name a
    // line and must retain their reset-to-auto behavior in this compact
    // computed-style model.
    if value.eq_ignore_ascii_case("auto")
        || matches!(
            value.to_ascii_lowercase().as_str(),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer"
        )
    {
        return false;
    }
    value.split('/').any(|part| {
        let p = part.trim();
        if p.eq_ignore_ascii_case("auto") {
            return false;
        }
        let lower = p.to_ascii_lowercase();
        let rest = lower.strip_prefix("span").map(str::trim).unwrap_or(&lower);
        rest.chars().any(|c| c.is_ascii_alphabetic())
    })
}

/// Parse `grid-column`/`grid-row` values: `2`, `1 / 3`, `span 2`.
fn parse_grid_line(value: &str) -> Option<taffy::Line<taffy::GridPlacement>> {
    let (a, b) = match value.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (value, None),
    };
    let start = parse_grid_placement(a);
    let end = b
        .map(parse_grid_placement)
        .unwrap_or(taffy::GridPlacement::Auto);
    Some(taffy::Line { start, end })
}

fn parse_grid_placement(value: &str) -> taffy::GridPlacement {
    let value = value.trim();
    if let Some(named) = named_grid_placement(value) {
        return named;
    }
    let (span, value) = value.split_once(char::is_whitespace)
        .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("span"))
        .map_or((false, value), |(_, value)| (true, value.trim()));
    let integer = value.parse::<i32>().ok().or_else(|| {
        if !value.contains('(') { return None; }
        let mut input = cssparser::ParserInput::new(value);
        let mut parser = cssparser::Parser::new(&mut input);
        parse_font_variation_number(&mut parser)
            .filter(|_| parser.is_exhausted())
            .map(|number| (number + 0.5).floor() as i32)
    });
    match integer {
        Some(n) if span && n > 0 => taffy::GridPlacement::Span(n as u32),
        Some(n) if !span && n != 0 => taffy::GridPlacement::Line(n.into()),
        _ => taffy::GridPlacement::Auto,
    }
}

/// A `<grid-line>` that names a line: `NamedLine(name, 0)` is a bare name, which
/// prefers the `-start` or `-end` line of a named area (CSS Grid 2 section 8.3.1).
fn named_grid_placement(value: &str) -> Option<taffy::GridPlacement> {
    let (mut span, mut number, mut name) = (false, None, None);
    for token in value.split_whitespace() {
        if token.eq_ignore_ascii_case("span") && !span {
            span = true;
        } else if let Ok(n) = token.parse::<i32>() {
            if n == 0 || number.replace(n).is_some() { return None; }
        } else if name.is_none() && is_grid_custom_ident(token) {
            name = Some(token.to_string());
        } else {
            return None;
        }
    }
    let name = name?;
    Some(match number {
        _ if span => taffy::GridPlacement::NamedSpan(name, u32::try_from(number.unwrap_or(1)).ok().filter(|n| *n > 0)?),
        Some(n) => taffy::GridPlacement::NamedLine(name, n),
        None => taffy::GridPlacement::NamedLine(name, 0),
    })
}

pub(crate) fn parse_color(value: &str) -> Option<[u8; 4]> {
    parse_color_for_scheme(value, false)
}



fn parse_color_for_scheme(value: &str, dark_scheme: bool) -> Option<[u8; 4]> {
    crate::color::parse_style_color(value, dark_scheme).map(crate::color::CssColor::to_rgba8)
}

fn resolve_svg_presentation_color(value: &str, dark_scheme: bool) -> String {
    let raw = value.trim();
    if raw.to_ascii_lowercase().contains("light-dark(") {
        if let Some([red, green, blue, alpha]) = parse_color_for_scheme(raw, dark_scheme) {
            return format!("#{red:02x}{green:02x}{blue:02x}{alpha:02x}");
        }
    }
    raw.to_string()
}

pub(crate) fn hsl_to_rgba(h: f32, s: f32, l: f32, a: u8) -> [u8; 4] {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        (((r + m) * 255.0).round().clamp(0.0, 255.0)) as u8,
        (((g + m) * 255.0).round().clamp(0.0, 255.0)) as u8,
        (((b + m) * 255.0).round().clamp(0.0, 255.0)) as u8,
        a,
    ]
}

#[derive(Clone, Copy)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

pub(crate) fn border_style(value: &str) -> Option<crate::BorderStyle> {
    match value.trim().to_ascii_lowercase().as_str() {
        "none" => Some(crate::BorderStyle::None),
        "hidden" => Some(crate::BorderStyle::Hidden),
        "dotted" => Some(crate::BorderStyle::Dotted),
        "dashed" => Some(crate::BorderStyle::Dashed),
        "solid" => Some(crate::BorderStyle::Solid),
        "double" => Some(crate::BorderStyle::Double),
        "groove" => Some(crate::BorderStyle::Groove),
        "ridge" => Some(crate::BorderStyle::Ridge),
        "inset" => Some(crate::BorderStyle::Inset),
        "outset" => Some(crate::BorderStyle::Outset),
        _ => None,
    }
}

fn outline_style(value: &str) -> Option<crate::BorderStyle> {
    if value.trim().eq_ignore_ascii_case("auto") {
        Some(crate::BorderStyle::Auto)
    } else {
        border_style(value).filter(|style| *style != crate::BorderStyle::Hidden)
    }
}

fn border_width(value: &str) -> Option<f32> {
    let value = value.trim();
    let width = match value.to_ascii_lowercase().as_str() {
        "thin" => 1.0,
        "medium" => crate::border::MEDIUM_BORDER_WIDTH,
        "thick" => 5.0,
        _ if value.starts_with("calc(") => strict_border_length(value)?.max(0.0),
        _ => strict_border_length(value)?,
    };
    width
        .is_finite()
        .then_some(width)
        .filter(|width| *width >= 0.0)
}

fn strict_border_length(value: &str) -> Option<f32> {
    let value = value.trim();
    if value == "0" || value == "+0" || value == "-0" {
        return Some(0.0);
    }
    let lower = value.to_ascii_lowercase();
    if lower.contains('(') {
        if lower.contains('%') {
            return None;
        }
        return px(value);
    }
    const UNITS: [&str; 5] = ["rem", "px", "pt", "em", "ex"];
    let unit = UNITS.iter().find(|unit| lower.ends_with(**unit))?;
    let number = lower[..lower.len() - unit.len()]
        .trim()
        .parse::<f32>()
        .ok()?;
    number.is_finite().then(|| px(value)).flatten()
}

fn border_color(value: &str, dark_scheme: bool) -> Option<Option<crate::color::CssColor>> {
    if value.trim().eq_ignore_ascii_case("currentcolor") {
        Some(None)
    } else {
        crate::color::parse_style_color(value, dark_scheme).map(Some)
    }
}

fn sync_used_border(style: &mut LayoutStyle) {
    let used = style.border_model.used_widths();
    style.border = Edges {
        top: used.top,
        right: used.right,
        bottom: used.bottom,
        left: used.left,
    };
}

fn side_widths_mut(model: &mut crate::BorderModel, side: Side) -> &mut f32 {
    match side {
        Side::Top => &mut model.specified_widths.top,
        Side::Right => &mut model.specified_widths.right,
        Side::Bottom => &mut model.specified_widths.bottom,
        Side::Left => &mut model.specified_widths.left,
    }
}

fn side_styles_mut(model: &mut crate::BorderModel, side: Side) -> &mut crate::BorderStyle {
    match side {
        Side::Top => &mut model.styles.top,
        Side::Right => &mut model.styles.right,
        Side::Bottom => &mut model.styles.bottom,
        Side::Left => &mut model.styles.left,
    }
}

fn side_colors_mut(model: &mut crate::BorderModel, side: Side) -> &mut Option<crate::color::CssColor> {
    match side {
        Side::Top => &mut model.colors.top,
        Side::Right => &mut model.colors.right,
        Side::Bottom => &mut model.colors.bottom,
        Side::Left => &mut model.colors.left,
    }
}

fn physical_sides_for_flow(mode: crate::WritingMode, direction: taffy::Direction) -> [Side; 4] {
    let (reverse_x, reverse_y) = mode.reversed_axes(direction == taffy::Direction::Rtl);
    let x = if reverse_x { [Side::Right, Side::Left] } else { [Side::Left, Side::Right] };
    let y = if reverse_y { [Side::Bottom, Side::Top] } else { [Side::Top, Side::Bottom] };
    if mode == crate::WritingMode::HorizontalTb { [x[0], x[1], y[0], y[1]] }
    else { [y[0], y[1], x[0], x[1]] }
}

fn for_each_border_cascade_side(
    side: crate::BorderCascadeSide,
    [inline_start, inline_end, block_start, block_end]: [Side; 4],
    mut apply: impl FnMut(Side),
) {
    use crate::BorderCascadeSide as Logical;
    match side {
        Logical::Top => apply(Side::Top),
        Logical::Right => apply(Side::Right),
        Logical::Bottom => apply(Side::Bottom),
        Logical::Left => apply(Side::Left),
        Logical::InlineStart => apply(inline_start),
        Logical::InlineEnd => apply(inline_end),
        Logical::BlockStart => apply(block_start),
        Logical::BlockEnd => apply(block_end),
        Logical::Inline => { apply(inline_start); apply(inline_end); }
        Logical::Block => { apply(block_start); apply(block_end); }
        Logical::All => {
            apply(Side::Top);
            apply(Side::Right);
            apply(Side::Bottom);
            apply(Side::Left);
        }
    }
}

fn record_border_cascade_op(style: &mut LayoutStyle, op: crate::BorderCascadeOp) {
    style.border_cascade_ops.push(op);
}

fn record_physical_border_component(
    style: &mut LayoutStyle,
    side: crate::BorderCascadeSide,
    width: Option<f32>,
    line_style: Option<crate::BorderStyle>,
    color: Option<Option<crate::color::CssColor>>,
) {
    // The existing physical model is already final until a logical property
    // appears. Avoid per-element logs on the overwhelmingly common
    // physical-only path; once logical replay is active, later physical
    // aliases must join the ordered stream.
    if style.border_cascade_base.is_none() {
        return;
    }
    record_border_cascade_op(
        style,
        crate::BorderCascadeOp {
            side,
            width,
            width_expression: None,
            style: line_style,
            color,
        },
    );
}

fn record_logical_border_component(
    style: &mut LayoutStyle,
    side: crate::BorderCascadeSide,
    width: Option<f32>,
    line_style: Option<crate::BorderStyle>,
    color: Option<Option<crate::color::CssColor>>,
) {
    if style.border_cascade_base.is_none() {
        style.border_cascade_base = Some(style.border_model);
    }
    record_border_cascade_op(
        style,
        crate::BorderCascadeOp {
            side,
            width,
            width_expression: None,
            style: line_style,
            color,
        },
    );
}

fn physical_border_cascade_side(side: Side) -> crate::BorderCascadeSide {
    match side {
        Side::Top => crate::BorderCascadeSide::Top,
        Side::Right => crate::BorderCascadeSide::Right,
        Side::Bottom => crate::BorderCascadeSide::Bottom,
        Side::Left => crate::BorderCascadeSide::Left,
    }
}

/// Replay physical and logical border declarations after inherited direction
/// is final. Keeping the original cascade sequence makes a later physical
/// declaration beat an earlier logical alias (and vice versa), independent of
/// whether `direction` appeared before or after either declaration.
pub(crate) fn resolve_logical_borders(style: &mut LayoutStyle) {
    resolve_border_cascade(style, None);
}

pub(crate) fn resolve_border_cascade(style: &mut LayoutStyle, context: Option<(f32,f32,f32,f32,crate::Sides<f32>)>) {
    let Some(mut model) = style.border_cascade_base else {
        return;
    };
    // Border radius is an independent family and may have cascaded after the
    // base snapshot was taken.
    model.radii = style.border_model.radii;
    let direction = style.direction.unwrap_or(taffy::Direction::Ltr);
    let sides = physical_sides_for_flow(style.writing_mode.unwrap_or_default(), direction);
    for op in &style.border_cascade_ops {
        for_each_border_cascade_side(op.side, sides, |side| {
            if let Some(width) = op.width {
                *side_widths_mut(&mut model, side) = width;
            }
            if let Some((em, root, vw, vh, parent)) = context {
                if let Some(raw) = op.width_expression.as_deref() {
                    let width = if raw == "inherit" {
                        Some(match side { Side::Top => parent.top, Side::Right => parent.right, Side::Bottom => parent.bottom, Side::Left => parent.left })
                    } else { resolve_contextual_length(raw, em, root, vw, vh, 0.) };
                    if let Some(width) = width { *side_widths_mut(&mut model, side) = width.max(0.); }
                }
            }
            if let Some(line_style) = op.style {
                *side_styles_mut(&mut model, side) = line_style;
            }
            if let Some(color) = op.color {
                *side_colors_mut(&mut model, side) = color;
            }
        });
    }
    style.border_model = model;
    let colors = model.colors;
    style.border_color = (colors.top == colors.right
        && colors.right == colors.bottom
        && colors.bottom == colors.left)
        .then_some(colors.top)
        .flatten();
    sync_used_border(style);
}

fn contextual_border_width(value: &str) -> bool {
    value == "inherit" || value.contains('(') || ["em", "ex", "vw", "vh", "vmin", "vmax", "ch"].iter().any(|unit| {
        value.as_bytes().get(value.len().saturating_sub(unit.len())..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(unit.as_bytes()))
    })
}

fn record_width_expression(style: &mut LayoutStyle, side: crate::BorderCascadeSide, value: &str) {
    if !contextual_border_width(value) { return; }
    style.border_cascade_base.get_or_insert(style.border_model);
    style.border_cascade_ops.push(crate::BorderCascadeOp { side, width: None, style: None, color: None,
        width_expression: Some(value.into()) });
}

fn apply_border_widths(style: &mut LayoutStyle, value: &str) {
    let values = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        crate::Sides::all(crate::border::MEDIUM_BORDER_WIDTH)
    } else {
        let tokens = split_ws_paren(value);
        let Some(values) = tokens
            .iter()
            .map(|token| border_width(token))
            .collect::<Option<Vec<_>>>()
            .and_then(|values| crate::border::expand_sides(&values))
        else {
            return;
        };
        values
    };
    for (side, width) in [
        (crate::BorderCascadeSide::Top, values.top),
        (crate::BorderCascadeSide::Right, values.right),
        (crate::BorderCascadeSide::Bottom, values.bottom),
        (crate::BorderCascadeSide::Left, values.left),
    ] {
        record_physical_border_component(style, side, Some(width), None, None);
    }
    style.border_model.specified_widths = values;
    if let Some(tokens) = crate::border::expand_sides(&split_ws_paren(value)) {
        for (side, token) in [crate::BorderCascadeSide::Top,crate::BorderCascadeSide::Right,crate::BorderCascadeSide::Bottom,crate::BorderCascadeSide::Left].into_iter().zip(tokens.as_array()) {
            record_width_expression(style, side, token);
        }
    }
    sync_used_border(style);
}

fn set_border_width(style: &mut LayoutStyle, side: Side, value: &str) {
    let width = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(crate::border::MEDIUM_BORDER_WIDTH)
    } else {
        border_width(value)
    };
    if let Some(width) = width {
        record_physical_border_component(
            style,
            physical_border_cascade_side(side),
            Some(width),
            None,
            None,
        );
        *side_widths_mut(&mut style.border_model, side) = width;
        record_width_expression(style, physical_border_cascade_side(side), value);
        sync_used_border(style);
    }
}

fn apply_border_styles(style: &mut LayoutStyle, value: &str) {
    let values = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        crate::Sides::all(crate::BorderStyle::None)
    } else {
        let tokens = split_ws_paren(value);
        let Some(values) = tokens
            .iter()
            .map(|token| border_style(token))
            .collect::<Option<Vec<_>>>()
            .and_then(|values| crate::border::expand_sides(&values))
        else {
            return;
        };
        values
    };
    for (side, line_style) in [
        (crate::BorderCascadeSide::Top, values.top),
        (crate::BorderCascadeSide::Right, values.right),
        (crate::BorderCascadeSide::Bottom, values.bottom),
        (crate::BorderCascadeSide::Left, values.left),
    ] {
        record_physical_border_component(style, side, None, Some(line_style), None);
    }
    style.border_model.styles = values;
    sync_used_border(style);
}

fn set_border_style(style: &mut LayoutStyle, side: Side, value: &str) {
    let line_style = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(crate::BorderStyle::None)
    } else {
        border_style(value)
    };
    if let Some(line_style) = line_style {
        record_physical_border_component(
            style,
            physical_border_cascade_side(side),
            None,
            Some(line_style),
            None,
        );
        *side_styles_mut(&mut style.border_model, side) = line_style;
        sync_used_border(style);
    }
}

fn parse_border_colors(value: &str, dark_scheme: bool) -> Option<crate::Sides<Option<crate::color::CssColor>>> {
    let tokens = split_ws_paren(value);
    let values = tokens
        .iter()
        .map(|token| border_color(token, dark_scheme))
        .collect::<Option<Vec<_>>>()?;
    crate::border::expand_sides(&values)
}

fn apply_border_colors(style: &mut LayoutStyle, value: &str) {
    let colors = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        crate::Sides::all(None)
    } else if let Some(colors) = parse_border_colors(value, style.color_scheme_dark) {
        colors
    } else {
        return;
    };
    for (side, color) in [
        (crate::BorderCascadeSide::Top, colors.top),
        (crate::BorderCascadeSide::Right, colors.right),
        (crate::BorderCascadeSide::Bottom, colors.bottom),
        (crate::BorderCascadeSide::Left, colors.left),
    ] {
        record_physical_border_component(style, side, None, None, Some(color));
    }
    style.border_model.colors = colors;
    style.border_color = (colors.top == colors.right
        && colors.right == colors.bottom
        && colors.bottom == colors.left)
        .then_some(colors.top)
        .flatten();
}

fn set_border_color(style: &mut LayoutStyle, side: Side, value: &str) {
    let color = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(None)
    } else {
        border_color(value, style.color_scheme_dark)
    };
    if let Some(color) = color {
        record_physical_border_component(
            style,
            physical_border_cascade_side(side),
            None,
            None,
            Some(color),
        );
        *side_colors_mut(&mut style.border_model, side) = color;
        let colors = style.border_model.colors;
        style.border_color = (colors.top == colors.right
            && colors.right == colors.bottom
            && colors.bottom == colors.left)
            .then_some(colors.top)
            .flatten();
    }
}

#[derive(Clone, Copy)]
struct BorderShorthand {
    width: f32,
    style: crate::BorderStyle,
    color: Option<crate::color::CssColor>,
}

fn parse_border_shorthand(value: &str, dark_scheme: bool) -> Option<BorderShorthand> {
    let lower = value.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some(BorderShorthand {
            width: crate::border::MEDIUM_BORDER_WIDTH,
            style: crate::BorderStyle::None,
            color: None,
        });
    }
    if value.trim().is_empty() || lower == "inherit" {
        return None;
    }
    let mut width = None;
    let mut style = None;
    let mut color = None;
    let mut saw_color = false;
    for token in split_ws_paren(value) {
        if width.is_none() {
            if let Some(parsed) = border_width(token) {
                width = Some(parsed);
                continue;
            }
        }
        if style.is_none() {
            if let Some(parsed) = border_style(token) {
                style = Some(parsed);
                continue;
            }
        }
        if !saw_color {
            if let Some(parsed) = border_color(token, dark_scheme) {
                color = parsed;
                saw_color = true;
                continue;
            }
        }
        return None;
    }
    Some(BorderShorthand {
        width: width.unwrap_or(crate::border::MEDIUM_BORDER_WIDTH),
        style: style.unwrap_or(crate::BorderStyle::None),
        color,
    })
}

fn logical_border_pair<T: Copy>(
    value: &str,
    initial: T,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<(T, T)> {
    if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some((initial, initial));
    }
    let tokens = split_ws_paren(value);
    match tokens.as_slice() {
        [one] => parse(one).map(|value| (value, value)),
        [start, end] => Some((parse(start)?, parse(end)?)),
        _ => None,
    }
}

fn logical_border_single<T: Copy>(
    value: &str,
    initial: T,
    parse: impl Fn(&str) -> Option<T>,
) -> Option<T> {
    if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some(initial);
    }
    let tokens = split_ws_paren(value);
    matches!(tokens.as_slice(), [one] if parse(one).is_some()).then(|| parse(tokens[0]).unwrap())
}

fn logical_border_sides(name: &str) -> Option<(crate::BorderCascadeSide, crate::BorderCascadeSide)> {
    match name {
        "border-inline-width" | "border-inline-style" | "border-inline-color" => Some((
            crate::BorderCascadeSide::InlineStart,
            crate::BorderCascadeSide::InlineEnd,
        )),
        "border-block-width" | "border-block-style" | "border-block-color" => Some((
            crate::BorderCascadeSide::BlockStart,
            crate::BorderCascadeSide::BlockEnd,
        )),
        _ => None,
    }
}

fn logical_border_single_side(name: &str) -> Option<crate::BorderCascadeSide> {
    if name.starts_with("border-inline-start") {
        Some(crate::BorderCascadeSide::InlineStart)
    } else if name.starts_with("border-inline-end") {
        Some(crate::BorderCascadeSide::InlineEnd)
    } else if name.starts_with("border-block-start") {
        Some(crate::BorderCascadeSide::BlockStart)
    } else if name.starts_with("border-block-end") {
        Some(crate::BorderCascadeSide::BlockEnd)
    } else {
        None
    }
}

fn apply_logical_border(style: &mut LayoutStyle, name: &str, value: &str) {
    let shorthand_side = match name {
        "border-inline" => Some(crate::BorderCascadeSide::Inline),
        "border-block" => Some(crate::BorderCascadeSide::Block),
        "border-inline-start" | "border-inline-end" | "border-block-start"
        | "border-block-end" => logical_border_single_side(name),
        _ => None,
    };
    if let Some(side) = shorthand_side {
        let Some(parsed) = parse_border_shorthand(value, style.color_scheme_dark) else {
            return;
        };
        record_logical_border_component(
            style,
            side,
            Some(parsed.width),
            Some(parsed.style),
            Some(parsed.color),
        );
        if let Some(raw) = split_ws_paren(value).into_iter().find(|s| contextual_border_width(s) && border_width(s).is_some()) {
            record_width_expression(style, side, raw);
        }
        resolve_logical_borders(style);
        return;
    }

    let pair_sides = logical_border_sides(name);
    let single_side = logical_border_single_side(name);
    if name.ends_with("-width") {
        let (start, end) = if value == "inherit" { (crate::border::MEDIUM_BORDER_WIDTH,crate::border::MEDIUM_BORDER_WIDTH) } else if pair_sides.is_some() {
            let Some(values) =
                logical_border_pair(value, crate::border::MEDIUM_BORDER_WIDTH, border_width)
            else {
                return;
            };
            values
        } else {
            let Some(value) =
                logical_border_single(value, crate::border::MEDIUM_BORDER_WIDTH, border_width)
            else {
                return;
            };
            (value, value)
        };
        if let Some((start_side, end_side)) = pair_sides {
            record_logical_border_component(style, start_side, Some(start), None, None);
            record_logical_border_component(style, end_side, Some(end), None, None);
            let words = split_ws_paren(value);
            if let (Some(a),Some(b)) = (words.first(), words.last()) {
                record_width_expression(style,start_side,a);
                record_width_expression(style,end_side,b);
            }
        } else if let Some(side) = single_side {
            record_logical_border_component(style, side, Some(start), None, None);
            record_width_expression(style,side,value);
        }
    } else if name.ends_with("-style") {
        let (start, end) = if pair_sides.is_some() {
            let Some(values) = logical_border_pair(value, crate::BorderStyle::None, border_style)
            else {
                return;
            };
            values
        } else {
            let Some(value) = logical_border_single(value, crate::BorderStyle::None, border_style)
            else {
                return;
            };
            (value, value)
        };
        if let Some((start_side, end_side)) = pair_sides {
            record_logical_border_component(style, start_side, None, Some(start), None);
            record_logical_border_component(style, end_side, None, Some(end), None);
        } else if let Some(side) = single_side {
            record_logical_border_component(style, side, None, Some(start), None);
        }
    } else if name.ends_with("-color") {
        let dark_scheme = style.color_scheme_dark;
        let (start, end) = if pair_sides.is_some() {
            let Some(values) =
                logical_border_pair(value, None, |token| border_color(token, dark_scheme))
            else {
                return;
            };
            values
        } else {
            let Some(value) =
                logical_border_single(value, None, |token| border_color(token, dark_scheme))
            else {
                return;
            };
            (value, value)
        };
        if let Some((start_side, end_side)) = pair_sides {
            record_logical_border_component(style, start_side, None, None, Some(start));
            record_logical_border_component(style, end_side, None, None, Some(end));
        } else if let Some(side) = single_side {
            record_logical_border_component(style, side, None, None, Some(start));
        }
    } else {
        return;
    }
    resolve_logical_borders(style);
}

fn supports_logical_border_declaration(name: &str, value: &str) -> bool {
    if matches!(
        name,
        "border-inline"
            | "border-block"
            | "border-inline-start"
            | "border-inline-end"
            | "border-block-start"
            | "border-block-end"
    ) {
        return parse_border_shorthand(value, false).is_some();
    }
    let is_pair = matches!(
        name,
        "border-inline-width"
            | "border-inline-style"
            | "border-inline-color"
            | "border-block-width"
            | "border-block-style"
            | "border-block-color"
    );
    let tokens = split_ws_paren(value);
    if tokens.is_empty() || tokens.len() > if is_pair { 2 } else { 1 } {
        return false;
    }
    if name.ends_with("-width") {
        tokens.iter().all(|token| border_width(token).is_some())
    } else if name.ends_with("-style") {
        tokens.iter().all(|token| border_style(token).is_some())
    } else if name.ends_with("-color") {
        tokens
            .iter()
            .all(|token| border_color(token, false).is_some())
    } else {
        false
    }
}

fn apply_border_shorthand(style: &mut LayoutStyle, side: Option<Side>, value: &str) {
    let Some(parsed) = parse_border_shorthand(value, style.color_scheme_dark) else {
        return;
    };
    record_physical_border_component(
        style,
        side.map_or(crate::BorderCascadeSide::All, physical_border_cascade_side),
        Some(parsed.width),
        Some(parsed.style),
        Some(parsed.color),
    );
    if side.is_none() {
        style.border_image = None;
        style.border_image_css = None;
        if let Some(values) = &mut style.image_longhands {
            std::sync::Arc::make_mut(values).retain(|key, _| !key.starts_with("border-image-"));
        }
    }
    if let Some(side) = side {
        *side_widths_mut(&mut style.border_model, side) = parsed.width;
        *side_styles_mut(&mut style.border_model, side) = parsed.style;
        *side_colors_mut(&mut style.border_model, side) = parsed.color;
    } else {
        style.border_model.specified_widths = crate::Sides::all(parsed.width);
        style.border_model.styles = crate::Sides::all(parsed.style);
        style.border_model.colors = crate::Sides::all(parsed.color);
        style.border_color = parsed.color;
    }
    let colors = style.border_model.colors;
    style.border_color = (colors.top == colors.right
        && colors.right == colors.bottom
        && colors.bottom == colors.left)
        .then_some(colors.top)
        .flatten();
    if let Some(raw) = split_ws_paren(value).into_iter().find(|s| contextual_border_width(s) && border_width(s).is_some()) {
        record_width_expression(style, side.map_or(crate::BorderCascadeSide::All, physical_border_cascade_side), raw);
    }
    sync_used_border(style);
}

fn parse_outline_shorthand(value: &str, dark_scheme: bool) -> Option<crate::OutlineModel> {
    let lower = value.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some(crate::OutlineModel::default());
    }
    if value.trim().is_empty() || lower == "inherit" {
        return None;
    }
    let mut outline = crate::OutlineModel::default();
    let mut saw_width = false;
    let mut saw_style = false;
    let mut saw_color = false;
    for token in split_ws_paren(value) {
        if !saw_width {
            if let Some(width) = border_width(token) {
                outline.specified_width = width;
                saw_width = true;
                continue;
            }
        }
        if !saw_style {
            if let Some(style) = outline_style(token) {
                outline.style = style;
                saw_style = true;
                continue;
            }
        }
        if !saw_color {
            if let Some(color) = border_color(token, dark_scheme) {
                outline.color = color;
                saw_color = true;
                continue;
            }
        }
        return None;
    }
    Some(outline)
}

fn apply_outline_shorthand(style: &mut LayoutStyle, value: &str) {
    if let Some(outline) = parse_outline_shorthand(value, style.color_scheme_dark) {
        style.outline = crate::OutlineModel { offset: style.outline.offset, ..outline };
    }
}

fn set_outline_width(style: &mut LayoutStyle, value: &str) {
    let width = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(crate::border::MEDIUM_BORDER_WIDTH)
    } else {
        border_width(value)
    };
    if let Some(width) = width {
        style.outline.specified_width = width;
    }
}

fn set_outline_style(style: &mut LayoutStyle, value: &str) {
    let line_style = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(crate::BorderStyle::None)
    } else {
        outline_style(value)
    };
    if let Some(line_style) = line_style {
        style.outline.style = line_style;
    }
}

fn set_outline_color(style: &mut LayoutStyle, value: &str) {
    let color = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(None)
    } else {
        border_color(value, style.color_scheme_dark)
    };
    if let Some(color) = color {
        style.outline.color = color;
    }
}

fn set_outline_offset(style: &mut LayoutStyle, value: &str) {
    let offset = if matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        Some(0.0)
    } else {
        strict_border_length(value).filter(|value| value.is_finite())
    };
    if let Some(offset) = offset {
        style.outline.offset = offset;
    }
}

/// Parse the first length in a value as CSS pixels. `auto` and non-numeric
/// values return None (treated as "no explicit size" in phase 1). Delegates
/// to `resolve_length` for anything beyond a bare token, since `calc()`,
/// `var()`, and `min()`/`max()` all contain spaces that would otherwise break
/// the single-token fast path.
fn px(value: &str) -> Option<f32> {
    let trimmed = value.trim();
    if trimmed.contains('(') {
        return resolve_length(trimmed);
    }
    token(value).and_then(px_value)
}

fn deferred_size_expression(value: &str) -> Option<String> {
    let value = value.trim();
    if value.ends_with("lh") { Some(value.to_owned()) } else { deferred_length_expression(value) }
}

fn deferred_length_expression(value: &str) -> Option<String> {
    value.trim().contains('(').then(|| value.trim().to_string())
}

/// Resolve functional CSS lengths once the actual layout context is known.
/// `vw`/`vh` are one-percent viewport units and `percent_base` is the relevant
/// containing-block dimension. Custom properties have already been substituted
/// by the cascade before this function sees the expression.
pub(crate) fn resolve_contextual_length(
    value: &str,
    em_px: f32,
    rem_px: f32,
    vw: f32,
    vh: f32,
    percent_base: f32,
) -> Option<f32> {
    used_font_length(value, [em_px, rem_px, em_px * 0.5], [vw, vh], percent_base)
}

pub(crate) fn used_font_length(
    value: &str, [em_px, rem_px, ch_px]: [f32; 3], [vw, vh]: [f32; 2], percent_base: f32,
) -> Option<f32> {
    resolve_contextual(value, &LengthContext { em_px, rem_px, ch_px, vw, vh, percent_base })
}

/// Return the percentage factor of a functional length whose value is purely
/// proportional to its percentage basis.
///
/// CSSOM preserves spellings such as `calc(100%)`, but sizing algorithms must
/// treat them like the typed `100%` value. Sampling at zero and two positive
/// bases rejects offsets and non-linear min/max/clamp expressions while still
/// accepting algebraically equivalent percentage-only forms.
pub(crate) fn functional_percentage_factor(value: &str) -> Option<f32> {
    if !value.contains('%') || !value.contains('(') {
        return None;
    }
    let at_zero = resolve_contextual_length(value, 16.0, 16.0, 1.0, 1.0, 0.0)?;
    let at_hundred = resolve_contextual_length(value, 16.0, 16.0, 1.0, 1.0, 100.0)?;
    let at_two_hundred =
        resolve_contextual_length(value, 16.0, 16.0, 1.0, 1.0, 200.0)?;
    let tolerance = 0.0001;
    if at_zero.abs() > tolerance
        || (at_two_hundred - at_hundred * 2.0).abs() > tolerance
        || !at_hundred.is_finite()
    {
        return None;
    }
    Some(at_hundred / 100.0)
}

#[derive(Clone, Copy)]
struct LengthContext {
    ch_px: f32,
    em_px: f32,
    rem_px: f32,
    vw: f32,
    vh: f32,
    percent_base: f32,
}

// CSS math functions recurse through nested calc()/min()/max()/clamp()
// expressions. Real stylesheets stay shallow; bounding the nesting prevents a
// hostile declaration from exhausting the native stack before it is rejected.
const MAX_CSS_MATH_NESTING: usize = 64;

fn css_math_nesting_is_safe(value: &str) -> bool {
    let mut depth = 0usize;
    for character in value.chars() {
        match character {
            '(' => {
                depth += 1;
                if depth > MAX_CSS_MATH_NESTING {
                    return false;
                }
            }
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    true
}

fn resolve_contextual(value: &str, context: &LengthContext) -> Option<f32> {
    if !value.contains('(') { return contextual_atom(value, context); }
    if !css_math_nesting_is_safe(value) { return None; }
    math::length(value, context)
}

pub(crate) use math::absolute_length_px;

fn absolute_pixels(value: &str) -> Option<f32> {
    let number = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = &value[number.len()..];
    let value = number.parse::<f64>().ok()?;
    let pixels = absolute_length_px(value, unit).or_else(|| {
        unit.bytes().any(|c| c.is_ascii_uppercase()).then(|| absolute_length_px(value, &unit.to_ascii_lowercase())).flatten()
    })?;
    pixels.is_finite().then_some(pixels)
}

fn contextual_atom(value: &str, context: &LengthContext) -> Option<f32> {
    let lower = value.trim().to_ascii_lowercase();
    let parse = |number: &str| number.trim().parse::<f32>().ok();
    if let Some(value) = lower.strip_suffix("rem").and_then(parse) {
        return Some(value * context.rem_px);
    }
    if let Some(value) = lower.strip_suffix("em").and_then(parse) {
        return Some(value * context.em_px);
    }
    if let Some(value) = lower.strip_suffix("ch").and_then(parse) { return Some(value * context.ch_px); }
    if let Some(value) = lower.strip_suffix("ex").and_then(parse) {
        return Some(value * context.em_px * 0.5);
    }
    if let Some(value) = lower.strip_suffix("vmin").and_then(parse) {
        return Some(value * context.vw.min(context.vh));
    }
    if let Some(value) = lower.strip_suffix("vmax").and_then(parse) {
        return Some(value * context.vw.max(context.vh));
    }
    if let Some(value) = lower
        .strip_suffix("dvw")
        .or_else(|| lower.strip_suffix("svw"))
        .or_else(|| lower.strip_suffix("lvw"))
        .and_then(parse)
    {
        return Some(value * context.vw);
    }
    if let Some(value) = lower
        .strip_suffix("dvh")
        .or_else(|| lower.strip_suffix("svh"))
        .or_else(|| lower.strip_suffix("lvh"))
        .and_then(parse)
    {
        return Some(value * context.vh);
    }
    if let Some(value) = lower.strip_suffix("vw").and_then(parse) {
        return Some(value * context.vw);
    }
    if let Some(value) = lower.strip_suffix("vh").and_then(parse) {
        return Some(value * context.vh);
    }
    if let Some(value) = lower.strip_suffix('%').and_then(parse) {
        return Some(value * context.percent_base / 100.0);
    }
    absolute_pixels(&lower).or_else(|| parse(&lower))
}

fn resolve_length(value: &str) -> Option<f32> {
    if !value.contains('(') { return px_value(value); }
    resolve_contextual_length(value, 16., 16., 1., 1., 16.)
}

/// Find the index (relative to `s`) of the `)` matching an already-consumed
/// opening `(`, accounting for nesting.
fn find_matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split on `sep` at paren-depth 0 only, so `max(a,b)` inside an argument
/// list is not itself split on its internal comma.
pub(crate) fn split_top_level(s: &str, sep: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Recognize a `list-style-type` / `list-style` keyword. Returns `None` for
/// tokens that are not list-style types (positions like `inside`, `url(...)`,
/// or unknown type names), so a shorthand scan can skip them.
fn list_style_keyword(tok: &str) -> Option<crate::ListStyle> {
    match tok.trim() {
        "none" => Some(crate::ListStyle::None),
        "disc" => Some(crate::ListStyle::Disc),
        "circle" => Some(crate::ListStyle::Circle),
        "square" => Some(crate::ListStyle::Square),
        "decimal" => Some(crate::ListStyle::Decimal),
        _ => None,
    }
}

/// An inset component (top/right/bottom/left). `auto` and absent both become
/// `None`; everything else keeps its (possibly relative) dimension for the
/// resolution pass.
fn inset_dim(value: &str) -> Option<crate::Dimension> {
    match dimension_value(value) {
        crate::Dimension::Auto => None,
        d => Some(d),
    }
}

fn set_inset_side(style: &mut LayoutStyle, index: usize, value: &str) {
    let value = value.trim();
    if value.eq_ignore_ascii_case("inherit") { style.inherited_layout_properties |= 1 << index; return; }
    style.inherited_layout_properties &= !(1 << index);
    if let Some(expression) = deferred_length_expression(value) {
        style.inset[index] = None;
        style.inset_calc[index] = GridCalcExpression::percentage_inset(&expression);
        style.inset_expressions[index] = Some(expression);
    } else {
        style.inset_calc[index] = None;
        let inset = inset_dim(value);
        style.inset[index] = inset;
        style.inset_expressions[index] = inset
            .filter(|dimension| {
                matches!(
                    dimension,
                    crate::Dimension::Vw(_)
                        | crate::Dimension::Vh(_)
                        | crate::Dimension::Vmin(_)
                        | crate::Dimension::Vmax(_)
                )
            })
            .map(|_| value.to_string());
    }
}

/// Parse `counter-reset`, `counter-increment`, and `counter-set` name/value
/// pairs. Gecko likewise assigns the property-specific default integer when a
/// name is not followed by an integer (reset/set 0, increment 1).
fn parse_counter_directives(
    value: &str,
    default_value: i32,
) -> Option<Vec<crate::CounterDirective>> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("none")
        || matches!(
            trimmed.to_ascii_lowercase().as_str(),
            "initial" | "inherit" | "unset" | "revert" | "revert-layer"
        )
    {
        return Some(Vec::new());
    }

    let tokens = split_ws_paren(trimmed);
    if tokens.is_empty() {
        return None;
    }
    let mut result = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let name = tokens[index].trim();
        if !valid_counter_name(name) {
            return None;
        }
        index += 1;
        let value = tokens
            .get(index)
            .and_then(|token| token.parse::<i32>().ok())
            .map(|value| {
                index += 1;
                value
            })
            .unwrap_or(default_value);
        result.push(crate::CounterDirective {
            name: name.to_string(),
            value,
        });
    }
    Some(result)
}

fn valid_counter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.is_empty()
        && !matches!(
            lower.as_str(),
            "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer"
        )
        && !name
            .contains(|ch: char| ch.is_whitespace() || matches!(ch, '(' | ')' | ',' | '"' | '\''))
}

/// Absolute keyword font-sizes using the default 16px medium scale.
fn font_size_keyword(v: &str) -> Option<f32> {
    Some(match v.to_ascii_lowercase().as_str() {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "xxx-large" => 48.0,
        _ => return None,
    })
}

pub(crate) fn restore_font_size_origin(style: &mut LayoutStyle, tag: &str) {
    if matches!(style.font_size_expression.as_deref(), Some("revert" | "revert-layer")) {
        let ua = ua_style(tag);
        style.font_size = ua.font_size;
        style.font_size_raw = ua.font_size_raw;
        style.font_size_expression = ua.font_size_expression;
    }
}

fn apply_font_size(style: &mut LayoutStyle, value: &str) {
    let value = value.trim();
    match value.to_ascii_lowercase().as_str() {
        // font-size is inherited; unset therefore has inherit semantics.
        "inherit" | "unset" => {
            style.font_size = None;
            style.font_size_raw = None;
            style.font_size_expression = None;
            return;
        }
        "initial" => {
            style.font_size = Some(16.0);
            style.font_size_raw = None;
            style.font_size_expression = None;
            return;
        }
        "revert" | "revert-layer" => {
            style.font_size = None;
            style.font_size_raw = None;
            style.font_size_expression = Some(value.to_ascii_lowercase());
            return;
        }
        _ => {}
    }
    if matches!(value.to_ascii_lowercase().as_str(), "larger" | "smaller") {
        style.font_size = None;
        style.font_size_raw = Some(crate::Dimension::Em(if value.eq_ignore_ascii_case("larger") { 1.2 } else { 1.0 / 1.2 }));
        style.font_size_expression = None;
        return;
    }
    if value.contains('(') || value.strip_suffix("lh").is_some_and(|n| n.parse::<f32>().is_ok()) {
        style.font_size = None;
        style.font_size_raw = None;
        style.font_size_expression = Some(value.to_string());
        return;
    }
    style.font_size_expression = None;
    match dimension_value(value) {
        crate::Dimension::Px(p) => {
            style.font_size = Some(p);
            style.font_size_raw = None;
        }
        crate::Dimension::Auto => {
            // Keyword sizes (medium/small/large/...) or unknown; map the
            // common ones, else leave to inherit.
            if let Some(px) = font_size_keyword(value.trim()) {
                style.font_size = Some(px);
                style.font_size_raw = None;
            }
        }
        rel => {
            style.font_size = None;
            style.font_size_raw = Some(rel);
        }
    }
}

fn apply_text_spacing(style: &mut LayoutStyle, name: &str, value: &str) {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let (pixels, raw, expression, non_normal) = match lower.as_str() {
        "inherit" | "unset" | "revert" | "revert-layer" => (None, None, None, None),
        "normal" | "initial" => (Some(0.), None, None, Some(false)),
        _ if value.contains('(') => {
            if math::specified_channel_math(value, true).is_none() { return; }
            (None, None, Some(value.into()), Some(true))
        }
        _ => match parse_spacing_length(value) {
            Some(crate::Dimension::Px(px)) => (Some(px), None, None, Some(true)),
            Some(d) => (None, Some(d), None, Some(true)),
            None => return,
        }
    };
    if name == "letter-spacing" {
        style.letter_spacing = pixels;
        style.letter_spacing_raw = raw;
        style.letter_spacing_expression = expression;
        style.letter_spacing_non_normal = non_normal;
    } else {
        style.word_spacing = pixels;
        style.word_spacing_raw = raw;
        style.word_spacing_expression = expression;
    }
}

pub(crate) fn used_text_spacing(style: &mut LayoutStyle, inherited_letter: [f32; 2], inherited_word: [f32; 2],
    em: f32, rem: f32, viewport: [f32; 2], [ch, ex]: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let [vw, vh] = viewport;
    let parts = |expression: Option<&str>, raw, pixels: Option<f32>, inherited| {
        if let Some(value) = expression {
            let calc = |percent_base| resolve_contextual(value, &LengthContext { em_px: em, rem_px: rem, ch_px: ch, vw, vh, percent_base });
            calc(0.).zip(calc(100.)).map(|(offset, full)| [offset, (full - offset) / 100.])
        } else {
            match raw {
                Some(crate::Dimension::Percent(n)) => Some([0., n]),
                Some(crate::Dimension::Ch(n)) => Some([ch * n, 0.]),
                Some(crate::Dimension::Ex(n)) => Some([ex * n, 0.]),
                Some(d) => match d.resolve(em, rem, vw, vh) {
                    crate::Dimension::Px(n) => Some([n, 0.]), _ => None,
                },
                None => pixels.map(|n| [n, 0.]),
            }
        }.unwrap_or(inherited)
    };
    let letter = parts(style.letter_spacing_expression.as_deref(), style.letter_spacing_raw, style.letter_spacing, inherited_letter);
    let word = parts(style.word_spacing_expression.as_deref(), style.word_spacing_raw, style.word_spacing, inherited_word);
    style.local_text_spacing = [
        style.letter_spacing.is_some() || style.letter_spacing_raw.is_some() || style.letter_spacing_expression.is_some(),
        style.word_spacing.is_some() || style.word_spacing_raw.is_some() || style.word_spacing_expression.is_some(),
    ];
    style.letter_spacing_fraction = letter[1];
    style.letter_spacing = Some(letter[0] + em * letter[1]);
    style.word_spacing_fraction = word[1];
    style.word_spacing = Some(word[0] + em * word[1]);
    (letter, word)
}

pub(crate) fn parse_spacing_length(value: &str) -> Option<crate::Dimension> {
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let length = match parser.next().ok()? {
        cssparser::Token::Number { value, .. } if *value == 0.0 => crate::Dimension::Px(0.0),
        cssparser::Token::Percentage { unit_value, .. } if unit_value.is_finite() => crate::Dimension::Percent(*unit_value),
        cssparser::Token::Dimension { value, unit, .. } if value.is_finite() => {
            dimension_value(&format!("{value}{unit}"))
        }
        _ => return None,
    };
    if !parser.is_exhausted() { return None; }
    if matches!(length, crate::Dimension::Percent(_)) { return Some(length); }
    match length.resolve(16.0, 16.0, 1.0, 1.0) {
        crate::Dimension::Px(pixels) if pixels.is_finite() => Some(length),
        _ => None,
    }
}

fn parse_text_indent(value: &str) -> Option<crate::Dimension> {
    // The Level 3 `hanging` and `each-line` keywords change which lines are
    // indented. Keep them invalid until those semantics are represented.
    if split_ws_paren(value).len() != 1 {
        return None;
    }
    let dimension = dimension_value(value);
    (!matches!(dimension, crate::Dimension::Auto)).then_some(dimension)
}

fn apply_text_indent(style: &mut LayoutStyle, value: &str) {
    match value.trim().to_ascii_lowercase().as_str() {
        "initial" => style.text_indent = Some(crate::Dimension::Px(0.0)),
        // This is an inherited property, so `unset` computes like `inherit`.
        "inherit" | "unset" | "revert" | "revert-layer" => style.text_indent = None,
        _ => {
            if let Some(indent) = parse_text_indent(value) {
                style.text_indent = Some(indent);
            }
        }
    }
}

fn apply_gap_value(style: &mut LayoutStyle, row: bool, value: &str) {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    let contextual = lower.contains('(')
        || lower.ends_with('%')
        || ["rem", "em", "ex", "vw", "vh", "vmin", "vmax"]
            .iter()
            .any(|unit| lower.ends_with(unit));
    let expression = if value.eq_ignore_ascii_case("normal") || value.is_empty() || !contextual {
        None
    } else {
        Some(value.to_string())
    };
    let immediate = if value.eq_ignore_ascii_case("normal") || value.is_empty() {
        None
    } else {
        px(value)
    };
    if row {
        style.row_gap = immediate;
        style.row_gap_expression = expression;
    } else {
        style.column_gap = immediate;
        style.column_gap_expression = expression;
    }
}

fn parse_columns(value: &str) -> Option<(&str, Option<i32>)> {
    let parts = split_ws_paren(value);
    if !(1..=2).contains(&parts.len()) { return None; }
    let mut width = None;
    let mut count = None;
    for token in parts {
        if token.eq_ignore_ascii_case("auto") { continue; }
        if let Some(n) = parse_column_count(token) {
            if count.replace(n).is_some() { return None; }
        } else {
            longhands::specified("column-width", token)?;
            if width.replace(token).is_some() { return None; }
        }
    }
    Some((width.unwrap_or("auto"), count))
}

fn parse_column_count(value: &str) -> Option<i32> {
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let count = parser.expect_integer().ok()?;
    (count > 0 && parser.is_exhausted()).then_some(count)
}

pub(crate) fn line_height_expression_is_length(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains('%')
        || [
            "px", "pt", "pc", "in", "cm", "mm", "rem", "em", "ex", "vw", "vh", "vmin", "vmax",
        ]
        .iter()
        .any(|unit| lower.contains(unit))
}

fn apply_system_font(style: &mut LayoutStyle, control: bool) {
    // Blink's default theme resolves the GUI family through Arial and reduces the control size by two CSS points.
    let size = if control { 16.0 - 2.0 * 96.0 / 72.0 } else { 16.0 };
    crate::fonts::reset(style, false);
    style.font_family = Some("Arial".into());
    style.font_size = Some(size);
    style.font_size_raw = None;
    style.font_size_expression = None;
    style.font_weight = Some("400".into());
    style.font_style_italic = Some(false);
    style.font_optical_sizing = Some(crate::FontOpticalSizing::Auto);
    style.font_variation_settings = Some(Vec::new());
    style.line_height = Some(crate::LineHeight::Normal);
    style.line_height_expression = None;
}

/// Parse the layout-relevant portion of the CSS `font` shorthand:
/// `[style || variant || weight || stretch]? size [/ line-height]? family`.
///
/// As in Gecko's shorthand expansion, omitted longhands reset to their
/// initial values instead of inheriting a previously cascaded declaration.
/// We do not model variant/stretch, but still accept their keywords before
/// the required size so modern design-system declarations reach the size,
/// line-height, weight, style, and family fields that affect our layout.
fn apply_font_shorthand(style: &mut LayoutStyle, value: &str) -> bool {
    let value = value.trim();
    if value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("unset") {
        // All modeled font longhands are inherited. Clear earlier declarations,
        // including native-control UA defaults, before the top-down pass.
        style.font_size = None;
        style.font_size_raw = None;
        style.font_size_expression = None;
        style.font_family = None;
        style.font_weight = None;
        style.font_style_italic = None;
        style.font_optical_sizing = None;
        style.font_variation_settings = None;
        style.line_height = None;
        style.line_height_expression = None;
        crate::fonts::reset(style, true);
        return true;
    }
    match value.to_ascii_lowercase().as_str() {
        "caption" | "icon" | "menu" | "message-box" | "small-caption" | "status-bar" => {
            apply_system_font(style, false);
            return true;
        }
        "-webkit-mini-control" | "-webkit-small-control" | "-webkit-control" => {
            apply_system_font(style, true);
            return true;
        }
        _ => {}
    }
    let sections = split_top_level(value, '/');
    let tokens = split_ws_paren(sections[0]);
    let Some(size_index) = tokens.iter().position(|v| is_font_size_token(v)) else { return false };
    let size = tokens[size_index];
    let suffix;
    let (line_height, names) = match sections.as_slice() {
        [_] => (None, &tokens[size_index + 1..]),
        [_, after] if size_index + 1 == tokens.len() => {
            suffix = split_ws_paren(after);
            let Some((height, names)) = suffix.split_first() else { return false };
            (Some(*height), names)
        }
        _ => return false,
    };
    let Some(family) = serialize_font_family(&names.join(" ")) else { return false };
    let mut weight = None;
    let mut slant = None;
    let mut caps = None;
    let mut width = None;
    let mut normals = 0;
    let mut prefix = tokens[..size_index].iter().peekable();
    while let Some(token) = prefix.next() {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "normal" => normals += 1,
            "italic" | "oblique" if slant.is_none() => {
                let mut parsed = lower;
                if parsed == "oblique" {
                    if let Some(angle) = prefix.peek().and_then(|v| angle_degrees(v)) {
                        if !(-90.0..=90.0).contains(&angle) { return false; }
                        parsed = format!("oblique {angle}deg");
                        prefix.next();
                    }
                }
                slant = Some(parsed);
            }
            "small-caps" if caps.is_none() => caps = Some("small-caps"),
            _ if width.is_none() && !lower.ends_with('%') && crate::fonts::width(&lower).is_some() => width = Some(lower),
            _ if weight.is_none() => {
                let Some(parsed) = specified_font_weight(&lower) else { return false };
                weight = Some(parsed);
            }
            _ => return false,
        }
    }
    if normals + [weight.is_some(), slant.is_some(), caps.is_some(), width.is_some()].iter().filter(|v| **v).count() > 4 { return false; }
    if let Some(height) = line_height {
        if height != "normal" && height.parse::<f32>().map_or(true, |h| h < 0.) && !is_font_size_token(height) { return false; }
    }
    crate::fonts::reset(style, false);
    crate::fonts::set(style, "font-style", slant.as_deref().unwrap_or("normal"));
    if let Some(caps) = caps { crate::fonts::set(style, "font-variant-caps", caps); }
    if let Some(width) = width { crate::fonts::set(style, "font-stretch", &width); }
    style.font_weight = Some(weight.unwrap_or_else(|| "400".into()));
    style.font_optical_sizing = Some(crate::FontOpticalSizing::Auto);
    style.font_variation_settings = Some(Vec::new());
    style.line_height = Some(crate::LineHeight::Normal);
    style.line_height_expression = None;
    apply_font_size(style, size);
    if let Some(line_height) = line_height {
        apply_value(style, "line-height", line_height);
    }
    style.font_family = Some(family);
    true
}

/// Normalize a specified CSS font weight while preserving relative keywords
/// until the top-down inheritance pass can see the parent's computed weight.
fn specified_font_weight(value: &str) -> Option<String> {
    let lower = value.trim().to_ascii_lowercase();
    match lower.as_str() {
        "normal" => Some("400".to_string()),
        "bold" => Some("700".to_string()),
        "bolder" | "lighter" => Some(lower),
        _ if lower.contains("sign(") => crate::color::opacity(&lower).filter(|v| !v.1).map(|_| lower),
        _ if lower.contains('(') => {
            let mut input = cssparser::ParserInput::new(&lower);
            let mut parser = cssparser::Parser::new(&mut input);
            let weight = parse_font_variation_number(&mut parser)?;
            parser.is_exhausted().then(|| weight.clamp(1., 1000.).to_string())
        }
        _ => lower
            .parse::<f32>()
            .ok()
            .filter(|weight| weight.is_finite() && (1.0..=1000.0).contains(weight))
            .map(|weight| weight.to_string()),
    }
}

/// Resolve `font-weight` to the numeric computed value defined by CSS Fonts.
/// Relative keywords use the inherited weight table rather than a binary
/// normal/bold threshold.
pub(crate) fn computed_font_weight(specified: Option<&str>, inherited: u16) -> u16 {
    match specified {
        None => inherited,
        Some("inherit" | "unset") => inherited,
        Some("normal" | "initial") => 400,
        Some("bold") => 700,
        Some("bolder") if inherited < 100 => 400,
        Some("bolder") if inherited < 350 => 400,
        Some("bolder") if inherited < 550 => 700,
        Some("bolder") if inherited < 900 => 900,
        Some("bolder") => inherited,
        Some("lighter") if inherited < 100 => inherited,
        Some("lighter") if inherited < 350 => 100,
        Some("lighter") if inherited < 550 => 100,
        Some("lighter") if inherited < 750 => 400,
        Some("lighter") if inherited < 900 => 700,
        Some("lighter") => 700,
        Some(weight) => weight
            .parse::<f32>()
            .ok()
            .filter(|weight| weight.is_finite())
            .map(|weight| weight.round().clamp(1.0, 1000.0) as u16)
            .unwrap_or(inherited),
    }
}

pub(crate) fn used_font_weight(style: &LayoutStyle) -> u16 {
    computed_font_weight(style.font_weight.as_deref(), 400)
}

fn is_font_size_token(value: &str) -> bool {
    let value = value.trim();
    if value.eq_ignore_ascii_case("larger") || value.eq_ignore_ascii_case("smaller") || font_size_keyword(value).is_some() {
        return true;
    }
    if value.parse::<f32>() == Ok(0.) { return true; }
    math::Calculation::parse(value, math::Grammar::LengthPercent).is_some_and(|n| n.nonnegative())
}

fn dimension_value(tok: &str) -> crate::Dimension {
    use crate::Dimension;
    let n = tok.trim();
    if n.eq_ignore_ascii_case("auto") || n.is_empty() {
        return Dimension::Auto;
    }
    // calc()/min()/max()/var(): resolve context-free to px where possible
    // (relative units inside are approximated; rare for these properties).
    if n.contains('(') {
        return px(n).map(Dimension::Px).unwrap_or(Dimension::Auto);
    }
    let lower = n.to_ascii_lowercase();
    let parse = |s: &str| s.trim().parse::<f32>().ok();
    if let Some(v) = lower.strip_suffix('%').and_then(parse) {
        return Dimension::Percent(v / 100.0);
    }
    // Order matters: check `rem` before `em`, `vmin`/`vmax` before `vw`/`vh`.
    if let Some(v) = lower.strip_suffix("rem").and_then(parse) {
        return Dimension::Rem(v);
    }
    if let Some(v) = lower.strip_suffix("em").and_then(parse) {
        return Dimension::Em(v);
    }
    if let Some(v) = lower.strip_suffix("ch").and_then(parse) { return Dimension::Ch(v); }
    if let Some(v) = lower.strip_suffix("ex").and_then(parse) {
        return Dimension::Ex(v);
    }
    if let Some(v) = lower.strip_suffix("vmin").and_then(parse) {
        return Dimension::Vmin(v);
    }
    if let Some(v) = lower.strip_suffix("vmax").and_then(parse) {
        return Dimension::Vmax(v);
    }
    if let Some(v) = lower
        .strip_suffix("dvw")
        .or_else(|| lower.strip_suffix("svw"))
        .or_else(|| lower.strip_suffix("lvw"))
        .and_then(parse)
    {
        return Dimension::Vw(v);
    }
    if let Some(v) = lower
        .strip_suffix("dvh")
        .or_else(|| lower.strip_suffix("svh"))
        .or_else(|| lower.strip_suffix("lvh"))
        .and_then(parse)
    {
        return Dimension::Vh(v);
    }
    if let Some(v) = lower.strip_suffix("vw").and_then(parse) {
        return Dimension::Vw(v);
    }
    if let Some(v) = lower.strip_suffix("vh").and_then(parse) {
        return Dimension::Vh(v);
    }
    if let Some(px) = absolute_pixels(&lower) {
        return Dimension::Px(px);
    }
    // CSS lengths accept a unitless number only when it is zero. Treating
    // arbitrary numbers as pixels changes invalid declarations into tiny
    // geometry (for example `font-size:.813` must be ignored and inherited,
    // not rendered at 0.813px).
    if let Some(v) = parse(&lower).filter(|v| *v == 0.0) {
        return Dimension::Px(v);
    }
    Dimension::Auto
}

/// Parse the currently painted basic-shape subset of `clip-path`.
///
/// The default (and only supported) geometry box is `border-box`. Rejecting
/// the other reference boxes here keeps `@supports` aligned with the geometry
/// we actually paint. Functional coordinates are likewise rejected until
/// their unresolved math can be retained through computed style.
fn parse_clip_path_polygon(value: &str) -> Option<crate::ClipPathPolygon> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    if !lower.starts_with("polygon(") {
        return None;
    }
    let close = value.rfind(')')?;
    let suffix = value[close + 1..].trim();
    if !suffix.is_empty() && !suffix.eq_ignore_ascii_case("border-box") {
        return None;
    }
    let inner = value["polygon(".len()..close].trim();
    let mut components = split_top_level(inner, ',');
    let mut fill_rule = crate::ClipPathFillRule::Nonzero;
    if let Some(first) = components.first().map(|component| component.trim()) {
        if first.eq_ignore_ascii_case("evenodd") {
            fill_rule = crate::ClipPathFillRule::Evenodd;
            components.remove(0);
        } else if first.eq_ignore_ascii_case("nonzero") {
            components.remove(0);
        }
    }
    if components.is_empty() {
        return None;
    }
    let mut points = Vec::with_capacity(components.len());
    for component in components {
        let coordinates = split_ws_paren(component);
        let [x, y] = coordinates.as_slice() else {
            return None;
        };
        if x.contains('(') || y.contains('(') {
            return None;
        }
        let x = dimension_value(x);
        let y = dimension_value(y);
        if matches!(x, crate::Dimension::Auto) || matches!(y, crate::Dimension::Auto) {
            return None;
        }
        let finite = |coordinate: crate::Dimension| match coordinate {
            crate::Dimension::Auto => false,
            crate::Dimension::Px(value)
            | crate::Dimension::Percent(value)
            | crate::Dimension::Em(value)
            | crate::Dimension::Ch(value) | crate::Dimension::Ex(value)
            | crate::Dimension::Rem(value)
            | crate::Dimension::Vw(value)
            | crate::Dimension::Vh(value)
            | crate::Dimension::Vmin(value)
            | crate::Dimension::Vmax(value) => value.is_finite(),
        };
        if !finite(x) || !finite(y) {
            return None;
        }
        points.push((x, y));
    }
    Some(crate::ClipPathPolygon { fill_rule, points })
}

/// Split a 1-or-2 value shorthand into (start, end); a single value applies to
/// both. Used by the logical-property axes (`margin-inline`, `padding-block`).
fn two(value: &str) -> (&str, &str) {
    let values = split_ws_paren(value);
    let a = values.first().copied().unwrap_or("0");
    let b = values.get(1).copied().unwrap_or(a);
    (a, b)
}

/// Set one margin side (0=top,1=right,2=bottom,3=left), tracking `auto` and, for
/// a percentage, deferring resolution to the containing-block width in the
/// top-down pass (recorded in `margin_percent`).
fn set_margin_side(style: &mut LayoutStyle, idx: usize, value: &str) {
    let v = value.trim();
    let is_auto = v.eq_ignore_ascii_case("auto");
    if let Some(expression) = deferred_length_expression(v) {
        style.margin_expressions[idx] = Some(expression);
        style.margin_percent[idx] = None;
        style.margin_relative[idx] = None;
        style.margin_auto[idx] = false;
        set_margin_px(&mut style.margin, idx, 0.0);
        return;
    }
    style.margin_expressions[idx] = None;
    if let Some(frac) = percent_fraction(v) {
        style.margin_percent[idx] = Some(frac);
        style.margin_relative[idx] = None;
        set_margin_px(&mut style.margin, idx, 0.0);
        style.margin_auto[idx] = false;
        return;
    }
    let dimension = dimension_value(v);
    match dimension {
        crate::Dimension::Px(px) => {
            set_margin_px(&mut style.margin, idx, px);
            style.margin_relative[idx] = None;
        }
        crate::Dimension::Em(_)
        | crate::Dimension::Ch(_) | crate::Dimension::Ex(_)
        | crate::Dimension::Rem(_)
        | crate::Dimension::Vw(_)
        | crate::Dimension::Vh(_)
        | crate::Dimension::Vmin(_)
        | crate::Dimension::Vmax(_) => {
            set_margin_px(&mut style.margin, idx, 0.0);
            style.margin_relative[idx] = Some(dimension);
        }
        _ => {
            set_margin_px(&mut style.margin, idx, 0.0);
            style.margin_relative[idx] = None;
        }
    }
    style.margin_auto[idx] = is_auto;
    style.margin_percent[idx] = None;
}

fn set_margin_px(margin: &mut Edges, idx: usize, px: f32) {
    match idx {
        0 => margin.top = px,
        1 => margin.right = px,
        2 => margin.bottom = px,
        3 => margin.left = px,
        _ => {}
    }
}

/// Set one padding side (0=top,1=right,2=bottom,3=left). A percentage is
/// recorded in `padding_percent` and resolved against the containing-block
/// width during the top-down pass; a length is stored directly.
fn set_padding_side(style: &mut LayoutStyle, idx: usize, value: &str) {
    let value = value.trim();
    if let Some(expression) = deferred_length_expression(value) {
        style.padding_expressions[idx] = Some(expression);
        style.padding_percent[idx] = None;
        style.padding_relative[idx] = None;
        set_padding_px(&mut style.padding, idx, 0.0);
        return;
    }
    style.padding_expressions[idx] = None;
    if let Some(frac) = percent_fraction(value) {
        style.padding_percent[idx] = Some(frac);
        style.padding_relative[idx] = None;
        set_padding_px(&mut style.padding, idx, 0.0);
        return;
    }
    let dimension = dimension_value(value);
    match dimension {
        crate::Dimension::Px(px) => {
            set_padding_px(&mut style.padding, idx, px);
            style.padding_relative[idx] = None;
            style.padding_percent[idx] = None;
        }
        crate::Dimension::Em(_)
        | crate::Dimension::Ch(_) | crate::Dimension::Ex(_)
        | crate::Dimension::Rem(_)
        | crate::Dimension::Vw(_)
        | crate::Dimension::Vh(_)
        | crate::Dimension::Vmin(_)
        | crate::Dimension::Vmax(_) => {
            set_padding_px(&mut style.padding, idx, 0.0);
            style.padding_relative[idx] = Some(dimension);
            style.padding_percent[idx] = None;
        }
        _ => {}
    }
}

fn set_padding_px(padding: &mut Edges, idx: usize, px: f32) {
    match idx {
        0 => padding.top = px,
        1 => padding.right = px,
        2 => padding.bottom = px,
        3 => padding.left = px,
        _ => {}
    }
}

/// `padding: <t> <r>? <b>? <l>?`, percentage-aware per side.
fn apply_padding_shorthand(style: &mut LayoutStyle, value: &str) {
    let toks = split_ws_paren(value);
    let (t, r, b, l) = match toks.as_slice() {
        [a] => (*a, *a, *a, *a),
        [v, h] => (*v, *h, *v, *h),
        [t, h, b] => (*t, *h, *b, *h),
        [t, r, b, l, ..] => (*t, *r, *b, *l),
        [] => return,
    };
    set_padding_side(style, 0, t);
    set_padding_side(style, 1, r);
    set_padding_side(style, 2, b);
    set_padding_side(style, 3, l);
}

/// A bare `<number>%` token as a 0..1 fraction (`56.25%` -> `0.5625`). Returns
/// `None` for anything that is not a plain percentage (lengths, `calc(...%)`,
/// keywords), so those keep their existing length handling.
fn percent_fraction(tok: &str) -> Option<f32> {
    let num = tok.trim().strip_suffix('%')?;
    let v: f32 = num.trim().parse().ok()?;
    if v.is_finite() {
        Some(v / 100.0)
    } else {
        None
    }
}

/// `margin: <t> <r>? <b>? <l>?` with per-side `auto` (so `margin: 0 auto`
/// centers).
fn apply_margin_shorthand(style: &mut LayoutStyle, value: &str) {
    let toks = split_ws_paren(value);
    let (t, r, b, l) = match toks.as_slice() {
        [a] => (*a, *a, *a, *a),
        [v, h] => (*v, *h, *v, *h),
        [t, h, b] => (*t, *h, *b, *h),
        [t, r, b, l, ..] => (*t, *r, *b, *l),
        [] => return,
    };
    set_margin_side(style, 0, t);
    set_margin_side(style, 1, r);
    set_margin_side(style, 2, b);
    set_margin_side(style, 3, l);
}

fn px_value(tok: &str) -> Option<f32> {
    let mut n = tok;
    let mut scale = 1.0;

    if let Some(px) = absolute_pixels(n) { return Some(px); }
    if n.ends_with("em") || n.ends_with("rem") {
        n = n.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        scale = 16.0; // 1em = 16px
    } else if n.ends_with("ex") {
        n = n.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        scale = 16.0 * 0.5;
    } else if n.ends_with('%') {
        n = &n[..n.len() - 1];
        scale = 16.0 / 100.0;
    } else {
        n = n.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    }

    if n.chars()
        .any(|c| !(c.is_ascii_digit() || c == '.' || c == '-'))
    {
        return None;
    }
    n.parse::<f32>().ok().map(|v| v * scale)
}

fn token(value: &str) -> Option<&str> {
    value.split_whitespace().next()
}

fn set_background_gradients(style: &mut LayoutStyle, value: &str) -> Option<image_values::ImageSource> {
    let (layers, radial_geometries, gradient) =
        parse_background_gradient_layers(value, style.color_scheme_dark, style.color.unwrap_or(crate::color::BLACK));
    style.background_gradient = layers.iter().find_map(|layer| match layer {
        crate::BackgroundGradientLayer::Linear { angle, stops, .. } => {
            Some((*angle, stops.clone()))
        }
        _ => None,
    });
    style.background_radial_gradient = layers.iter().find_map(|layer| match layer {
        crate::BackgroundGradientLayer::Radial { center, stops } => Some((*center, stops.clone())),
        _ => None,
    });
    style.background_radial_gradient_geometry =
        layers
            .iter()
            .zip(&radial_geometries)
            .find_map(|(layer, geometry)| {
                matches!(layer, crate::BackgroundGradientLayer::Radial { .. })
                    .then(|| geometry.clone()).flatten()
            });
    style.background_conic_gradient = layers.iter().find_map(|layer| match layer {
        crate::BackgroundGradientLayer::Conic {
            angle,
            center,
            stops,
        } => Some((*angle, *center, stops.clone())),
        _ => None,
    });
    style.background_gradient_layers = layers;
    style.background_gradient_layer_radial_geometries = radial_geometries;
    gradient
}

fn parse_background_gradient_layers(
    value: &str,
    dark_scheme: bool,
    current: crate::color::CssColor,
) -> (
    Vec<crate::BackgroundGradientLayer>,
    Vec<Option<crate::RadialGradientGeometry>>,
    Option<image_values::ImageSource>,
) {
    let mut layers = Vec::new();
    let mut radial_geometries = Vec::new();
    let authored = split_top_level(value, ',');
    let single = authored.len() == 1;
    let mut gradient = None;
    for authored_layer in authored {
        for token in split_ws_paren(authored_layer.trim()) {
            let Some((name, _)) = token.split_once('(') else { continue };
            if !name.to_ascii_lowercase().ends_with("-gradient") {
                continue;
            }
            let lower = token.to_ascii_lowercase();
            if let Some(parsed) =
                gradient::Gradient::parse(&lower, None).and_then(|g| g.paint_data(current, dark_scheme))
            {
                radial_geometries.push(parsed.radial.clone());
                if single {
                    layers.push(parsed.layer.clone());
                    gradient = Some(image_values::ImageSource::Gradient(parsed));
                } else {
                    layers.push(parsed.layer);
                }
            }
            break;
        }
    }
    (layers, radial_geometries, gradient)
}

fn parse_gradient_center(value: &str) -> (f32, f32) {
    let mut center = (0.5, 0.5);
    let mut percentages = value.split_whitespace().filter_map(percent_fraction);
    if let Some(x) = percentages.next() {
        center.0 = x;
    }
    if let Some(y) = percentages.next() {
        center.1 = y;
    }
    for token in value.split_whitespace() {
        match token {
            "left" => center.0 = 0.0,
            "right" => center.0 = 1.0,
            "top" => center.1 = 0.0,
            "bottom" => center.1 = 1.0,
            // `center` leaves the corresponding unspecified axis at 50%.
            _ => {}
        }
    }
    center
}

pub(crate) fn parse_css_angle(value: &str) -> Option<f32> {
    math::degrees(value)
}

/// Extract the first `url(...)` reference from a `background`/`background-image`
/// value, unquoted. Ignores any other layers in the same shorthand (gradients,
/// `no-repeat`, etc.): we paint the referenced image, not the gradient.
fn parse_url(value: &str) -> Option<String> {
    let start = value.find("url(")?;
    let mut input = cssparser::ParserInput::new(&value[start..]);
    if let Ok(url) = cssparser::Parser::new(&mut input).expect_url() {
        return (!url.is_empty()).then(|| url.to_string());
    }
    let start = start + 4;
    let mut depth = 1i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut end = None;
    for (offset, character) in value[start..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active) = quote {
            if character == active {
                quote = None;
            }
            continue;
        }
        match character {
            '\'' | '"' => quote = Some(character),
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(start + offset);
                    break;
                }
            }
            _ => {}
        }
    }
    let inner = value[start..end?].trim();
    let unquoted = inner.trim_matches(|c| c == '"' || c == '\'');
    if unquoted.is_empty() {
        None
    } else {
        Some(unquoted.to_string())
    }
}

type ParsedFlexBasis = (crate::Dimension, Option<std::sync::Arc<GridCalcExpression>>);

fn parse_flex_basis(value: &str) -> Option<ParsedFlexBasis> {
    let value = value.trim();
    if value.contains('(') {
        return GridCalcExpression::parse(value)
            .map(|calc| (crate::Dimension::Auto, Some(std::sync::Arc::new(calc))));
    }
    if ["auto", "initial", "unset", "inherit", "revert", "revert-layer"]
        .iter().any(|keyword| value.eq_ignore_ascii_case(keyword))
    {
        return Some((crate::Dimension::Auto, None));
    }
    let dimension = dimension_value(value);
    use crate::Dimension::*;
    let number = match dimension {
        Px(number) | Percent(number) | Em(number) | Ex(number) | Ch(number) | Rem(number)
        | Vw(number) | Vh(number) | Vmin(number) | Vmax(number) => number,
        Auto => return None,
    };
    (number.is_finite() && number >= 0.0).then_some((dimension, None))
}

fn set_flex_basis(style: &mut LayoutStyle, value: &str) {
    if let Some((basis, calc)) = parse_flex_basis(value) {
        style.flex_basis = basis;
        style.flex_basis_calc = calc;
    }
}

fn flex_shorthand_value(value: &str) -> Option<(f32, f32, ParsedFlexBasis)> {
    let auto = || (crate::Dimension::Auto, None);
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") { return Some((0.0, 0.0, auto())); }
    if value.eq_ignore_ascii_case("auto") { return Some((1.0, 1.0, auto())); }
    if ["initial", "unset", "revert", "revert-layer"]
        .iter().any(|keyword| value.eq_ignore_ascii_case(keyword))
    {
        return Some((0.0, 1.0, auto()));
    }
    let tokens = split_ws_paren(value);
    let number = |token: &str| token.parse::<f32>().ok()
        .filter(|number| number.is_finite() && *number >= 0.0);
    let zero = || (crate::Dimension::Px(0.0), None);
    let basis = |token: &str| {
        if ["initial", "inherit", "unset", "revert", "revert-layer"]
            .iter().any(|keyword| token.eq_ignore_ascii_case(keyword))
        {
            None
        } else {
            parse_flex_basis(token)
        }
    };
    match tokens.as_slice() {
        [a] => match number(a) {
            Some(grow) => Some((grow, 1.0, zero())),
            None => Some((1.0, 1.0, basis(a)?)),
        },
        [a, b] => match (number(a), number(b)) {
            (Some(grow), Some(shrink)) => Some((grow, shrink, zero())),
            (Some(grow), None) => Some((grow, 1.0, basis(b)?)),
            (None, Some(grow)) => Some((grow, 1.0, basis(a)?)),
            _ => None,
        },
        [a, b, c] => {
            if let Some(grow) = number(a) {
                Some((grow, number(b)?, basis(c)?))
            } else {
                Some((number(b)?, number(c)?, basis(a)?))
            }
        }
        _ => None,
    }
}

/// Commit all shorthand components together so invalid values preserve the cascade.
fn parse_flex_shorthand(style: &mut LayoutStyle, value: &str) {
    if value.trim().eq_ignore_ascii_case("inherit") {
        set_flex_basis(style, value);
        return;
    }
    if let Some((grow, shrink, (basis, calc))) = flex_shorthand_value(value) {
        style.flex_grow = Some(grow);
        style.flex_shrink = Some(shrink);
        style.flex_basis = basis;
        style.flex_basis_calc = calc;
    }
}

/// Parse `flex-flow: <flex-direction> || <flex-wrap>`. The two constituents
/// may appear in either order and each may appear at most once. Shorthand
/// omission resets the other constituent to its initial value rather than
/// retaining an earlier longhand winner.
fn parse_flex_flow_shorthand(
    value: &str,
) -> Option<(taffy::FlexDirection, taffy::FlexWrap)> {
    let lower = value.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some((taffy::FlexDirection::Row, taffy::FlexWrap::NoWrap));
    }

    let tokens = lower.split_whitespace().collect::<Vec<_>>();
    if tokens.is_empty() || tokens.len() > 2 {
        return None;
    }
    let mut direction = None;
    let mut wrap = None;
    for token in tokens {
        let parsed_direction = match token {
            "row" => Some(taffy::FlexDirection::Row),
            "row-reverse" => Some(taffy::FlexDirection::RowReverse),
            "column" => Some(taffy::FlexDirection::Column),
            "column-reverse" => Some(taffy::FlexDirection::ColumnReverse),
            _ => None,
        };
        if let Some(parsed) = parsed_direction {
            if direction.replace(parsed).is_some() {
                return None;
            }
            continue;
        }
        let parsed_wrap = match token {
            "nowrap" => Some(taffy::FlexWrap::NoWrap),
            "wrap" => Some(taffy::FlexWrap::Wrap),
            "wrap-reverse" => Some(taffy::FlexWrap::WrapReverse),
            _ => None,
        };
        if let Some(parsed) = parsed_wrap {
            if wrap.replace(parsed).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    Some((
        direction.unwrap_or(taffy::FlexDirection::Row),
        wrap.unwrap_or(taffy::FlexWrap::NoWrap),
    ))
}

/// `background-size: 10px` / `0.857em` / `10px 20px` -> explicit px pair.
/// Keyword values (`cover`, `contain`, `auto`) are left unhandled (`None`, the
/// "stretch to fill the box" fallback) since evaluating them needs the
/// image's own intrinsic aspect ratio, which is not known until it is
/// fetched, well after style resolution.
fn parse_background_size(value: &str) -> Option<(f32, f32)> {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    match tokens.as_slice() {
        [one] => px_value(one).map(|v| (v, v)),
        [w, h] => Some((px_value(w)?, px_value(h)?)),
        _ => None,
    }
}

fn parse_background_size_fit(value: &str) -> Option<crate::ObjectFit> {
    let size = value.rsplit_once('/').map_or(value, |(_, size)| size);
    if size.split_whitespace().any(|token| token == "cover") {
        Some(crate::ObjectFit::Cover)
    } else if size.split_whitespace().any(|token| token == "contain") {
        Some(crate::ObjectFit::Contain)
    } else {
        None
    }
}

fn parse_image_repeat(value: &str) -> Option<(bool, bool)> {
    let tokens: Vec<&str> = split_ws_paren(value)
        .into_iter()
        .filter(|token| {
            matches!(
                token.to_ascii_lowercase().as_str(),
                "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "space" | "round"
            )
        })
        .collect();
    match tokens.as_slice() {
        [token, ..] if token.eq_ignore_ascii_case("repeat-x") => Some((true, false)),
        [token, ..] if token.eq_ignore_ascii_case("repeat-y") => Some((false, true)),
        [x, y, ..] => Some((
            !x.eq_ignore_ascii_case("no-repeat"),
            !y.eq_ignore_ascii_case("no-repeat"),
        )),
        [both] => {
            let repeat = !both.eq_ignore_ascii_case("no-repeat");
            Some((repeat, repeat))
        }
        _ => None,
    }
}

fn parse_background_origin(value: &str) -> Option<crate::BackgroundOrigin> {
    match value.trim().to_ascii_lowercase().as_str() {
        "border-box" => Some(crate::BackgroundOrigin::BorderBox),
        "padding-box" => Some(crate::BackgroundOrigin::PaddingBox),
        "content-box" => Some(crate::BackgroundOrigin::ContentBox),
        _ => None,
    }
}

fn parse_background_clip(value: &str) -> Option<crate::BackgroundClip> {
    match value.trim().to_ascii_lowercase().as_str() {
        "border-box" => Some(crate::BackgroundClip::BorderBox),
        "padding-box" => Some(crate::BackgroundClip::PaddingBox),
        "content-box" => Some(crate::BackgroundClip::ContentBox),
        "text" => Some(crate::BackgroundClip::Text),
        _ => None,
    }
}

/// Parse the first layer of `background-position`.
///
/// Percentages are retained as fractions of the space left after sizing the
/// image, while lengths remain start-edge offsets. This distinction is
/// essential for CSS sprites: centering a 48px image in a 24px owner moves it
/// by -12px, whereas `background-position:0` must leave it at the start edge
/// and `background-position:-24px` must select its second 24px frame.
pub(crate) fn parse_background_position(value: &str) -> crate::BackgroundPosition {
    use crate::{BackgroundPosition, BackgroundPositionAxis};

    let first_layer = split_top_level(value, ',')
        .into_iter()
        .next()
        .unwrap_or(value)
        .trim();
    let tokens = split_ws_paren(first_layer);
    let center = BackgroundPositionAxis::percentage(0.5);
    let start = BackgroundPositionAxis::percentage(0.0);
    let end = BackgroundPositionAxis::percentage(1.0);

    let numeric = |token: &str| {
        let token = token.trim();
        if let Some(number) = token.strip_suffix('%') {
            let percentage = number.parse::<f32>().ok()? / 100.0;
            return percentage
                .is_finite()
                .then(|| BackgroundPositionAxis::percentage(percentage));
        }
        if token.starts_with("calc(") {
            let (px, percent) = pixel_percentage(token)?;
            return Some(BackgroundPositionAxis::length_percentage(
                px.unwrap_or_default(), percent.unwrap_or_default() / 100.0));
        }
        px_value(token)
            .filter(|length| length.is_finite())
            .map(BackgroundPositionAxis::pixels)
    };
    let horizontal_keyword = |token: &str| match token {
        "left" => Some(start),
        "right" => Some(end),
        _ => None,
    };
    let vertical_keyword = |token: &str| match token {
        "top" => Some(start),
        "bottom" => Some(end),
        _ => None,
    };

    match tokens.as_slice() {
        [] => BackgroundPosition::default(),
        [one] => {
            if let Some(y) = vertical_keyword(one) {
                BackgroundPosition::new(center, y)
            } else {
                let x = horizontal_keyword(one)
                    .or_else(|| (*one == "center").then_some(center))
                    .or_else(|| numeric(one))
                    .unwrap_or(center);
                BackgroundPosition::new(x, center)
            }
        }
        [first, second] => {
            if let Some(y) = vertical_keyword(first) {
                let x = horizontal_keyword(second)
                    .or_else(|| (*second == "center").then_some(center))
                    .unwrap_or(center);
                return BackgroundPosition::new(x, y);
            }
            if let Some(x) = horizontal_keyword(first) {
                let y = vertical_keyword(second)
                    .or_else(|| (*second == "center").then_some(center))
                    .or_else(|| numeric(second))
                    .unwrap_or(center);
                return BackgroundPosition::new(x, y);
            }
            if let Some(x) = horizontal_keyword(second) {
                let y = vertical_keyword(first)
                    .or_else(|| (*first == "center").then_some(center))
                    .unwrap_or(center);
                return BackgroundPosition::new(x, y);
            }
            let x = (*first == "center")
                .then_some(center)
                .or_else(|| numeric(first))
                .unwrap_or(center);
            let y = vertical_keyword(second)
                .or_else(|| (*second == "center").then_some(center))
                .or_else(|| numeric(second))
                .unwrap_or(center);
            BackgroundPosition::new(x, y)
        }
        _ => {
            // Three/four-value syntax anchors an offset to a named edge:
            // `right 10px bottom 20px` => `calc(100% - 10px)
            // calc(100% - 20px)`.
            let mut x = None;
            let mut y = None;
            let mut index = 0;
            while index < tokens.len() {
                let token = tokens[index];
                let (axis, from_end) = match token {
                    "left" => (Some(false), false),
                    "right" => (Some(false), true),
                    "top" => (Some(true), false),
                    "bottom" => (Some(true), true),
                    "center" => {
                        if x.is_none() {
                            x = Some(center);
                        } else if y.is_none() {
                            y = Some(center);
                        }
                        index += 1;
                        continue;
                    }
                    _ => (None, false),
                };
                if let Some(vertical) = axis {
                    let offset = tokens.get(index + 1).and_then(|next| numeric(next));
                    let position = match offset {
                        Some(offset) if from_end => BackgroundPositionAxis::from_end_offset(offset),
                        Some(offset) => offset,
                        None if from_end => end,
                        None => start,
                    };
                    if vertical {
                        y = Some(position);
                    } else {
                        x = Some(position);
                    }
                    index += usize::from(offset.is_some());
                } else if let Some(position) = numeric(token) {
                    if x.is_none() {
                        x = Some(position);
                    } else if y.is_none() {
                        y = Some(position);
                    }
                }
                index += 1;
            }
            BackgroundPosition::new(x.unwrap_or(center), y.unwrap_or(center))
        }
    }
}

fn specified_text_shadow(value: &str) -> Option<String> {
    let shadows = parse_text_shadow(value, false)?;
    if shadows.is_empty() { return Some("none".into()); }
    let mut result = Vec::new();
    for layer in split_top_level(value, ',') {
        let mut lengths = Vec::new();
        let mut color = None;
        for part in split_ws_paren(layer.trim()) {
            if let Some(css) = crate::color::specified(part) { color = Some(css); }
            else { lengths.push(animation_length(part)?); }
        }
        if let Some(css) = color { lengths.insert(0, css); }
        result.push(lengths.join(" "));
    }
    Some(result.join(", "))
}

fn parse_text_shadow(value: &str, dark_scheme: bool) -> Option<std::sync::Arc<[crate::TextShadow]>> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("none") { return Some(std::sync::Arc::from([])); }
    let mut shadows = Vec::new();
    for layer in split_top_level(value, ',') {
        let mut lengths = Vec::new();
        let mut color = None;
        let mut saw_color = false;
        for token in split_ws_paren(layer.trim()) {
            let length = dimension_value(token);
            if !matches!(length, crate::Dimension::Auto | crate::Dimension::Percent(_)) {
                lengths.push(length);
            } else if !saw_color && token.eq_ignore_ascii_case("currentcolor") {
                saw_color = true;
            } else if !saw_color {
                color = Some(crate::color::parse_style_color(token, dark_scheme)?);
                saw_color = true;
            } else {
                return None;
            }
        }
        if !(2..=3).contains(&lengths.len()) || lengths.iter().any(|length| match length {
            crate::Dimension::Px(v) | crate::Dimension::Em(v) | crate::Dimension::Ch(v) | crate::Dimension::Ex(v)
            | crate::Dimension::Rem(v) | crate::Dimension::Vw(v) | crate::Dimension::Vh(v)
            | crate::Dimension::Vmin(v) | crate::Dimension::Vmax(v) => !v.is_finite(),
            _ => true,
        }) { return None; }
        let blur = lengths.get(2).copied().unwrap_or(crate::Dimension::Px(0.0));
        let blur_value = match blur {
            crate::Dimension::Px(v) | crate::Dimension::Em(v) | crate::Dimension::Ch(v) | crate::Dimension::Ex(v)
            | crate::Dimension::Rem(v) | crate::Dimension::Vw(v) | crate::Dimension::Vh(v)
            | crate::Dimension::Vmin(v) | crate::Dimension::Vmax(v) => v,
            _ => return None,
        };
        if !blur_value.is_finite() || blur_value < 0.0 { return None; }
        shadows.push(crate::TextShadow { offset_x: lengths[0], offset_y: lengths[1], blur, color });
    }
    (!shadows.is_empty()).then(|| shadows.into())
}

/// Parse a list of Gaussian blur filters. Consecutive blurs combine by adding
/// their variances. Unsupported filter functions remain outside this subset.
fn parse_blur_filter(value: &str) -> Option<Option<Box<[crate::Dimension]>>> {
    let value = value.trim().to_ascii_lowercase();
    if value.eq_ignore_ascii_case("none") { return Some(None); }
    let mut rest = value.as_str();
    let mut radii = Vec::new();
    while !rest.is_empty() {
        rest = rest.strip_prefix("blur(")?;
        let end = find_matching_paren(rest)?;
        let inner = rest[..end].trim();
        let radius = if inner.is_empty() { crate::Dimension::Px(0.0) } else { filter_length_value(inner, 0.0)? };
        let amount = match radius {
            crate::Dimension::Px(v) | crate::Dimension::Em(v) | crate::Dimension::Ch(v) | crate::Dimension::Ex(v)
            | crate::Dimension::Rem(v) | crate::Dimension::Vw(v) | crate::Dimension::Vh(v)
            | crate::Dimension::Vmin(v) | crate::Dimension::Vmax(v) => v,
            _ => return None,
        };
        if !amount.is_finite() || amount < 0.0 { return None; }
        if inner.parse::<f32>().ok().is_some_and(|v| v != 0.0) { return None; }
        radii.push(radius);
        rest = rest[end + 1..].trim_start();
    }
    (!radii.is_empty()).then(|| Some(radii.into_boxed_slice()))
}

const INHERITED_ALIGNMENT_OR_SIZE: u8 = 128;

pub(crate) fn inherit_layout_properties(style: &mut LayoutStyle, parent: Option<&LayoutStyle>) {
    if let Some(transitions) = &mut style.transitions {
        transitions.inherit_from(parent.and_then(|p| p.transitions.as_deref()));
    }
    if style.inherited_layout_properties & INHERITED_ALIGNMENT_OR_SIZE != 0 {
        alignment::inherit(style,parent);
        intrinsic_size::inherit(style,parent);
    }
    let bits = style.inherited_layout_properties;
    for i in 0..4 {
        if bits & (1 << i) != 0 {
            style.inset[i] = parent.and_then(|p| p.inset[i]);
            style.inset_expressions[i] = parent.and_then(|p| p.inset_expressions[i].clone());
            style.inset_calc[i] = parent.and_then(|p| p.inset_calc[i].clone());
        }
    }
    if bits & 16 != 0 { style.order = parent.map_or(0, |p| p.order); }
    if bits & 32 != 0 {
        style.position = parent.and_then(|p| p.position);
        style.position_fixed = parent.is_some_and(|p| p.position_fixed);
        style.position_sticky = parent.is_some_and(|p| p.position_sticky);
    }
    if bits & 64 != 0 { style.z_index = parent.and_then(|p| p.z_index); }
}

pub(crate) fn inherit_filters(style: &mut LayoutStyle, parent: Option<&LayoutStyle>) {
    if style.inherit_filter {
        style.filter_blur = parent.and_then(|p| p.filter_blur.clone());
        style.filter_color_ops = parent.and_then(|p| p.filter_color_ops.clone());
        set_containing_block_trigger(style, crate::CB_TRIGGER_FILTER, parent.is_some_and(|p|
            p.containing_block_triggers & crate::CB_TRIGGER_FILTER != 0));
    }
    if style.inherit_backdrop_filter {
        style.backdrop_filter = parent.and_then(|p| p.backdrop_filter.clone());
        set_containing_block_trigger(style, crate::CB_TRIGGER_BACKDROP_FILTER, style.backdrop_filter.is_some());
    }
}

fn filter_length_value(token: &str, minimum: f32) -> Option<crate::Dimension> {
    use crate::Dimension;
    if token.contains('(') { return None; }
    if token.parse::<f32>().is_ok_and(|v| v != 0.) { return None; }
    let length = dimension_value(token);
    match length.resolve(1., 1., 1., 1.) {
        Dimension::Px(n) if n.is_finite() && n >= minimum => Some(length),
        _ => None,
    }
}

fn filter_factor(value: &str) -> Option<f32> {
    if value.is_empty() { return Some(1.); }
    scale_number(value).filter(|v| *v >= 0.)
}

fn parse_drop_shadow(argument: &str, dark_scheme: bool) -> Option<crate::TextShadow> {
    let tokens = split_ws_paren(argument);
    let mut lengths = tokens.as_slice();
    let mut shadow_color = None;
    if let Some(parsed) = border_color(lengths.first()?, dark_scheme) {
        shadow_color = parsed;
        lengths = &lengths[1..];
    } else if let Some(parsed) = border_color(lengths.last()?, dark_scheme) {
        shadow_color = parsed;
        lengths = &lengths[..lengths.len() - 1];
    }
    let (x, y, blur) = match lengths {
        [x, y] => (x, y, crate::Dimension::Px(0.0)),
        [x, y, blur] => (x, y, filter_length_value(blur, 0.0)?),
        _ => return None,
    };
    Some(crate::TextShadow {
        offset_x: filter_length_value(x, f32::NEG_INFINITY)?,
        offset_y: filter_length_value(y, f32::NEG_INFINITY)?,
        blur,
        color: shadow_color,
    })
}

pub(crate) fn parse_filter_list(value: &str, dark_scheme: bool) -> Option<(Option<Box<[crate::Dimension]>>, Option<Box<[crate::FilterOperation]>>)> {
    if let Some(blur) = parse_blur_filter(value) { return Some((blur, None)); }
    let mut rest = value.trim();
    let mut radii = Vec::new();
    let mut operations = Vec::new();
    let mut has_color = false;
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = open + 1 + find_matching_paren(&rest[open + 1..])?;
        let name = rest[..open].to_ascii_lowercase();
        let argument = rest[open + 1..close].trim();
        let op = if name != "drop-shadow" && name != "url" && argument.contains('(') {
            let operation = filter_math::function(&name, argument)?;
            if let crate::FilterOperation::Blur(radius) = operation { radii.push(radius); }
            else { has_color = true; }
            operation
        } else if name == "url" {
            has_color = true;
            crate::FilterOperation::Url(image_values::url(&rest[..=close], None)?.into())
        } else if name == "blur" {
            let token = &rest[..=close];
            let blur = parse_blur_filter(token)??;
            let radius = *blur.first()?;
            radii.push(radius);
            crate::FilterOperation::Blur(radius)
        } else if name == "drop-shadow" {
            has_color = true;
            if let Some(shadow) = parse_drop_shadow(argument, dark_scheme) {
                crate::FilterOperation::DropShadow(shadow)
            } else { filter_math::shadow(argument, dark_scheme)? }
        } else if name == "hue-rotate" {
            let angle = if argument.is_empty() || argument.parse::<f32>() == Ok(0.) { 0. }
                else { parse_css_angle(argument)? };
            if !angle.is_finite() { return None; }
            has_color = true;
            crate::FilterOperation::HueRotate(angle)
        } else {
            let amount = filter_factor(argument)?;
            has_color = true;
            match name.as_str() {
                "brightness" => crate::FilterOperation::Brightness(amount),
                "contrast" => crate::FilterOperation::Contrast(amount),
                "grayscale" => crate::FilterOperation::Grayscale(amount.min(1.0)),
                "opacity" => crate::FilterOperation::Opacity(amount.min(1.0)),
                "invert" => crate::FilterOperation::Invert(amount.min(1.0)),
                "sepia" => crate::FilterOperation::Sepia(amount.min(1.0)),
                "saturate" => crate::FilterOperation::Saturate(amount),
                _ => return None,
            }
        };
        operations.push(op);
        rest = rest[close + 1..].trim_start();
    }
    if operations.is_empty() { return None; }
    Some((Some(radii.into_boxed_slice()), has_color.then(|| operations.into_boxed_slice())))
}

pub(crate) fn inherited_shadow(parent: &LayoutStyle) -> Option<std::sync::Arc<str>> {
    let mut specified = parent.box_shadow_css.as_deref().map(|s| split_top_level(s, ',').into_iter());
    let layers: Vec<_> = parent.box_shadows().map(|shadow| {
        let source = specified.as_mut().and_then(Iterator::next);
        let ink = match source {
            Some(value) => split_ws_paren(value).into_iter()
                .find(|v| crate::color::CssColor::parse_declaration(v, parent.color_scheme_dark, shadow.color).is_some())
                .unwrap_or("currentcolor").to_owned(),
            None => shadow.color.to_css(),
        };
        format!("{ink} {}px {}px {}px {}px{}", shadow.offset_x, shadow.offset_y, shadow.blur,
            shadow.spread, if shadow.inset { " inset" } else { "" })
    }).collect();
    (!layers.is_empty()).then(|| layers.join(", ").into())
}

pub(crate) fn resolve_box_shadows(style: &mut LayoutStyle, em: f32, root: f32, vw: f32, vh: f32) {
    if let Some(source) = style.box_shadow_css.clone() {
        set_shadow_layers(style, &source, Some((em, root, vw, vh)));
    }
}

fn set_shadow_layers(style: &mut LayoutStyle, value: &str, context: Option<(f32, f32, f32, f32)>) {
    let mut layers = split_top_level(value, ',').into_iter()
        .filter_map(|s| parse_box_shadow(s, style.color, style.color_scheme_dark, context));
    style.box_shadow = layers.next();
    style.box_shadow_tail = layers.next().map(|first| std::iter::once(first).chain(layers).collect());
}

fn parse_box_shadow(
    value: &str,
    current_color: Option<crate::color::CssColor>,
    dark_scheme: bool,
    context: Option<(f32, f32, f32, f32)>,
) -> Option<crate::BoxShadow> {
    let current = current_color.unwrap_or(crate::color::BLACK);
    let layer = shadow::parse(value, |token| match context {
        Some((em, root, vw, vh)) => resolve_contextual_length(token, em, root, vw, vh, 0.0),
        None => px_value(token),
    }, |token| crate::color::CssColor::parse(token, dark_scheme, current))?;
    Some(crate::BoxShadow {
        offset_x: layer.lengths[0],
        offset_y: layer.lengths[1],
        blur: layer.lengths.get(2).copied().unwrap_or(0.).max(0.),
        spread: layer.lengths.get(3).copied().unwrap_or(0.),
        color: layer.color.unwrap_or(current),
        inset: layer.inset,
    })
}

/// Split on ASCII whitespace at paren depth 0, so a functional color like
/// `rgba(0, 0, 0, .15)` (whose internal spaces are not token separators) stays
/// one token.
pub(crate) fn split_ws_paren(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c.is_whitespace() && depth == 0 {
            if let Some(st) = start.take() {
                out.push(&s[st..i]);
            }
            continue;
        }
        if start.is_none() {
            start = Some(i);
        }
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            // CSS Syntax 4.3.7: an escape is up to six hex digits and one optional whitespace, or one other code point.
            '\\' => {
                let mut digits = 0;
                while digits < 6 && chars.peek().is_some_and(|(_, d)| d.is_ascii_hexdigit()) {
                    chars.next();
                    digits += 1;
                }
                if digits == 0 || chars.peek().is_some_and(|(_, w)| w.is_whitespace()) {
                    chars.next();
                }
            }
            _ => {}
        }
    }
    if let Some(st) = start {
        out.push(&s[st..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functional_flex_basis_owners_follow_winning_declarations() {
        let initial = "flex:0 0 calc(50% - 1em)";
        for reset in ["flex-basis:80px", "flex:none", "flex:auto", "flex:initial", "flex:1 1 0"] {
            let style = compute_style("div", Some(&format!("{initial};{reset}")));
            assert!(style.flex_basis_calc.is_none(), "{reset}");
        }
        for invalid in ["flex-basis:bananas", "flex-basis:-20px", "flex-basis:calc(1px + bananas)",
            "flex:-1", "flex:0 0 bananas", "flex:0 0 calc(1px) extra", "flex:10px 20px",
            "flex:1 initial", "flex:0 0 inherit"]
        {
            let style = compute_style("div", Some(&format!("{initial};{invalid}")));
            let calc = style.flex_basis_calc.as_ref().expect(invalid);
            set_grid_calc_context(&style, 20.0, 16.0, 10.0, 10.0);
            assert_eq!(calc.resolve(600.0), 280.0, "{invalid}");
            assert_eq!(style.flex_grow, Some(0.0));
            assert_eq!(style.flex_shrink, Some(0.0));
        }

        assert!(!supports_declaration("flex", "1 initial"));
        assert!(!supports_declaration("flex", "0 0 inherit"));

        let mut style = compute_style("div", Some(initial));
        set_grid_calc_context(&style, 20.0, 16.0, 10.0, 10.0);
        let retained = style.clone();
        let owner = std::sync::Arc::downgrade(style.flex_basis_calc.as_ref().unwrap());
        let native = crate::to_taffy_style(&style);
        apply_declarations_with_locked_color_scheme(&mut style, "flex:none");
        assert!(style.flex_basis_calc.is_none());
        assert_eq!(resolve_grid_calc(native.flex_basis.into_raw().calc_value(), 600.0), 280.0);
        drop(native);
        drop(retained);
        assert!(owner.upgrade().is_none());
    }

    #[test]
    fn direction_parses_inherited_state_and_supports_only_real_values() {
        assert_eq!(
            compute_style("div", Some("direction:rtl")).direction,
            Some(taffy::Direction::Rtl)
        );
        assert_eq!(
            compute_style("div", Some("direction:rtl;direction:initial")).direction,
            Some(taffy::Direction::Ltr)
        );
        assert_eq!(
            compute_style("div", Some("direction:rtl;direction:inherit")).direction,
            None
        );
        assert!(supports_declaration("direction", "rtl"));
        assert!(supports_declaration("direction", "ltr"));
        assert!(!supports_declaration("direction", "auto"));
    }

    #[test]
    fn logical_borders_resolve_final_direction_and_cascade_with_physical_sides() {
        let later_logical = compute_style(
            "div",
            Some(
                "direction:rtl;border-right:4px solid #2f9e44;\
                 border-inline-start:12px solid #862e9c",
            ),
        );
        assert_eq!(later_logical.border.right, 12.0);
        assert_eq!(later_logical.border_model.colors.right.map(crate::color::CssColor::to_rgba8), Some([0x86, 0x2e, 0x9c, 255]));

        let later_physical = compute_style(
            "div",
            Some(
                "direction:rtl;border-inline-start:12px solid #c2255c;\
                 border-right:4px solid #0b7285",
            ),
        );
        assert_eq!(later_physical.border.right, 4.0);
        assert_eq!(later_physical.border_model.colors.right.map(crate::color::CssColor::to_rgba8), Some([0x0b, 0x72, 0x85, 255]));

        let late_direction = compute_style(
            "div",
            Some("border-inline-start:10px solid red;direction:rtl"),
        );
        assert_eq!(late_direction.border.left, 0.0);
        assert_eq!(late_direction.border.right, 10.0);
    }

    #[test]
    fn logical_border_pairs_expand_start_end_components_and_supports_grammar() {
        let style = compute_style(
            "div",
            Some(
                "border-inline:8px solid #f08c00;\
                 border-inline-width:5px 9px;\
                 border-block:3px dashed #1971c2;\
                 border-block-color:#e03131 #2f9e44",
            ),
        );
        assert_eq!((style.border.left, style.border.right), (5.0, 9.0));
        assert_eq!((style.border.top, style.border.bottom), (3.0, 3.0));
        assert_eq!(style.border_model.styles.left, crate::BorderStyle::Solid);
        assert_eq!(style.border_model.styles.top, crate::BorderStyle::Dashed);
        assert_eq!(style.border_model.colors.top.map(crate::color::CssColor::to_rgba8), Some([0xe0, 0x31, 0x31, 255]));
        assert_eq!(style.border_model.colors.bottom.map(crate::color::CssColor::to_rgba8), Some([0x2f, 0x9e, 0x44, 255]));

        for (property, value) in [
            ("border-inline", "1px solid red"),
            ("border-block-width", "1px 2px"),
            ("border-inline-start-style", "dashed"),
            ("border-block-end-color", "currentcolor"),
        ] {
            assert!(supports_declaration(property, value), "{property}:{value}");
        }
        assert!(!supports_declaration("border-inline-start-width", "1px 2px"));
        assert!(!supports_declaration("border-block-color", "red blue green"));
        assert!(!supports_declaration("border-inline-style", "solid banana"));
    }

    #[test]
    fn table_layout_parses_resets_and_reports_only_supported_values() {
        let fixed = compute_style("table", Some("table-layout:fixed"));
        assert!(fixed.table_layout_fixed);

        let reset = compute_style(
            "table",
            Some("table-layout:fixed;table-layout:auto;table-layout:banana"),
        );
        assert!(!reset.table_layout_fixed);
        assert!(supports_declaration("table-layout", "fixed"));
        assert!(supports_declaration("table-layout", "auto"));
        assert!(!supports_declaration("table-layout", "fixed-ish"));
    }

    #[test]
    fn color_filters_parse_in_order_and_ignore_invalid_declarations() {
        use crate::FilterOperation as Op;
        let style = compute_style("div", Some("filter:brightness(150%) contrast(.5) grayscale() opacity(25%) blur(2px)"));
        assert_eq!(style.filter_color_ops.as_deref(), Some(&[
            Op::Brightness(1.5), Op::Contrast(0.5), Op::Grayscale(1.0), Op::Opacity(0.25), Op::Blur(crate::Dimension::Px(2.0)),
        ][..]));
        assert!(supports_declaration("filter", "contrast(80%) brightness(2)"));
        assert!(!supports_declaration("filter", "opacity(-1)"));
        assert!(!supports_declaration("filter", "grayscale(2px)"));
        let style = compute_style("div", Some("filter:brightness(2);filter:contrast(-1)"));
        assert_eq!(style.filter_color_ops.as_deref(), Some(&[Op::Brightness(2.0)][..]));
        assert!(compute_style("div", Some("filter:brightness(2);filter:none")).filter_color_ops.is_none());
    }

    #[test]
    fn supports_reports_only_implemented_value_subsets() {
        for value in ["normal", "break-all", "keep-all", "break-word"] {
            assert!(supports_declaration("word-break", value), "{value}");
        }
        assert!(supports_declaration("filter", "blur(2px)"));
        assert!(supports_declaration("filter", "blur(0.5em) blur(1rem)"));
        assert!(supports_declaration("filter", "blur(1px)blur(2px)"));
        assert!(!supports_declaration("filter", "blur(-2px)"));
        assert!(!supports_declaration("filter", "blur(5%)"));
        for property in ["backdrop-filter", "-webkit-backdrop-filter"] {
            assert!(supports_declaration(property, "none"), "{property}");
            assert!(supports_declaration(property, "blur(2px)"), "{property}");
        }
        assert!(supports_declaration("perspective", "800px"));
        assert!(supports_declaration("contain", "paint"));
        assert!(supports_declaration("content-visibility", "auto"));
        assert!(!supports_declaration("contain", "size inline-size"));
        assert!(!supports_declaration("content-visibility", "collapse"));
        for content in [
            "none",
            "\"new\"",
            "attr(data-label)",
            "counter(item) '. '",
            "url(icon.svg)",
        ] {
            assert!(supports_declaration("content", content), "{content}");
        }
        assert!(!supports_declaration("content", "unknown-function(x)"));
        assert!(supports_declaration("content", "counter(item, chapter)"));
        assert!(!supports_declaration("content", "counter(item, initial)"));
        assert!(!supports_declaration("content", "url(icon.svg) garbage()"));
        assert!(!supports_declaration("display", "grid;"));
        assert!(!supports_declaration("color", "red !important"));
        assert!(!supports_declaration("display", "banana"));
    }

    #[test]
    fn text_shadow_parses_multiple_layers_and_none() {
        let style = compute_style("div", Some("text-shadow:2px 3px 4px rgba(255,0,0,.5), -1px 0 currentColor"));
        let shadows = style.text_shadow.unwrap();
        assert_eq!(shadows.len(), 2);
        assert_eq!(shadows[0].offset_x, crate::Dimension::Px(2.0));
        assert_eq!(shadows[0].blur, crate::Dimension::Px(4.0));
        assert_eq!(shadows[0].color.map(crate::color::CssColor::to_rgba8), Some([255, 0, 0, 128]));
        assert_eq!(shadows[1].offset_x, crate::Dimension::Px(-1.0));
        assert_eq!(shadows[1].color, None);
        assert!(compute_style("div", Some("text-shadow:none")).text_shadow.unwrap().is_empty());
        assert!(!supports_declaration("text-shadow", "1px 2px -3px red"));
    }

    #[test]
    fn supports_variable_values_at_parse_time_for_implemented_properties() {
        for (property, value) in [
            ("grid", "var(--tw)"),
            ("contain", "var(--containment)"),
            ("content-visibility", "var(--visibility)"),
            ("color", "var(--brand-color)"),
            ("width", "calc(100% - var(--gutter))"),
            ("transform", "var(--transform, garbage(1px))"),
            ("transform", "translateX(var(--offset, garbage(1px)))"),
        ] {
            assert!(supports_declaration(property, value), "{property}:{value}");
        }
        assert!(!supports_declaration("filter", "var(--effect)"));
    }

    #[test]
    fn supports_variable_values_reject_malformed_variable_syntax() {
        for value in [
            "var(color)",
            "var(--)",
            "var(--x,!)",
            "var(--x,foo;bar)",
            "var(--x,})",
            "calc(1px + var(x))",
        ] {
            assert!(!supports_declaration("grid", value), "{value}");
        }
        assert!(supports_declaration("--theme", "var(--base, red)"));
        assert!(!supports_declaration("--theme", "var(base)"));
        assert!(!supports_declaration("--", "red"));
    }

    #[test]
    fn transform_support_rejects_invalid_z_types_nonfinite_numbers_and_fake_math() {
        for value in [
            "translateZ(10px)",
            "translate3d(1px, 2px, 3rem)",
            "scale3d(1, 2, 3)",
            "rotate3d(0, 0, 1, 45deg)",
            "rotate(calc(1deg / 0))",
            "translateX(calc(10px + 5%))",
            "translateX(var(--offset))",
            "translateX(var(--offset, 10px))",
        ] {
            assert!(supports_declaration("transform", value), "{value}");
        }
        for value in [
            "translateZ(10%)",
            "translate3d(1px, 2px, 10%)",
            "scale3d(1, 2, garbage)",
            "scale3d(1, 2, NaN)",
            "scale(NaN)",
            "rotate(NaNdeg)",
            "rotate3d(NaN, 0, 1, 45deg)",
            "translateX(garbage(10px))",
            "translateX(calc(garbage))",
            "translateX(var(x))",
        ] {
            assert!(!supports_declaration("transform", value), "{value}");
        }
    }

    #[test]
    fn clip_path_polygon_supports_only_geometry_it_can_resolve() {
        assert!(supports_declaration(
            "clip-path",
            "polygon(0 0, 100% 0, 50% 90px)"
        ));
        assert!(supports_declaration(
            "-webkit-clip-path",
            "polygon(evenodd, 0 0, 10rem 0, 10rem 10vh) border-box"
        ));
        for supported in [
            "polygon(0 0, 100% 0, 50% 100%) content-box",
            "content-box polygon(0 0, 100% 0, 50% 100%)",
            "polygon(0 0, calc(100% - 1px) 0, 0 100%)",
            "circle(50%)",
        ] {
            assert!(supports_declaration("clip-path", supported), "{supported}");
        }
        for unsupported in [
            "polygon(0, 100% 0)",
            "polygon(evenodd 0 0, 100% 0)",
        ] {
            assert!(
                !supports_declaration("clip-path", unsupported),
                "@supports must not advertise unpainted clip geometry: {unsupported}"
            );
        }

        let style = compute_style(
            "div",
            Some("clip-path:polygon(evenodd, -10px 0, 100% 0, 50% 2em)"),
        );
        let polygon = style.clip_path.expect("computed polygon");
        assert_eq!(polygon.fill_rule, crate::ClipPathFillRule::Evenodd);
        assert_eq!(
            polygon.points,
            vec![
                (crate::Dimension::Px(-10.0), crate::Dimension::Px(0.0)),
                (crate::Dimension::Percent(1.0), crate::Dimension::Px(0.0)),
                (crate::Dimension::Percent(0.5), crate::Dimension::Em(2.0)),
            ]
        );
    }

    #[test]
    fn parses_display_and_size() {
        let s = compute_style("div", Some("display: flex; width: 200px; height: 50px"));
        assert_eq!(s.display, Display::Flex);
        assert_eq!(s.width, crate::Dimension::Px(200.0));
        assert_eq!(s.height, crate::Dimension::Px(50.0));

        let flow_root = compute_style("div", Some("display: flow-root"));
        assert_eq!(flow_root.display, Display::Block);
        assert!(flow_root.flow_root);

        let table = compute_style("div", Some("display:none; display:table"));
        assert_eq!(table.display, Display::Block);
        assert!(table.flow_root);
        assert!(table.is_table_box);

        let inline_table = compute_style("div", Some("display:block; display:inline-table"));
        assert_eq!(inline_table.display, Display::Inline);
        assert!(inline_table.is_inline_block);
        assert!(inline_table.flow_root);
        assert!(inline_table.is_table_box);

        let table_cell = compute_style("div", Some("display:block; display:table-cell"));
        assert_eq!(table_cell.display, Display::Flex);
        assert!(table_cell.internal_flex_container);
        assert!(table_cell.is_table_cell_box);

        let min_before = compute_style("div", Some("min-width:50px;display:table-cell"));
        let min_after = compute_style("div", Some("display:table-cell;min-width:50px"));
        assert_eq!(min_before.min_width, crate::Dimension::Px(50.0));
        assert_eq!(min_after.min_width, crate::Dimension::Px(50.0));

        let reset_table = compute_style("div", Some("display:table; display:grid"));
        assert_eq!(reset_table.display, Display::Grid);
        assert!(!reset_table.is_table_box);

        let reset_cell = compute_style("div", Some("display:table-cell; display:block"));
        assert_eq!(reset_cell.display, Display::Block);
        assert!(!reset_cell.internal_flex_container);
        assert!(!reset_cell.is_table_cell_box);
    }

    #[test]
    fn parses_multicol_count_shorthand_and_break_avoidance() {
        let shorthand = compute_style("div", Some("columns: 240px 3; break-inside: avoid-column"));
        assert_eq!(shorthand.column_count, Some(3));
        assert!(shorthand.break_inside_avoid);

        let reset = compute_style("div", Some("column-count: 4; columns: auto"));
        assert_eq!(reset.column_count, None);
    }

    #[test]
    fn animation_shorthand_parses_the_first_timing_contract() {
        let finite = compute_style(
            "div",
            Some("animation: dismiss-overlay .6s ease-out forwards"),
        );
        assert_eq!(finite.animation_name.as_deref(), Some("dismiss-overlay"));
        assert_eq!(finite.animation_timing.duration_ms, 600.0);
        assert_eq!(
            finite.animation_timing.fill_mode,
            crate::AnimationFillMode::Forwards
        );
        assert_eq!(finite.animation_timing.iteration_count, 1.0);

        let infinite = compute_style("div", Some("animation: pulse 1s linear infinite"));
        assert_eq!(infinite.animation_name.as_deref(), Some("pulse"));
        assert_eq!(infinite.animation_timing.duration_ms, 1000.0);
        assert_eq!(
            infinite.animation_timing.fill_mode,
            crate::AnimationFillMode::None
        );
        assert!(infinite.animation_timing.iteration_count.is_infinite());

        let calculated = compute_style(
            "div",
            Some(
                "animation:wave 1.2s linear infinite;\
                 animation-delay:calc(.1s * -2.5);\
                 animation-direction:alternate-reverse;\
                 animation-fill-mode:both;\
                 animation-play-state:paused",
            ),
        );
        assert_eq!(calculated.animation_timing.delay_ms, -250.0);
        assert_eq!(
            calculated.animation_timing.direction,
            crate::AnimationDirection::AlternateReverse
        );
        assert_eq!(
            calculated.animation_timing.fill_mode,
            crate::AnimationFillMode::Both
        );
        assert_eq!(
            calculated.animation_timing.play_state,
            crate::AnimationPlayState::Paused
        );
        assert_eq!(parse_animation_time_ms("calc(1s / 2 + 25ms)"), Some(525.0));
        assert_eq!(parse_animation_time_ms("1s * 2"), None);

        let reset = compute_style(
            "div",
            Some("animation:fade 2s -1s 3 reverse both paused;animation:initial"),
        );
        assert_eq!(reset.animation_name, None);
        assert_eq!(reset.animation_timing, crate::AnimationTiming::default());
    }

    #[test]
    fn display_contents_overrides_an_earlier_display_none() {
        let style = compute_style("div", Some("display:none; display:contents"));
        assert_eq!(style.display, Display::Block);
        assert!(style.display_contents);
    }

    #[test]
    fn display_css_wide_values_replace_ua_and_prior_provenance() {
        let initial = compute_style("td", Some("display:initial"));
        assert_eq!(initial.display, Display::Inline);
        assert!(!initial.internal_flex_container);
        assert!(!initial.is_inline_block);
        assert!(!initial.display_contents);

        let unset = compute_style("div", Some("display:flex;display:unset"));
        assert_eq!(unset.display, Display::Inline);
        assert!(!unset.is_inline_block);

        let inherited = compute_style("td", Some("display:contents;display:inherit"));
        assert_eq!(inherited.display, Display::Inline);
        assert!(inherited.display_inherit);
        assert!(!inherited.internal_flex_container);
        assert!(!inherited.display_contents);

        let important = compute_style("div", Some("display:block!important;display:contents"));
        assert_eq!(important.display, Display::Block);
        assert!(!important.display_contents);
    }

    #[test]
    fn authored_display_replaces_internal_flex_provenance() {
        let native_cell = compute_style("td", None);
        assert_eq!(native_cell.display, Display::Flex);
        assert!(native_cell.internal_flex_container);

        let authored_cell = compute_style("td", Some("display:flex"));
        assert_eq!(authored_cell.display, Display::Flex);
        assert!(!authored_cell.internal_flex_container);

        let invalid = compute_style("td", Some("display:bogus"));
        assert!(invalid.internal_flex_container);

        let native_image = compute_style("img", None);
        assert_eq!(native_image.display, Display::Inline);
        assert!(!native_image.is_inline_block);

        let block_image = compute_style("img", Some("display:block"));
        assert_eq!(block_image.display, Display::Block);
        assert!(!block_image.is_inline_block);
    }

    #[test]
    fn table_ua_geometry_and_border_collapse_parse() {
        let table = compute_style("table", None);
        assert_eq!(table.box_sizing, crate::BoxSizing::BorderBox);
        assert_eq!(table.border_spacing, Some((2.0, 2.0)));
        assert_eq!(table.border_collapse, Some(false));

        let cell = compute_style("td", None);
        assert_eq!(
            cell.padding,
            Edges {
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
                left: 1.0,
            }
        );
        assert_eq!(cell.vertical_align, None);

        let collapsed = compute_style(
            "table",
            Some("border-spacing:8px; border-collapse:collapse"),
        );
        assert_eq!(collapsed.border_spacing, Some((8.0, 8.0)));
        assert_eq!(collapsed.border_collapse, Some(true));
    }

    #[test]
    fn button_ua_style_is_a_centered_atomic_inline_box() {
        let button = ua_style("button");
        assert_eq!(button.display, crate::Display::Inline);
        assert!(button.is_inline_block);
        assert_eq!(button.text_align, Some(taffy::AlignItems::CENTER));
        assert_eq!(button.box_sizing, crate::BoxSizing::BorderBox);
        assert_eq!(
            button.padding,
            Edges {
                top: 1.0,
                right: 6.0,
                bottom: 1.0,
                left: 6.0,
            }
        );
    }

    #[test]
    fn image_ua_style_does_not_invent_a_responsive_size_cap() {
        let image = ua_style("img");
        assert_eq!(image.display, crate::Display::Inline);
        assert!(!image.is_inline_block);
        assert_eq!(image.max_width, crate::Dimension::Auto);

        let authored = compute_style("img", Some("max-width:100%"));
        assert_eq!(authored.max_width, crate::Dimension::Percent(1.0));
    }

    #[test]
    fn border_none_clears_native_and_per_side_widths() {
        let input = compute_style("input", Some("border:none"));
        assert_eq!(input.border, Edges::default());
        assert_eq!(
            input.border_model.specified_widths,
            crate::Sides::all(crate::border::MEDIUM_BORDER_WIDTH)
        );

        let side = compute_style("div", Some("border:3px solid red;border-left:none"));
        assert_eq!(side.border.top, 3.0);
        assert_eq!(side.border.right, 3.0);
        assert_eq!(side.border.bottom, 3.0);
        assert_eq!(side.border.left, 0.0);
    }

    #[test]
    fn border_radius_expands_ellipses_and_scales_overlaps() {
        let percentage = compute_style("div", Some("border-radius:50%"));
        assert_eq!(
            percentage.border_model.radii.resolve(80.0, 40.0).top_left,
            (40.0, 20.0)
        );

        let elliptical = compute_style(
            "div",
            Some("border-radius:80px 60px 40px 20px/50px 40px 30px 10px"),
        );
        let resolved = elliptical.border_model.radii.resolve(100.0, 50.0);
        assert!((resolved.top_left.0 - 80.0 * 5.0 / 7.0).abs() < 0.001);
        assert!((resolved.bottom_right.1 - 30.0 * 5.0 / 7.0).abs() < 0.001);

        let reset = compute_style("div", Some("border-radius:50%;border-radius:revert"));
        assert!(reset.border_model.radii.is_zero());
    }

    #[test]
    fn invalid_border_declarations_retain_the_previous_cascade_value() {
        let style = compute_style(
            "div",
            Some(
                "border:4px dashed red;\
                 border-width:10%;border-style:solid nonsense;\
                 border-color:red green blue purple orange;\
                 border-radius:12px;border-radius:10px/",
            ),
        );
        assert_eq!(
            style.border,
            Edges {
                top: 4.0,
                right: 4.0,
                bottom: 4.0,
                left: 4.0
            }
        );
        assert_eq!(
            style.border_model.styles,
            crate::Sides::all(crate::BorderStyle::Dashed)
        );
        assert_eq!(
            style.border_model.colors.map(|ink| ink.map(crate::color::CssColor::to_rgba8)),
            crate::Sides::all(Some([255, 0, 0, 255]))
        );
        assert_eq!(
            style.border_model.radii.top_left.x,
            crate::RadiusValue::pixels(12.0)
        );
        assert!(!supports_declaration("border-width", "10%"));
        assert!(!supports_declaration("border-width", "4"));
    }

    #[test]
    fn border_and_outline_shorthands_reset_omitted_longhands() {
        let style = compute_style(
            "div",
            Some(
                "border:10px dashed red;border:solid;\
                 outline:8px dotted blue;outline:green",
            ),
        );
        assert_eq!(
            style.border,
            Edges {
                top: 3.0,
                right: 3.0,
                bottom: 3.0,
                left: 3.0
            }
        );
        assert_eq!(
            style.border_model.styles,
            crate::Sides::all(crate::BorderStyle::Solid)
        );
        assert_eq!(style.border_model.colors, crate::Sides::all(None));
        assert_eq!(style.outline.specified_width, 3.0);
        assert_eq!(style.outline.style, crate::BorderStyle::None);
        assert_eq!(style.outline.color.map(crate::color::CssColor::to_rgba8), Some([0, 128, 0, 255]));
    }

    #[test]
    fn item_self_alignment_parses_and_resets() {
        let aligned = compute_style("div", Some("align-self:safe center;justify-self:flex-end"));
        assert_eq!(aligned.align_self, Some(taffy::AlignSelf::SAFE_CENTER));
        assert_eq!(aligned.justify_self, Some(taffy::JustifySelf::FLEX_END));

        let reset = compute_style(
            "div",
            Some("align-self:center;align-self:auto;justify-self:end;justify-self:auto"),
        );
        assert_eq!(reset.align_self, None);
        assert_eq!(reset.justify_self, None);

        let normal = compute_style("div", Some("align-self:normal;justify-self:normal"));
        assert_eq!(normal.align_self, Some(taffy::AlignSelf::NORMAL));
        assert_eq!(normal.justify_self, Some(taffy::JustifySelf::NORMAL));

        let shorthand = compute_style("div", Some("place-self:safe center flex-end"));
        assert_eq!(shorthand.align_self, Some(taffy::AlignSelf::SAFE_CENTER));
        assert_eq!(shorthand.justify_self, Some(taffy::JustifySelf::FLEX_END));

        let parent = compute_style(
            "div",
            Some("align-items:start;justify-items:safe end;place-items:end center"),
        );
        assert_eq!(parent.align_items, Some(taffy::AlignItems::END));
        assert_eq!(parent.justify_items, Some(taffy::JustifyItems::CENTER));

        let content = compute_style(
            "div",
            Some("align-content:space-between;place-content:safe center end"),
        );
        assert_eq!(
            content.align_content,
            Some(taffy::AlignContent::SAFE_CENTER)
        );
        assert_eq!(content.justify_content, Some(taffy::JustifyContent::END));
    }

    #[test]
    fn font_shorthand_expands_layout_fields_and_resets_omissions() {
        let s = compute_style(
            "div",
            Some(
                "font-style:italic;font-weight:bold;line-height:2;\
                 font:normal small-caps 500 64px/60px \"Google Sans\", sans-serif",
            ),
        );
        assert_eq!(s.font_size, Some(64.0));
        assert_eq!(s.line_height, Some(crate::LineHeight::Px(60.0)));
        assert_eq!(s.font_weight.as_deref(), Some("500"));
        assert_eq!(s.font_style_italic, Some(false));
        assert_eq!(
            s.font_family.as_deref(),
            Some("\"Google Sans\", sans-serif")
        );

        let reset = compute_style(
            "div",
            Some("font-style:italic;font-weight:bold;line-height:2;font:20px Arial"),
        );
        assert_eq!(reset.font_size, Some(20.0));
        assert_eq!(reset.line_height, Some(crate::LineHeight::Normal));
        assert_eq!(reset.font_weight.as_deref(), Some("400"));
        assert_eq!(reset.font_style_italic, Some(false));
    }

    #[test]
    fn font_weight_preserves_numeric_values_and_resolves_relative_keywords() {
        let medium = compute_style("div", Some("font-weight:500"));
        assert_eq!(medium.font_weight.as_deref(), Some("500"));
        let semibold = compute_style("div", Some("font-weight:600"));
        assert_eq!(semibold.font_weight.as_deref(), Some("600"));
        let normal = compute_style("strong", Some("font-weight:normal"));
        assert_eq!(normal.font_weight.as_deref(), Some("400"));

        assert_eq!(computed_font_weight(Some("bolder"), 99), 400);
        assert_eq!(computed_font_weight(Some("bolder"), 349), 400);
        assert_eq!(computed_font_weight(Some("bolder"), 350), 700);
        assert_eq!(computed_font_weight(Some("bolder"), 550), 900);
        assert_eq!(computed_font_weight(Some("bolder"), 900), 900);
        assert_eq!(computed_font_weight(Some("lighter"), 99), 99);
        assert_eq!(computed_font_weight(Some("lighter"), 100), 100);
        assert_eq!(computed_font_weight(Some("lighter"), 350), 100);
        assert_eq!(computed_font_weight(Some("lighter"), 550), 400);
        assert_eq!(computed_font_weight(Some("lighter"), 750), 700);
        assert_eq!(computed_font_weight(Some("lighter"), 900), 700);
    }

    #[test]
    fn font_weight_css_wide_keywords_override_heading_ua_weight() {
        let inherited = compute_style("h1", Some("font-weight:inherit"));
        assert_eq!(inherited.font_weight.as_deref(), Some("inherit"));
        assert_eq!(
            computed_font_weight(inherited.font_weight.as_deref(), 500),
            500
        );

        let unset = compute_style("h1", Some("font-weight:unset"));
        assert_eq!(unset.font_weight.as_deref(), Some("inherit"));
        assert_eq!(computed_font_weight(unset.font_weight.as_deref(), 500), 500);

        let initial = compute_style("h1", Some("font-weight:initial"));
        assert_eq!(initial.font_weight.as_deref(), Some("400"));
        assert_eq!(
            computed_font_weight(initial.font_weight.as_deref(), 500),
            400
        );
    }

    #[test]
    fn variable_font_properties_parse_canonically_and_atomically() {
        let style = compute_style(
            "span",
            Some(
                r#"font-optical-sizing:none;
                   font-variation-settings:"wght" 500, "\6f psz" 14, "wght" 650"#,
            ),
        );
        assert_eq!(
            style.font_optical_sizing,
            Some(crate::FontOpticalSizing::None)
        );
        assert_eq!(
            style.font_variation_settings.as_deref(),
            Some(
                [
                    crate::FontVariationSetting {
                        tag: *b"opsz",
                        value: 14.0,
                    },
                    crate::FontVariationSetting {
                        tag: *b"wght",
                        value: 650.0,
                    },
                ]
                .as_slice()
            )
        );

        let case_sensitive = compute_style(
            "span",
            Some(r#"font-variation-settings:"wght" 400, "WGHT" 700"#),
        );
        assert_eq!(
            case_sensitive.font_variation_settings.as_deref(),
            Some(
                [
                    crate::FontVariationSetting {
                        tag: *b"WGHT",
                        value: 700.0,
                    },
                    crate::FontVariationSetting {
                        tag: *b"wght",
                        value: 400.0,
                    },
                ]
                .as_slice()
            )
        );

        for malformed in [
            r#""abc" 1"#,
            r#"wght 1"#,
            r#""wght" 1,"#,
            r#""wght" calc(1px)"#,
            r#""wght" 1e999"#,
            r#""wégt" 1"#,
        ] {
            let css =
                format!(r#"font-variation-settings:"opsz" 20;font-variation-settings:{malformed}"#);
            let unchanged = compute_style("span", Some(&css));
            assert_eq!(
                unchanged.font_variation_settings.as_deref(),
                Some(
                    [crate::FontVariationSetting {
                        tag: *b"opsz",
                        value: 20.0,
                    }]
                    .as_slice()
                ),
                "invalid declaration was not atomic: {malformed}"
            );
        }
    }

    #[test]
    fn variable_font_css_wide_values_and_font_shorthand_obey_cascade() {
        let inherited = compute_style(
            "span",
            Some(
                r#"font-optical-sizing:none;font-optical-sizing:unset;
                   font-variation-settings:"wght" 700;font-variation-settings:inherit"#,
            ),
        );
        assert_eq!(inherited.font_optical_sizing, None);
        assert_eq!(inherited.font_variation_settings, None);

        let reset = compute_style(
            "span",
            Some(
                r#"font-optical-sizing:none;font-optical-sizing:initial;
                   font-variation-settings:"wght" 700;font-variation-settings:normal"#,
            ),
        );
        assert_eq!(
            reset.font_optical_sizing,
            Some(crate::FontOpticalSizing::Auto)
        );
        assert_eq!(reset.font_variation_settings, Some(Vec::new()));

        let reverted = compute_style(
            "span",
            Some(
                r#"font-optical-sizing:none;font-optical-sizing:revert;
                   font-variation-settings:"wght" 700;font-variation-settings:revert-layer"#,
            ),
        );
        assert_eq!(reverted.font_optical_sizing, None);
        assert_eq!(reverted.font_variation_settings, None);

        let shorthand = compute_style(
            "span",
            Some(
                r#"font-optical-sizing:none;font-variation-settings:"opsz" 22;
                   font:italic 500 20px/1.2 Inter"#,
            ),
        );
        assert_eq!(
            shorthand.font_optical_sizing,
            Some(crate::FontOpticalSizing::Auto)
        );
        assert_eq!(shorthand.font_variation_settings, Some(Vec::new()));

        assert!(supports_declaration("font-optical-sizing", "auto"));
        assert!(!supports_declaration("font-optical-sizing", "enabled"));
        assert!(supports_declaration(
            "font-variation-settings",
            r#""opsz" 18, "wght" 500"#
        ));
        assert!(supports_declaration(
            "font-variation-settings",
            r#""opsz" calc(18)"#
        ));

        let calculated = compute_style(
            "span",
            Some(r#"font-variation-settings:"opsz" calc(10 * 2), "wght" max(400, 500)"#),
        );
        assert_eq!(
            calculated.font_variation_settings.as_deref(),
            Some(
                [
                    crate::FontVariationSetting {
                        tag: *b"opsz",
                        value: 20.0,
                    },
                    crate::FontVariationSetting {
                        tag: *b"wght",
                        value: 500.0,
                    },
                ]
                .as_slice()
            )
        );
        assert!(!supports_declaration(
            "font-variation-settings",
            r#""opsz" calc(18px)"#
        ));
    }

    #[test]
    fn letter_spacing_preserves_units_resets_and_invalid_cascade_values() {
        let relative = compute_style("span", Some("letter-spacing:-.05em"));
        assert_eq!(
            relative.letter_spacing_raw,
            Some(crate::Dimension::Em(-0.05))
        );
        assert_eq!(relative.letter_spacing_non_normal, Some(true));

        let reset = compute_style("span", Some("letter-spacing:4px;letter-spacing:normal"));
        assert_eq!(reset.letter_spacing, Some(0.0));
        assert_eq!(reset.letter_spacing_non_normal, Some(false));

        let invalid = compute_style(
            "span",
            Some("letter-spacing:3px;letter-spacing:calc(10% + 1deg)"),
        );
        assert_eq!(invalid.letter_spacing, Some(3.0));
        assert_eq!(invalid.letter_spacing_non_normal, Some(true));

        let inherited = compute_style("span", Some("letter-spacing:unset"));
        assert_eq!(inherited.letter_spacing, None);
        assert_eq!(inherited.letter_spacing_non_normal, None);
    }

    #[test]
    fn text_indent_preserves_lengths_percentages_and_inherited_resets() {
        let relative = compute_style("p", Some("text-indent:2em"));
        assert_eq!(relative.text_indent, Some(crate::Dimension::Em(2.0)));

        let percentage = compute_style("p", Some("text-indent:25%"));
        assert_eq!(
            percentage.text_indent,
            Some(crate::Dimension::Percent(0.25))
        );

        let inherited = compute_style("p", Some("text-indent:18px;text-indent:unset"));
        assert_eq!(inherited.text_indent, None);
        let initial = compute_style("p", Some("text-indent:18px;text-indent:initial"));
        assert_eq!(initial.text_indent, Some(crate::Dimension::Px(0.0)));

        let invalid = compute_style("p", Some("text-indent:18px;text-indent:10px hanging"));
        assert_eq!(invalid.text_indent, Some(crate::Dimension::Px(18.0)));
        assert!(supports_declaration("text-indent", "-9999px"));
        assert!(supports_declaration("text-indent", "25%"));
        assert!(!supports_declaration("text-indent", "10px hanging"));
    }

    #[test]
    fn truncation_properties_parse_strictly_and_share_support_truth() {
        assert!(supports_declaration("text-overflow", "clip"));
        assert!(supports_declaration("text-overflow", "ellipsis"));
        assert!(!supports_declaration("text-overflow", "clip ellipsis"));
        assert!(!supports_declaration("text-overflow", "fade"));

        for value in ["1", "2", "4294967295", "999999999999999999999", "none"] {
            assert!(supports_declaration("-webkit-line-clamp", value), "{value}");
        }
        for value in ["0", "-1", "1.5", "2px", ""] {
            assert!(
                !supports_declaration("-webkit-line-clamp", value),
                "{value}"
            );
        }
        for value in ["horizontal", "vertical", "inline-axis", "block-axis"] {
            assert!(supports_declaration("-webkit-box-orient", value), "{value}");
        }
        assert!(supports_declaration("display", "-webkit-box"));
        assert!(supports_declaration("display", "-webkit-inline-box"));

        let invalid = compute_style(
            "div",
            Some("text-overflow:ellipsis;text-overflow:fade;-webkit-line-clamp:2;-webkit-line-clamp:0"),
        );
        assert_eq!(invalid.text_overflow, crate::TextOverflow::Ellipsis);
        assert_eq!(invalid.webkit_line_clamp, Some(2));

        let saturated = compute_style("div", Some("-webkit-line-clamp:999999999999999999999"));
        assert_eq!(saturated.webkit_line_clamp, Some(i32::MAX as u32));
    }

    #[test]
    fn webkit_clamp_display_adjustment_is_declaration_order_independent() {
        for css in [
            "display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2",
            "-webkit-line-clamp:2;display:-webkit-box;-webkit-box-orient:block-axis",
            "-webkit-box-orient:vertical;-webkit-line-clamp:2;display:-webkit-box",
        ] {
            let style = compute_style("div", Some(css));
            assert_eq!(style.display, crate::Display::Block, "{css}");
            assert!(style.flow_root, "{css}");
            assert!(!style.is_inline_block, "{css}");
        }

        let inline = compute_style(
            "span",
            Some("display:-webkit-inline-box;-webkit-box-orient:vertical;-webkit-line-clamp:2"),
        );
        assert_eq!(inline.display, crate::Display::Block);
        assert!(inline.flow_root);
        assert!(inline.is_inline_block);

        let horizontal = compute_style(
            "div",
            Some("display:-webkit-box;-webkit-box-orient:horizontal;-webkit-line-clamp:2"),
        );
        assert_eq!(horizontal.display, crate::Display::Flex);
        assert!(!horizontal.flow_root);

        let cleared = compute_style(
            "div",
            Some("display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;-webkit-line-clamp:none"),
        );
        assert_eq!(cleared.display, crate::Display::Flex);
        assert!(!cleared.flow_root);
    }

    #[test]
    fn text_break_longhands_parse_alias_and_css_wide_values() {
        let values = compute_style(
            "div",
            Some(
                "overflow-wrap:break-word;\
                 word-wrap:anywhere;\
                 word-break:break-all",
            ),
        );
        assert_eq!(values.overflow_wrap, Some(crate::OverflowWrap::Anywhere));
        assert_eq!(values.word_break, Some(crate::WordBreak::BreakAll));

        let legacy = compute_style("div", Some("word-break:break-word"));
        assert_eq!(legacy.word_break, Some(crate::WordBreak::BreakWord));

        for keyword in ["inherit", "unset", "revert", "revert-layer"] {
            let style = compute_style(
                "div",
                Some(&format!(
                    "overflow-wrap:anywhere;overflow-wrap:{keyword};\
                     word-break:break-all;word-break:{keyword}"
                )),
            );
            assert_eq!(style.overflow_wrap, None, "{keyword}");
            assert_eq!(style.word_break, None, "{keyword}");
        }
        let initial = compute_style(
            "div",
            Some(
                "overflow-wrap:anywhere;overflow-wrap:initial;\
                 word-break:break-all;word-break:initial",
            ),
        );
        assert_eq!(initial.overflow_wrap, Some(crate::OverflowWrap::Normal));
        assert_eq!(initial.word_break, Some(crate::WordBreak::Normal));

        for property in ["overflow-wrap", "word-wrap"] {
            assert!(supports_declaration(property, "normal"));
            assert!(supports_declaration(property, "break-word"));
            assert!(supports_declaration(property, "anywhere"));
            assert!(!supports_declaration(property, "break-all"));
        }
        for value in ["normal", "break-all", "keep-all", "break-word"] {
            assert!(supports_declaration("word-break", value), "{value}");
        }
        assert!(!supports_declaration("word-break", "anywhere"));
    }

    #[test]
    fn nonzero_unitless_font_size_is_invalid() {
        let inherited = compute_style("div", Some("font-size:14px;font-size:.813"));
        assert_eq!(inherited.font_size, Some(14.0));

        let zero = compute_style("div", Some("font-size:0"));
        assert_eq!(zero.font_size, Some(0.0));
    }

    #[test]
    fn containing_block_property_triggers_are_independent() {
        let s = compute_style("div", Some("transform:rotate(0deg);filter:none"));
        assert!(s.establishes_positioning_containing_block());

        let s = compute_style("div", Some("filter:blur(0);transform:none"));
        assert!(s.establishes_positioning_containing_block());

        let s = compute_style(
            "div",
            Some("contain:layout;content-visibility:visible;filter:none"),
        );
        assert!(s.establishes_positioning_containing_block());

        let s = compute_style(
            "div",
            Some("contain:none;content-visibility:visible;filter:none;perspective:none"),
        );
        assert!(!s.establishes_positioning_containing_block());
    }

    #[test]
    fn container_properties_and_shorthand_preserve_values() {
        let defaults = compute_style("div", None);
        assert_eq!(defaults.container_type, crate::ContainerType::Normal);
        assert!(defaults.container_names.is_empty());

        let longhands = compute_style(
            "div",
            Some("container-name:main sidebar;container-type:inline-size"),
        );
        assert_eq!(longhands.container_type, crate::ContainerType::InlineSize);
        assert_eq!(longhands.container_names, ["main", "sidebar"]);

        let shorthand = compute_style(
            "div",
            Some("container-name:old;container-type:size;container:main/inline-size"),
        );
        assert_eq!(shorthand.container_type, crate::ContainerType::InlineSize);
        assert_eq!(shorthand.container_names, ["main"]);
        let name_only = compute_style("div", Some("container-type:size;container:card"));
        assert_eq!(name_only.container_type, crate::ContainerType::Normal);

        let inherited = compute_style("div", Some("container:outer/size;container:inherit"));
        assert!(inherited.container_type_inherit);
        assert!(inherited.container_names_inherit);
        let reset = compute_style(
            "div",
            Some("container:outer/size;container:inherit;container:none"),
        );
        assert!(!reset.container_type_inherit);
        assert!(!reset.container_names_inherit);
    }

    #[test]
    fn container_supports_validation_is_typed_and_shorthand_atomic() {
        let style = compute_style(
            "div",
            Some("container:main/inline-size;container:broken/unknown;container-name:also not"),
        );
        assert_eq!(style.container_type, crate::ContainerType::InlineSize);
        assert_eq!(style.container_names, ["main"]);
        assert!(!style.establishes_positioning_containing_block());
        assert!(supports_declaration("container-type", "inline-size"));
        assert!(!supports_declaration("container-type", "inline"));
        assert!(supports_declaration("container-name", "main sidebar"));
        assert!(!supports_declaration("container-name", "main not"));
        assert!(supports_declaration("container", "main/inline-size"));
        assert!(!supports_declaration("container", "main/unknown"));
    }

    #[test]
    fn margin_shorthand_expands() {
        let s = compute_style("div", Some("margin: 10px 20px"));
        assert_eq!(
            s.margin,
            Edges {
                top: 10.0,
                right: 20.0,
                bottom: 10.0,
                left: 20.0
            }
        );
    }

    #[test]
    fn border_width_accepts_css_math_tokens() {
        let style = compute_style(
            "button",
            Some(
                "border-style:solid;\
                 border-width:calc(1 * 1px);\
                 border-color:rgba(208,217,251,.4)",
            ),
        );
        assert_eq!(
            style.border,
            Edges {
                top: 1.0,
                right: 1.0,
                bottom: 1.0,
                left: 1.0,
            }
        );
        assert_eq!(
            style.border_model.colors.map(|ink| ink.map(crate::color::CssColor::to_rgba8)),
            crate::Sides::all(Some([208, 217, 251, 102]))
        );

        let asymmetric = compute_style(
            "div",
            Some("border-style:solid;border-width:calc(1px * 2) 3px calc(2px + 2px) 5px"),
        );
        assert_eq!(
            asymmetric.border,
            Edges {
                top: 2.0,
                right: 3.0,
                bottom: 4.0,
                left: 5.0,
            }
        );
    }

    #[test]
    fn longhand_overrides_shorthand() {
        let s = compute_style("div", Some("padding: 5px; padding-left: 30px"));
        assert_eq!(s.padding.top, 5.0);
        assert_eq!(s.padding.left, 30.0);
    }

    #[test]
    fn percentage_padding_recorded_not_pixelized() {
        // A percentage padding must be deferred (recorded as a 0..1 fraction),
        // not eagerly converted to a bogus px value: it resolves against the
        // containing block width later, in the top-down pass.
        let s = compute_style("div", Some("padding-top: 56.25%"));
        assert_eq!(s.padding_percent[0], Some(0.5625));
        assert_eq!(s.padding.top, 0.0);

        // The shorthand splits per side, so a mix of length and percent lands
        // in the right buckets.
        let s = compute_style("div", Some("padding: 10px 25%"));
        assert_eq!(s.padding.top, 10.0);
        assert_eq!(s.padding_percent[0], None);
        assert_eq!(s.padding_percent[1], Some(0.25));
    }

    #[test]
    fn percentage_margin_recorded() {
        let s = compute_style("div", Some("margin-left: 10%"));
        assert_eq!(s.margin_percent[3], Some(0.1));
        assert!(!s.margin_auto[3]);
    }

    #[test]
    fn relative_box_edges_remain_unresolved() {
        let s = compute_style(
            "div",
            Some("font-size:20px;margin:15vh auto 2em 10vw;padding:1rem 2vmin"),
        );
        assert_eq!(s.margin_relative[0], Some(crate::Dimension::Vh(15.0)));
        assert!(s.margin_auto[1]);
        assert_eq!(s.margin_relative[2], Some(crate::Dimension::Em(2.0)));
        assert_eq!(s.margin_relative[3], Some(crate::Dimension::Vw(10.0)));
        assert_eq!(s.padding_relative[0], Some(crate::Dimension::Rem(1.0)));
        assert_eq!(s.padding_relative[1], Some(crate::Dimension::Vmin(2.0)));
    }

    #[test]
    fn logical_insets_map_to_ltr_physical_edges() {
        let style = compute_style(
            "div",
            Some(
                "inset-inline:10px 20%;\
                 inset-block:1rem calc(100vh - 2px);\
                 inset-inline-start:3px",
            ),
        );

        assert_eq!(style.inset[3], Some(crate::Dimension::Px(3.0)));
        assert_eq!(style.inset[1], Some(crate::Dimension::Percent(0.2)));
        assert_eq!(style.inset[0], Some(crate::Dimension::Rem(1.0)));
        assert!(style.inset[2].is_none());
        assert_eq!(
            style.inset_expressions[2].as_deref(),
            Some("calc(100vh - 2px)")
        );
        assert!(supports_declaration("inset-inline", "0"));
        assert!(supports_declaration("inset-block-end", "2rem"));
    }

    #[test]
    fn logical_sizes_share_horizontal_physical_size_state() {
        let logical_last = compute_style(
            "div",
            Some(
                "width:11px;inline-size:12px;\
                 height:21px;block-size:22px;\
                 min-width:31px;min-inline-size:32px;\
                 min-height:41px;min-block-size:42px;\
                 max-width:51px;max-inline-size:52px;\
                 max-height:61px;max-block-size:62px",
            ),
        );
        assert_eq!(logical_last.width, crate::Dimension::Px(12.0));
        assert_eq!(logical_last.height, crate::Dimension::Px(22.0));
        assert_eq!(logical_last.min_width, crate::Dimension::Px(32.0));
        assert_eq!(logical_last.min_height, crate::Dimension::Px(42.0));
        assert_eq!(logical_last.max_width, crate::Dimension::Px(52.0));
        assert_eq!(logical_last.max_height, crate::Dimension::Px(62.0));

        let physical_last = compute_style(
            "div",
            Some("inline-size:70px;width:71px;block-size:80px;height:81px"),
        );
        assert_eq!(physical_last.width, crate::Dimension::Px(71.0));
        assert_eq!(physical_last.height, crate::Dimension::Px(81.0));

        let deferred = compute_style(
            "div",
            Some(
                "inline-size:calc(50vw - 10px);\
                 block-size:20vh;\
                 min-inline-size:2rem;\
                 max-block-size:calc(100vh - 5px)",
            ),
        );
        assert_eq!(
            deferred.size_expressions[0].as_deref(),
            Some("calc(50vw - 10px)")
        );
        assert_eq!(deferred.height, crate::Dimension::Vh(20.0));
        assert_eq!(deferred.min_width, crate::Dimension::Rem(2.0));
        assert_eq!(
            deferred.size_expressions[5].as_deref(),
            Some("calc(100vh - 5px)")
        );

        for name in [
            "inline-size",
            "block-size",
            "min-inline-size",
            "min-block-size",
            "max-inline-size",
            "max-block-size",
        ] {
            assert!(supports_declaration(name, "10px"), "{name}");
        }
        assert!(supports_declaration("inline-size", "fit-content"));
        assert!(!supports_declaration("inline-size", "definitely-invalid"));
    }

    #[test]
    fn counter_properties_parse_ordered_name_integer_pairs() {
        let style = compute_style(
            "div",
            Some(
                "counter-reset:chapter 2 line;\
                 counter-increment:chapter line 3;\
                 counter-set:folio 9",
            ),
        );
        let pairs = |pairs: &[crate::CounterDirective]| {
            pairs
                .iter()
                .map(|pair| (pair.name.clone(), pair.value))
                .collect::<Vec<_>>()
        };

        assert_eq!(
            pairs(&style.counter_reset),
            [("chapter".to_string(), 2), ("line".to_string(), 0)]
        );
        assert_eq!(
            pairs(&style.counter_increment),
            [("chapter".to_string(), 1), ("line".to_string(), 3)]
        );
        assert_eq!(pairs(&style.counter_set), [("folio".to_string(), 9)]);
        assert!(supports_declaration("counter-reset", "line"));
        assert!(supports_declaration("counter-increment", "line 2"));

        let cleared = compute_style("div", Some("counter-reset:line 4;counter-reset:none"));
        assert!(cleared.counter_reset.is_empty());
    }

    #[test]
    fn responsive_grid_repetitions_and_shorthand_remain_typed() {
        let auto = compute_style(
            "div",
            Some("display:grid;grid-template-columns:repeat(auto-fit,minmax(200px,1fr))"),
        );
        assert!(matches!(
            auto.grid_template_columns.as_slice(),
            [taffy::GridTemplateComponent::Repeat(
                taffy::GridTemplateRepetition {
                    count: taffy::RepetitionCount::AutoFit,
                    ..
                }
            )]
        ));

        let shorthand = compute_style("div", Some("display:grid;grid:auto-flow/repeat(3,1fr)"));
        assert_eq!(shorthand.grid_auto_flow, Some(taffy::GridAutoFlow::Row));
        assert_eq!(shorthand.grid_template_columns.len(), 3);
    }

    #[test]
    fn grid_track_tokens_preserve_escaped_brackets_in_line_names() {
        assert_eq!(tokenize_tracks(r"[a\]b] 10px [c]"), [r"[a\]b]", "10px", "[c]"]);
        assert_eq!(tokenize_tracks(r"[a\\]10px[c]"), [r"[a\\]", "10px", "[c]"]);
        assert_eq!(tokenize_tracks("[a]repeat(2,[b]10px[c])[d]"),
            ["[a]", "repeat(2,[b]10px[c])", "[d]"]);
    }

    #[test]
    fn grid_track_math_is_deferred_to_the_used_axis_basis() {
        let style = compute_style(
            "div",
            Some(
                "grid-template-columns:\
                 minmax(0,calc((100% - 84rem)/2)) 1fr \
                 minmax(0,max(10px,min(calc(25% - 5px),clamp(20px,10%,200px))))",
            ),
        );
        let owners = &style.grid_calc_expressions[0];
        assert_eq!(owners.len(), 2);

        set_grid_calc_context(&style, 16.0, 16.0, 14.4, 10.0);
        let first = std::sync::Arc::as_ptr(&owners[0]).cast();
        assert!((resolve_grid_calc(first, 1440.0) - 48.0).abs() < 0.01);
        let nested = std::sync::Arc::as_ptr(&owners[1]).cast();
        assert!((resolve_grid_calc(nested, 1000.0) - 100.0).abs() < 0.01);
    }

    #[test]
    fn winning_grid_track_declaration_releases_overridden_calc_owners() {
        let style = compute_style(
            "div",
            Some(
                "grid-template-columns:calc(50% - 10px);\
                 grid-template-rows:calc(25% - 5px);\
                 grid-template-columns:1fr",
            ),
        );
        assert!(style.grid_calc_expressions[0].is_empty());
        // A non-minmax breadth supplies both the minimum and maximum sizing
        // function, each with its own stable opaque handle.
        assert_eq!(style.grid_calc_expressions[1].len(), 2);
    }

    #[test]
    fn inherited_grid_calc_preserves_parent_em_context() {
        let parent = compute_style("div", Some("grid-auto-columns:calc(1em + 10%)"));
        set_grid_calc_context(&parent, 20.0, 16.0, 10.0, 10.0);

        let mut child = compute_style("div", Some("grid-auto-columns:inherit"));
        child.grid_auto_columns = parent.grid_auto_columns.clone();
        child.grid_calc_expressions[2] = parent.grid_calc_expressions[2].clone();
        set_grid_calc_context(&child, 40.0, 16.0, 10.0, 10.0);

        let handle = std::sync::Arc::as_ptr(&child.grid_calc_expressions[2][0]).cast();
        assert!((resolve_grid_calc(handle, 100.0) - 30.0).abs() < 0.01);
    }

    #[test]
    fn implicit_grid_track_lists_parse_and_css_wide_values_reset_them() {
        let tracks = compute_style(
            "div",
            Some(
                "grid-auto-columns:50px minmax(20px,1fr);\
                 grid-auto-rows:min-content 25%;",
            ),
        );
        assert_eq!(tracks.grid_auto_columns.len(), 2);
        assert_eq!(tracks.grid_auto_rows.len(), 2);
        assert!(supports_declaration(
            "grid-auto-columns",
            "50px minmax(20px,1fr)"
        ));
        assert!(supports_declaration("grid-auto-rows", "min-content 25%"));
        assert!(!supports_declaration("grid-auto-columns", "repeat(2,50px)"));

        for keyword in ["auto", "initial", "unset", "revert", "revert-layer"] {
            let reset = compute_style(
                "div",
                Some(&format!(
                    "grid-auto-columns:50px;grid-auto-columns:{keyword};\
                     grid-auto-rows:60px;grid-auto-rows:{keyword}"
                )),
            );
            assert!(
                reset.grid_auto_columns.is_empty() && reset.grid_auto_rows.is_empty(),
                "{keyword} must restore the initial automatic implicit track"
            );
            assert!(!reset.grid_auto_columns_inherit);
            assert!(!reset.grid_auto_rows_inherit);
        }

        let inherited = compute_style(
            "div",
            Some("grid-auto-columns:inherit;grid-auto-rows:inherit"),
        );
        assert!(inherited.grid_auto_columns_inherit);
        assert!(inherited.grid_auto_rows_inherit);
    }

    #[test]
    fn grid_placement_longhands_preserve_the_opposite_side() {
        let style = compute_style(
            "div",
            Some(
                "grid-column-start:2;grid-column-end:span 4;\
                 grid-row-start:3;grid-row-end:5",
            ),
        );
        assert_eq!(
            style.grid_column,
            Some(taffy::Line {
                start: taffy::style_helpers::line(2),
                end: taffy::style_helpers::span(4),
            })
        );
        assert_eq!(
            style.grid_row,
            Some(taffy::Line {
                start: taffy::style_helpers::line(3),
                end: taffy::style_helpers::line(5),
            })
        );
    }

    #[test]
    fn grid_placement_shorthand_keeps_auto_span_out_of_named_line_resolution() {
        let style = compute_style("div", Some("grid-column:auto / span 4"));
        assert_eq!(
            style.grid_column,
            Some(taffy::Line {
                start: taffy::GridPlacement::Auto,
                end: taffy::style_helpers::span(4),
            })
        );
        assert_eq!(style.grid_column_raw, None);

        let named = compute_style("div", Some("grid-column:content-start / content-end"));
        assert_eq!(
            named.grid_column_raw.as_deref(),
            Some("content-start / content-end")
        );
        assert_eq!(
            named.grid_column,
            Some(taffy::Line {
                start: taffy::GridPlacement::NamedLine("content-start".into(), 0),
                end: taffy::GridPlacement::NamedLine("content-end".into(), 0),
            })
        );

        let reset = compute_style("div", Some("grid-column:2 / span 4;grid-column:initial"));
        assert_eq!(
            reset.grid_column,
            Some(taffy::Line {
                start: taffy::GridPlacement::Auto,
                end: taffy::GridPlacement::Auto,
            })
        );
        assert_eq!(reset.grid_column_raw, None);
    }

    #[test]
    fn grid_area_expands_slash_placements_and_named_area_defaults() {
        let overlay = compute_style("div", Some("grid-area:1 / 2 / 3 / 4"));
        assert_eq!(
            overlay.grid_row,
            Some(taffy::Line {
                start: taffy::style_helpers::line(1),
                end: taffy::style_helpers::line(3),
            })
        );
        assert_eq!(
            overlay.grid_column,
            Some(taffy::Line {
                start: taffy::style_helpers::line(2),
                end: taffy::style_helpers::line(4),
            })
        );
        assert_eq!(overlay.grid_area_name, None);

        let named = compute_style("div", Some("grid-area:hero"));
        assert_eq!(named.grid_area_name.as_deref(), Some("hero"));
        assert_eq!(named.grid_row_raw.as_deref(), Some("hero / hero"));
        assert_eq!(named.grid_column_raw.as_deref(), Some("hero / hero"));

        let reset = compute_style("div", Some("grid-area:hero;grid-area:initial"));
        assert_eq!(reset.grid_area_name, None);
        assert_eq!(
            reset.grid_row,
            Some(taffy::Line {
                start: taffy::GridPlacement::Auto,
                end: taffy::GridPlacement::Auto,
            })
        );
        assert_eq!(
            reset.grid_column,
            Some(taffy::Line {
                start: taffy::GridPlacement::Auto,
                end: taffy::GridPlacement::Auto,
            })
        );

        for (value, serialized) in [("2 foo", "2 foo"), ("foo 2", "2 foo")] {
            let line = compute_style("div", Some(&format!("grid-area:{value}")));
            let expected_row = format!("{serialized} / auto");
            assert_eq!(
                line.grid_area_name, None,
                "{value} is a grid line, not an ident-only named area"
            );
            assert_eq!(line.grid_row_raw.as_deref(), Some(expected_row.as_str()));
            assert_eq!(
                line.grid_column,
                Some(taffy::Line {
                    start: taffy::GridPlacement::Auto,
                    end: taffy::GridPlacement::Auto,
                })
            );
        }

        let one = compute_style("div", Some("grid-area:1"));
        let calculated = compute_style("div", Some("grid-area:calc(1)"));
        assert_eq!(calculated.grid_row, one.grid_row);
        assert_eq!(calculated.grid_column, one.grid_column);
        assert_eq!(calculated.grid_row_raw, None);
        assert_eq!(
            one.grid_row,
            Some(taffy::Line {
                start: taffy::style_helpers::line(1),
                end: taffy::GridPlacement::Auto,
            })
        );
        assert_eq!(
            one.grid_column,
            Some(taffy::Line {
                start: taffy::GridPlacement::Auto,
                end: taffy::GridPlacement::Auto,
            })
        );

        let mixed = compute_style("div", Some("grid-area:hero / 2"));
        assert_eq!(mixed.grid_row_raw.as_deref(), Some("hero / hero"));
        assert_eq!(
            mixed.grid_column,
            Some(taffy::Line {
                start: taffy::style_helpers::line(2),
                end: taffy::GridPlacement::Auto,
            })
        );

        let copied_column_ident = compute_style("div", Some("grid-area:1 / col / 3"));
        assert_eq!(
            copied_column_ident.grid_row,
            Some(taffy::Line {
                start: taffy::style_helpers::line(1),
                end: taffy::style_helpers::line(3),
            })
        );
        assert_eq!(
            copied_column_ident.grid_column_raw.as_deref(),
            Some("col / col")
        );

        let uppercase_span = compute_style("div", Some("grid-area:SPAN 2"));
        assert_eq!(
            uppercase_span.grid_row,
            Some(taffy::Line {
                start: taffy::style_helpers::span(2),
                end: taffy::GridPlacement::Auto,
            })
        );

        for invalid in [
            "0",
            "span",
            "span 0",
            "span -1",
            "foo bar",
            "1 / inherit",
            "1.5",
        ] {
            let style = compute_style(
                "div",
                Some(&format!("grid-area:7 / 8 / 9 / 10;grid-area:{invalid}")),
            );
            assert_eq!(
                style.grid_row,
                Some(taffy::Line {
                    start: taffy::style_helpers::line(7),
                    end: taffy::style_helpers::line(9),
                }),
                "invalid `{invalid}` must not partially mutate the earlier shorthand"
            );
            assert_eq!(
                style.grid_column,
                Some(taffy::Line {
                    start: taffy::style_helpers::line(8),
                    end: taffy::style_helpers::line(10),
                }),
                "invalid `{invalid}` must not partially mutate the earlier shorthand"
            );
            assert!(!supports_declaration("grid-area", invalid));
        }
        for valid in ["hero", "1", "hero / 2", "1 / col / 3", "SPAN 2", "span foo"] {
            assert!(
                supports_declaration("grid-area", valid),
                "valid grid-area `{valid}` should pass @supports parsing"
            );
        }
    }

    #[test]
    fn contextual_css_math_uses_runtime_geometry() {
        let context = (20.0, 16.0, 9.0, 10.0, 900.0);
        assert_eq!(
            resolve_contextual_length(
                "min(25vw,350px)",
                context.0,
                context.1,
                context.2,
                context.3,
                context.4,
            ),
            Some(225.0)
        );
        assert_eq!(
            resolve_contextual_length(
                "clamp(200px,30vw,320px)",
                context.0,
                context.1,
                context.2,
                context.3,
                context.4,
            ),
            Some(270.0)
        );
        assert_eq!(
            resolve_contextual_length(
                "calc(10vw + 2rem)",
                context.0,
                context.1,
                context.2,
                context.3,
                context.4,
            ),
            Some(122.0)
        );
        assert_eq!(
            resolve_contextual_length(
                "calc(35rem*-1/4)",
                context.0,
                context.1,
                context.2,
                context.3,
                context.4,
            ),
            Some(-140.0)
        );
        assert_eq!(
            resolve_contextual_length(
                "calc(round(247px * 1, 10px))",
                context.0,
                context.1,
                context.2,
                context.3,
                context.4,
            ),
            Some(250.0)
        );
        let grouped = resolve_contextual_length(
            "calc(clamp(128px,92px + 7vw,188px) + (100vw - 48px)*43/440)",
            context.0,
            context.1,
            context.2,
            context.3,
            context.4,
        )
        .unwrap();
        assert!(
            (grouped - 238.263_64).abs() < 0.001,
            "grouped calc should preserve the nested subtraction: {grouped}"
        );
    }

    #[test]
    fn ua_defaults_and_ignore_unknown() {
        let s = compute_style("span", Some("color: red; ; bogus: ; display: none"));
        assert_eq!(s.display, Display::None);
    }

    #[test]
    fn background_clip_text_flag() {
        let s = compute_style(
            "h1",
            Some("color: transparent; -webkit-background-clip: text"),
        );
        assert!(s.background_clip_text);
        let vendor_fill = compute_style(
            "h1",
            Some(
                "color: black; -webkit-text-fill-color: transparent;\
                 background: linear-gradient(90deg, red, blue);\
                 -webkit-background-clip: text",
            ),
        );
        assert_eq!(vendor_fill.foreground_rgba(), Some([0, 0, 0, 0]));
        assert!(vendor_fill.background_clip_text);
        assert!(vendor_fill.background_gradient.is_some());
        let legacy_angle = compute_style(
            "span",
            Some("background:-webkit-linear-gradient(315deg,#42d392 25%,#647eff)"),
        )
        .background_gradient
        .expect("prefixed gradient")
        .0;
        assert_eq!(legacy_angle, 135.0);
        let n = compute_style("h1", Some("background-clip: border-box"));
        assert!(!n.background_clip_text);
        let l = compute_style("h1", Some("background-clip: text"));
        assert!(l.background_clip_text);
    }

    #[test]
    fn light_dark_uses_light_scheme_and_validates_both_nested_branches() {
        assert_eq!(
            parse_color("light-dark(rgb(16, 32, 48), hsl(0 100% 50%))"),
            Some([16, 32, 48, 255])
        );
        assert_eq!(
            parse_color(
                "LIGHT-DARK(color-mix(in srgb, #204060 75%, transparent), \
                 light-dark(white, black))"
            ),
            Some([32, 64, 96, 191]),
            "nested commas must stay inside their color function"
        );
        let style = compute_style(
            "div",
            Some(
                "color:light-dark(#123456,#ffffff);\
                 background-color:light-dark(rgb(1, 2, 3),rgb(4, 5, 6));\
                 border-color:light-dark(red,blue)",
            ),
        );
        assert_eq!(style.foreground_rgba(), Some([0x12, 0x34, 0x56, 255]));
        assert_eq!(style.background_rgba(), Some([1, 2, 3, 255]));
        assert_eq!(
            style.border_model.colors.map(|ink| ink.map(crate::color::CssColor::to_rgba8)),
            crate::Sides::all(Some([255, 0, 0, 255]))
        );
        assert!(supports_declaration(
            "color",
            "light-dark(rgb(1, 2, 3), color-mix(in srgb, white 50%, black))"
        ));

        for malformed in [
            "light-dark(red)",
            "light-dark(red, blue, green)",
            "light-dark(red,)",
            "light-dark(,blue)",
            "light-dark(red, rgb(1, 2, 3)",
            "light-dark(red garbage, blue)",
            "light-dark(red, definitely-not-a-color)",
            "light-dark(red, blue) trailing",
        ] {
            assert_eq!(
                parse_color(malformed),
                None,
                "malformed light-dark() must invalidate the declaration: {malformed}"
            );
            assert!(
                !supports_declaration("color", malformed),
                "@supports must reject malformed light-dark(): {malformed}"
            );
        }
    }

    #[test]
    fn background_shorthand_resets_omitted_layers() {
        let s = compute_style(
            "div",
            Some(
                "background:#1971c2 url(icon.png);background-size:20px 20px;\
                 background-position:center;background-clip:text;background:0",
            ),
        );
        assert_eq!(s.background_color, None);
        assert_eq!(s.background_gradient, None);
        assert_eq!(s.background_conic_gradient, None);
        assert!(s.background_gradient_layers.is_empty());
        assert_eq!(s.background_image, None);
        assert_eq!(s.background_size, None);
        assert_eq!(s.background_size_expression, None);
        assert_eq!(s.background_size_fit, None);
        assert_eq!(s.background_position, parse_background_position("0% 50%"));
        assert_eq!(s.background_origin, crate::BackgroundOrigin::PaddingBox);
        assert_eq!(s.background_clip, crate::BackgroundClip::BorderBox);
        assert!(!s.background_clip_text);

        let cover = compute_style(
            "div",
            Some("background:url(hero.svg) center/cover no-repeat"),
        );
        assert_eq!(cover.background_size_fit, Some(crate::ObjectFit::Cover));
        let contain = compute_style("div", Some("background-size:contain"));
        assert_eq!(contain.background_size_fit, Some(crate::ObjectFit::Contain));
        let contextual = compute_style(
            "a",
            Some("background:url(icon.svg) no-repeat 0 50% / calc(100% - 2rem) auto"),
        );
        assert_eq!(
            contextual.background_size_expression.as_deref(),
            Some("calc(100% - 2rem) auto")
        );
    }

    #[test]
    fn background_box_longhands_and_shorthand_retain_independent_geometry() {
        let longhands = compute_style(
            "div",
            Some("background-origin:content-box;background-clip:padding-box"),
        );
        assert_eq!(
            longhands.background_origin,
            crate::BackgroundOrigin::ContentBox
        );
        assert_eq!(longhands.background_clip, crate::BackgroundClip::PaddingBox);
        assert!(!longhands.background_clip_text);

        let shorthand = compute_style(
            "div",
            Some("background:linear-gradient(90deg,red,blue) content-box padding-box no-repeat"),
        );
        assert_eq!(
            shorthand.background_origin,
            crate::BackgroundOrigin::ContentBox
        );
        assert_eq!(shorthand.background_clip, crate::BackgroundClip::PaddingBox);

        let one_box = compute_style("div", Some("background:red content-box"));
        assert_eq!(
            one_box.background_origin,
            crate::BackgroundOrigin::ContentBox
        );
        assert_eq!(one_box.background_clip, crate::BackgroundClip::ContentBox);

        let text = compute_style(
            "h1",
            Some("background-origin:border-box;background-clip:text"),
        );
        assert_eq!(text.background_origin, crate::BackgroundOrigin::BorderBox);
        assert_eq!(text.background_clip, crate::BackgroundClip::Text);
        assert!(text.background_clip_text);

        assert!(supports_declaration("background-origin", "border-box"));
        assert!(supports_declaration("background-origin", "padding-box"));
        assert!(supports_declaration("background-origin", "content-box"));
        assert!(!supports_declaration("background-origin", "text"));
    }

    #[test]
    fn background_gradients_keep_authored_layer_order_and_keyword_centers() {
        let style = compute_style(
            "div",
            Some(
                "background-image:\
                 linear-gradient(180deg,transparent,white 85%),\
                 radial-gradient(ellipse at top left,red,transparent 50%),\
                 radial-gradient(ellipse at top right,blue,transparent 50%),\
                 radial-gradient(ellipse at center right,lime,transparent 50%),\
                 radial-gradient(ellipse at center left,fuchsia,transparent 50%)",
            ),
        );
        assert_eq!(style.background_gradient_layers.len(), 5);
        assert!(matches!(
            style.background_gradient_layers[0],
            crate::BackgroundGradientLayer::Linear { angle, .. }
                if (angle - 180.0).abs() < 0.001
        ));
        let centers: Vec<(f32, f32)> = style
            .background_gradient_layers
            .iter()
            .filter_map(|layer| match layer {
                crate::BackgroundGradientLayer::Radial { center, .. } => Some(*center),
                _ => None,
            })
            .collect();
        assert_eq!(
            centers,
            vec![(0.0, 0.0), (1.0, 0.0), (1.0, 0.5), (0.0, 0.5)]
        );
    }

    #[test]
    fn radial_gradients_retain_explicit_ellipse_radii_and_extent_shape() {
        let explicit = compute_style(
            "div",
            Some(
                "background:radial-gradient(141.53% 114.68% at 87.46% 55.27%,\
                 #9a7cff 36.75%,#0e0aa200 100%)",
            ),
        );
        assert_eq!(
            explicit.background_radial_gradient_geometry,
            Some(crate::RadialGradientGeometry {
                shape: crate::RadialGradientShape::Ellipse,
                size: crate::RadialGradientSize::Explicit(
                    crate::Dimension::Percent(1.4153),
                    crate::Dimension::Percent(1.1468),
                ),
            })
        );
        assert_eq!(
            explicit
                .background_radial_gradient
                .as_ref()
                .map(|value| value.0),
            Some((0.8746, 0.5527))
        );

        let keyword = compute_style(
            "div",
            Some("background-image:radial-gradient(circle closest-side at 25% 75%,red,blue)"),
        );
        assert_eq!(
            keyword.background_radial_gradient_geometry,
            Some(crate::RadialGradientGeometry {
                shape: crate::RadialGradientShape::Circle,
                size: crate::RadialGradientSize::ClosestSide,
            })
        );

        let lengths = compute_style(
            "div",
            Some("background-image:radial-gradient(80px 2em at center,#fff 0%,#000 100%)"),
        );
        assert_eq!(
            lengths.background_radial_gradient_geometry,
            Some(crate::RadialGradientGeometry {
                shape: crate::RadialGradientShape::Ellipse,
                size: crate::RadialGradientSize::Explicit(
                    crate::Dimension::Px(80.0),
                    crate::Dimension::Em(2.0),
                ),
            })
        );
    }

    #[test]
    fn radial_gradient_rejects_invalid_shape_radius_combinations() {
        for value in [
            "radial-gradient(circle 50%,red,blue)",
            "radial-gradient(ellipse 10px,red,blue)",
            "radial-gradient(circle 10px 20px,red,blue)",
            "radial-gradient(-10px 20px,red,blue)",
        ] {
            let style = compute_style("div", Some(&format!("background-image:{value}")));
            assert!(
                style.background_gradient_layers.is_empty(),
                "invalid radial geometry must not become a painted layer: {value}"
            );
        }
    }

    #[test]
    fn repeating_linear_gradient_retains_length_stops_and_repeat_axes() {
        let style = compute_style(
            "div",
            Some(
                "background-image:repeating-linear-gradient(315deg,\
                 rgba(0,0,0,.05) 0,rgba(0,0,0,.05) 1px,\
                 transparent 0,transparent 50%);\
                 background-size:10px 10px;background-repeat:repeat no-repeat",
            ),
        );
        assert_eq!(style.background_repeat, Some((true, false)));
        let crate::BackgroundGradientLayer::Linear {
            stop_positions,
            repeating,
            ..
        } = &style.background_gradient_layers[0]
        else {
            panic!("expected a linear gradient layer");
        };
        assert!(*repeating);
        assert_eq!(
            stop_positions,
            &[
                Some("0px".to_string()),
                Some("1px".to_string()),
                Some("0px".to_string()),
                Some("50%".to_string()),
            ]
        );
    }

    #[test]
    fn background_position_preserves_sprite_offsets() {
        use crate::{BackgroundPosition, BackgroundPositionAxis};

        let first = compute_style("div", Some("background-position:0"));
        assert_eq!(
            first.background_position,
            BackgroundPosition::new(
                BackgroundPositionAxis::pixels(0.0),
                BackgroundPositionAxis::percentage(0.5),
            )
        );

        let selected = compute_style("div", Some("background-position:-24px"));
        assert_eq!(
            selected.background_position,
            BackgroundPosition::new(
                BackgroundPositionAxis::pixels(-24.0),
                BackgroundPositionAxis::percentage(0.5),
            )
        );

        let edge_offsets = compute_style("div", Some("background-position:right 10px bottom 20px"));
        assert_eq!(
            edge_offsets.background_position,
            BackgroundPosition::new(
                BackgroundPositionAxis::length_percentage(-10.0, 1.0),
                BackgroundPositionAxis::length_percentage(-20.0, 1.0),
            )
        );
    }

    #[test]
    fn conic_background_and_repeated_data_svg_mask_are_preserved() {
        let style = compute_style(
            "div",
            Some(
                "background:conic-gradient(from 122deg at 50% 50%,\
                 transparent 17%,#f627e3 25%,#6911d2 32%,transparent 91%);\
                 mask-image:url(\"data:image/svg+xml,<svg viewBox='0 0 72 72'>\
                 <g transform='translate(36 36) rotate(-60)'></g></svg>\");\
                 mask-size:22px 22px;mask-repeat:repeat",
            ),
        );
        let (angle, center, stops) = style
            .background_conic_gradient
            .expect("conic gradient should parse");
        assert_eq!(angle, 122.0);
        assert_eq!(center, (0.5, 0.5));
        assert_eq!(stops.len(), 4);
        assert_eq!(style.mask_size, Some((22.0, 22.0)));
        assert_eq!(style.mask_repeat, Some((true, true)));
        let mask = style.mask_image.expect("data SVG mask should parse");
        assert!(mask.ends_with("</svg>"));
        assert!(mask.contains("rotate(-60)"));
    }

    #[test]
    fn important_and_auto() {
        let s = compute_style("div", Some("width: 100px !important; height: auto"));
        assert_eq!(s.width, crate::Dimension::Px(100.0));
        assert_eq!(s.height, crate::Dimension::Auto);
    }

    #[test]
    fn overflow_axis_coupling_recomputes_from_winning_specified_values() {
        let style = compute_style(
            "div",
            Some(
                "overflow-x:hidden;overflow-y:auto;\
                 overflow-y:visible;overflow-x:visible",
            ),
        );
        assert!(!style.overflow_clip_x);
        assert!(!style.overflow_clip_y);
        assert!(!style.overflow_hidden);
        assert!(!style.overflow_scroll_container);

        let style = compute_style("div", Some("overflow-x:clip;overflow-y:visible"));
        assert!(style.overflow_clip_x);
        assert!(!style.overflow_clip_y);
        assert!(!style.overflow_scroll_container);
    }

    #[test]
    fn overflow_rejects_invalid_values_and_handles_css_wide_keywords_atomically() {
        let style = compute_style(
            "div",
            Some(
                "overflow-x:clip;overflow-x:nonsense;\
                 overflow:hidden;overflow:hidden visible auto",
            ),
        );
        assert!(style.overflow_scroll_x && style.overflow_scroll_y);

        let reset = compute_style("div", Some("overflow:hidden;overflow:initial"));
        assert!(!reset.overflow_hidden);
        assert!(!reset.overflow_scroll_container);

        let longhand_reset = compute_style("div", Some("overflow:hidden;overflow-x:initial"));
        assert!(
            longhand_reset.overflow_scroll_x && longhand_reset.overflow_scroll_y,
            "visible/hidden must recompute to auto/hidden"
        );

        for valid in [
            ("overflow", "hidden"),
            ("overflow", "clip visible"),
            ("overflow", "initial"),
            ("overflow-x", "inherit"),
        ] {
            assert!(supports_declaration(valid.0, valid.1), "{valid:?}");
        }
        for invalid in [
            ("overflow", ""),
            ("overflow", "nonsense"),
            ("overflow", "hidden visible auto"),
            ("overflow", "inherit visible"),
            ("overflow-y", "hidden auto"),
        ] {
            assert!(!supports_declaration(invalid.0, invalid.1), "{invalid:?}");
        }
    }

    #[test]
    fn box_sizing_parses_values_and_css_wide_keywords() {
        assert_eq!(
            compute_style("div", None).box_sizing,
            crate::BoxSizing::ContentBox
        );
        assert_eq!(
            compute_style("div", Some("box-sizing:border-box")).box_sizing,
            crate::BoxSizing::BorderBox
        );
        assert_eq!(
            compute_style("div", Some("box-sizing:border-box;box-sizing:content-box")).box_sizing,
            crate::BoxSizing::ContentBox
        );
        assert_eq!(
            compute_style("div", Some("box-sizing:inherit")).box_sizing,
            crate::BoxSizing::Inherit
        );
        for keyword in ["initial", "unset", "revert", "revert-layer"] {
            assert_eq!(
                compute_style(
                    "div",
                    Some(&format!("box-sizing:border-box;box-sizing:{keyword}"))
                )
                .box_sizing,
                crate::BoxSizing::ContentBox,
                "{keyword} must not retain the preceding border-box value"
            );
        }
    }

    #[test]
    fn box_sizing_initial_restores_content_box_geometry_after_universal_reset() {
        use obscura_dom::tree_sink::parse_html;

        let tree = parse_html(
            r#"<style>
                * { box-sizing: border-box }
                body { margin: 0 }
                .parent { width: 600px }
                .form {
                    box-sizing: initial;
                    width: 100%;
                    max-width: 435px;
                    padding: 15px;
                }
            </style>
            <div class="parent"><form id="form" class="form"></form></div>"#,
        );
        let laid = crate::dom::layout_dom(&tree, (1280.0, 720.0));
        let form = tree.query_selector("#form").unwrap().unwrap();

        assert_eq!(laid.styles[&form].box_sizing, crate::BoxSizing::ContentBox);
        assert_eq!(
            laid.rects[&form].width, 465.0,
            "435px content max-width plus 15px padding on both sides"
        );
    }

    #[test]
    fn contextual_math_checks_dimensions_and_retains_signed_zero() {
        let resolve = |value| resolve_contextual_length(value, 20., 16., 8., 6., 200.);
        assert_eq!(resolve("calc(1px * clamp(-1, 1 / sign(-0em), 1))"), Some(-1.0));
        assert_eq!(resolve("round(-15px, 10px)"), Some(-10.0));
        assert_eq!(resolve("calc(hypot(3em, 40px) + 5%)"), Some(60f32.hypot(40.) + 10.));
        assert_eq!(resolve("min(1px, 2s)"), None);
        assert_eq!(resolve("calc(2em * 3px / 4em)"), Some(1.5));
    }

    #[test]
    fn absolute_filter_calculations_share_the_blur_only_representation() {
        let (radii, operations) = parse_filter_list("blur(calc(1in / 4)) blur(3px)", false).unwrap();
        assert_eq!(radii.as_deref(), Some([crate::Dimension::Px(24.), crate::Dimension::Px(3.)].as_slice()));
        assert!(operations.is_none());
        let (radii, operations) = parse_filter_list("contrast(2) blur(calc(2pt * 3))", false).unwrap();
        assert_eq!(radii.as_deref(), Some([crate::Dimension::Px(8.)].as_slice()));
        assert!(matches!(operations.as_deref(), Some([crate::FilterOperation::Contrast(_), crate::FilterOperation::Blur(_)])));
    }

    #[test]
    fn calc_with_multiply_and_divide() {
        // The exact shape MediaWiki uses to offset a TOC toggle button into
        // the left margin: a negative product divided by a constant.
        assert_eq!(resolve_length("calc(-1 * 22px / 2)"), Some(-11.0));
        // Minifiers commonly remove every optional space. A sign immediately
        // following `*` or `/` is unary and belongs to that factor.
        assert_eq!(resolve_length("calc(35px*-1/4)"), Some(-8.75));
    }

    #[test]
    fn calc_add_and_subtract() {
        assert_eq!(resolve_length("calc(750px - 1px)"), Some(749.0));
        assert_eq!(resolve_length("calc(10px + 5px)"), Some(15.0));
    }

    #[test]
    fn var_with_fallback_resolves_to_fallback() {
        assert_eq!(resolve_length("var(--font-size-medium, 1rem)"), Some(16.0));
    }

    #[test]
    fn var_without_fallback_is_unresolvable() {
        assert_eq!(resolve_length("var(--unknown-token)"), None);
    }

    #[test]
    fn min_and_max_functions() {
        assert_eq!(resolve_length("max(5px, 10px)"), Some(10.0));
        assert_eq!(resolve_length("min(5px, 10px)"), Some(5.0));
    }

    #[test]
    fn nested_var_calc_max_like_wikipedia_icon_sizing() {
        // calc(max(calc(var(--font-size-medium,1rem) + 4px),10px))
        let expr = "calc(max(calc(var(--font-size-medium,1rem) + 4px),10px))";
        assert_eq!(resolve_length(expr), Some(20.0));
    }

    #[test]
    fn deeply_nested_css_math_is_rejected_without_recursing() {
        let mut expression = "1px".to_string();
        for _ in 0..5_000 {
            expression = format!("calc({expression})");
        }

        assert_eq!(resolve_length(&expression), None);
        assert_eq!(
            resolve_contextual_length(&expression, 16.0, 16.0, 10.0, 10.0, 100.0),
            None
        );

        let mut ordinary = "1px".to_string();
        for _ in 0..8 {
            ordinary = format!("calc({ordinary})");
        }
        assert_eq!(resolve_length(&ordinary), Some(1.0));
    }

    #[test]
    fn width_property_resolves_calc_with_var() {
        let s = compute_style("div", Some("width: calc(var(--x, 10px) + 5px)"));
        assert_eq!(s.width, crate::Dimension::Px(15.0));
    }

    #[test]
    fn flex_shorthand_two_numbers() {
        // The exact form Wikipedia's infobox uses for its label/value cells
        // (`.infobox tbody > tr > th/td{flex:1 0}`): without shorthand
        // support this was silently dropped, leaving both columns
        // shrink-to-fit instead of sharing the row's width.
        let s = compute_style("div", Some("flex: 1 0"));
        assert_eq!(s.flex_grow, Some(1.0));
        assert_eq!(s.flex_shrink, Some(0.0));
    }

    #[test]
    fn flex_shorthand_keywords() {
        let none = compute_style("div", Some("flex: none"));
        assert_eq!(none.flex_grow, Some(0.0));
        assert_eq!(none.flex_shrink, Some(0.0));

        let auto = compute_style("div", Some("flex: auto"));
        assert_eq!(auto.flex_grow, Some(1.0));
        assert_eq!(auto.flex_shrink, Some(1.0));
    }

    #[test]
    fn flex_shorthand_single_number_defaults_shrink_to_one() {
        let s = compute_style("div", Some("flex: 2"));
        assert_eq!(s.flex_grow, Some(2.0));
        assert_eq!(s.flex_shrink, Some(1.0));
    }

    #[test]
    fn flex_flow_is_unordered_resets_omissions_and_rejects_atomically() {
        for value in [
            "column",
            "wrap",
            "column wrap",
            "wrap column",
            "row-reverse wrap-reverse",
            "WRAP COLUMN-REVERSE",
        ] {
            assert!(supports_declaration("flex-flow", value), "{value}");
        }
        for value in [
            "",
            "none",
            "row column",
            "nowrap wrap-reverse",
            "row wrap extra",
            "10px",
        ] {
            assert!(!supports_declaration("flex-flow", value), "{value}");
        }

        let direction_only = compute_style(
            "div",
            Some("flex-wrap:wrap;flex-flow:column"),
        );
        assert_eq!(
            direction_only.flex_direction,
            Some(taffy::FlexDirection::Column)
        );
        assert_eq!(direction_only.flex_wrap, Some(taffy::FlexWrap::NoWrap));

        let wrap_only = compute_style(
            "div",
            Some("flex-direction:column;flex-flow:wrap"),
        );
        assert_eq!(wrap_only.flex_direction, Some(taffy::FlexDirection::Row));
        assert_eq!(wrap_only.flex_wrap, Some(taffy::FlexWrap::Wrap));

        let reversed = compute_style("div", Some("flex-flow:wrap column-reverse"));
        assert_eq!(
            reversed.flex_direction,
            Some(taffy::FlexDirection::ColumnReverse)
        );
        assert_eq!(reversed.flex_wrap, Some(taffy::FlexWrap::Wrap));

        let invalid_later = compute_style(
            "div",
            Some("flex-flow:column wrap;flex-flow:row column"),
        );
        assert_eq!(
            invalid_later.flex_direction,
            Some(taffy::FlexDirection::Column)
        );
        assert_eq!(invalid_later.flex_wrap, Some(taffy::FlexWrap::Wrap));
    }

    #[test]
    fn box_shadow_outset_parses() {
        let s = compute_style("div", Some("box-shadow: 0 2px 8px rgba(0,0,0,.15)"));
        let sh = s.box_shadow.expect("box-shadow parsed");
        assert!(!sh.inset);
        assert_eq!(sh.offset_x, 0.0);
        assert_eq!(sh.offset_y, 2.0);
        assert_eq!(sh.blur, 8.0);
        assert_eq!(sh.spread, 0.0);
        assert_eq!(sh.color.to_rgba8(), [0, 0, 0, 38]);
    }

    #[test]
    fn box_shadow_inset_parses() {
        let s = compute_style("div", Some("box-shadow: inset 0 0 0 1px #ccc"));
        let sh = s.box_shadow.expect("box-shadow parsed");
        assert!(sh.inset);
        assert_eq!(sh.offset_x, 0.0);
        assert_eq!(sh.offset_y, 0.0);
        assert_eq!(sh.blur, 0.0);
        assert_eq!(sh.spread, 1.0);
        assert_eq!(sh.color.to_rgba8(), [204, 204, 204, 255]);
    }

    #[test]
    fn box_shadow_color_defaults_to_current_color() {
        // No explicit color: falls back to the element's text color.
        let s = compute_style("div", Some("color: red; box-shadow: 1px 1px 2px"));
        let sh = s.box_shadow.expect("box-shadow parsed");
        assert_eq!(sh.color.to_rgba8(), [255, 0, 0, 255]);
    }

    #[test]
    fn box_shadow_none_clears() {
        let s = compute_style("div", Some("box-shadow: none"));
        assert!(s.box_shadow.is_none());
    }

    #[test]
    fn paint_only_inline_style_changes_preserve_box_metrics() {
        // None of these can change a box's used width or height, so a
        // client*/offset* read after one must not force a relayout (#1530).
        for (old, new) in [
            ("opacity:0.5", "opacity:0.25"),
            ("color:red", "color:blue"),
            ("background-color:#fff", "background-color:#000"),
            ("box-shadow:0 0 2px #000", "box-shadow:0 2px 8px #000"),
            ("opacity:0.5;color:red", "opacity:0.9;color:blue"),
        ] {
            assert!(
                inline_style_change_preserves_box_metrics(Some(old), Some(new), |_, _| false),
                "{old} -> {new} changed only paint, but was treated as layout"
            );
        }
    }

    #[test]
    fn layout_affecting_inline_style_changes_do_not_preserve_box_metrics() {
        for (old, new) in [
            ("width:10px", "width:20px"),
            ("color:red", "color:red;width:1px"),
            ("opacity:0.5", "width:1px"),
            ("padding:1px", "padding:2px"),
            ("visibility:visible", "visibility:collapse"),
        ] {
            assert!(
                !inline_style_change_preserves_box_metrics(Some(old), Some(new), |_, _| false),
                "{old} -> {new} can change box metrics, but was treated as paint-only"
            );
        }
    }

    #[test]
    fn transform_changes_still_preserve_box_metrics() {
        assert!(inline_style_change_preserves_box_metrics(
            Some("transform:translateX(1px)"),
            Some("transform:translateX(2px)"),
            |_, _| false,
        ));
        assert!(inline_style_change_preserves_box_metrics(
            Some("-webkit-transform:translateX(1px)"),
            Some("-webkit-transform:translateX(2px)"),
            |_, _| false,
        ));
    }

}
