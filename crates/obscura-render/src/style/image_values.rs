use super::gradient::{self, Context, Gradient};
use super::{split_top_level, split_ws_paren};

fn quoted(value: &str) -> String {
    let mut s = String::new();
    cssparser::serialize_string(value, &mut s).unwrap();
    s
}

pub(super) fn url(value: &str, context: Option<Context>) -> Option<String> {
    serialize_url(value, context.and_then(|ctx| ctx.base), false)
}

fn decoded_url(value: &str) -> Option<cssparser::CowRcStr<'_>> {
    let mut input = cssparser::ParserInput::new(value);
    let mut p = cssparser::Parser::new(&mut input);
    let url = p.expect_url().ok()?;
    p.is_exhausted().then_some(url)
}

pub(crate) fn serialize_url(value: &str, base: Option<&str>, local_fragment: bool) -> Option<String> {
    let url = decoded_url(value)?;
    #[cfg(feature = "paint")]
    if let Some(base) = base.filter(|_| !local_fragment || !url.starts_with('#'))
        .and_then(|u| url::Url::parse(u).ok())
    {
        if let Ok(resolved) = base.join(&url) {
            return Some(format!("url({})", quoted(resolved.as_str())));
        }
    }
    Some(format!("url({})", quoted(&url)))
}

pub(crate) fn url_fragment(value: &str) -> Option<String> {
    decoded_url(value)?.strip_prefix('#').map(String::from)
}

pub(crate) fn clip_reference(value: &str) -> Option<super::shape::ClipReference> {
    Some(super::shape::ClipReference {
        url: decoded_url(value)?.to_string(),
        #[cfg(feature = "paint")]
        document: None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Resolution(pub f32);

impl Default for Resolution {
    fn default() -> Self { Self(1.0) }
}

struct Candidate {
    image: String,
    descriptor: String,
    scale: f32,
    media_type: Option<String>,
}

fn candidate(value: &str, context: Option<Context>) -> Option<Candidate> {
    use cssparser::{Parser, ParserInput, Token};
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    p.skip_whitespace();
    let start = p.position();
    let image = if let Ok(s) = p.try_parse(|p| p.expect_string_cloned()) {
        url(&format!("url({})", quoted(&s)), context)?
    } else {
        let token = p.next().ok()?.clone();
        if let Token::Function(name) = &token {
            if name.to_ascii_lowercase().ends_with("image-set") {
                return None;
            }
            p.parse_nested_block(|q| {
                while q.next_including_whitespace_and_comments().is_ok() {}
                Ok::<_, cssparser::ParseError<()>>(())
            })
            .ok()?;
        }
        let source = p.slice_from(start);
        if source.eq_ignore_ascii_case("none") {
            return None;
        }
        image(source, context)?
    };
    let mut resolution = None;
    let mut media_type = None;
    while !p.is_exhausted() {
        match p.next().ok()?.clone() {
            Token::Function(name) if name.eq_ignore_ascii_case("type") && media_type.is_none() => {
                media_type = Some(
                    p.parse_nested_block(|q| {
                        Ok::<_, cssparser::ParseError<()>>(q.expect_string_cloned()?.to_string())
                    })
                    .ok()?,
                );
            }
            Token::Function(name) if resolution.is_none() => {
                resolution = Some(p.parse_nested_block(|q| {
                    super::math::resolution(&name, q).ok_or_else(|| q.new_custom_error::<(), ()>(()))
                }).ok()?);
            }
            Token::Dimension { value, unit, .. } if resolution.is_none() && value >= 0.0 => {
                let unit = unit.to_ascii_lowercase();
                let scale = match unit.as_str() {
                    "x" | "dppx" => value,
                    "dpi" => value / 96.0,
                    "dpcm" => value * 2.54 / 96.0,
                    _ => return None,
                };
                resolution = Some((scale, format!("{value}{unit}")));
            }
            _ => return None,
        }
    }
    let (scale, descriptor) = resolution.unwrap_or_else(|| (1.0, "1x".into()));
    Some(Candidate {
        image,
        descriptor,
        scale,
        media_type,
    })
}

fn image_set(value: &str, context: Option<Context>) -> Option<Vec<Candidate>> {
    let (name, args) = value.split_once('(')?;
    if !matches!(
        name.to_ascii_lowercase().as_str(),
        "image-set" | "-webkit-image-set"
    ) {
        return None;
    }
    let mut input = cssparser::ParserInput::new(args.strip_suffix(')')?);
    let mut p = cssparser::Parser::new(&mut input);
    p.parse_comma_separated(|q| {
        let start = q.position();
        while q.next_including_whitespace_and_comments().is_ok() {}
        candidate(q.slice_from(start), context).ok_or_else(|| q.new_custom_error::<(), ()>(()))
    })
    .ok()
}

pub(super) fn cursor_images(value: &str, context: Option<Context>) -> Option<String> {
    let list = split_top_level(value, ',');
    let (keyword, images) = list.split_last()?;
    let keyword = keyword.trim().to_ascii_lowercase();
    if !matches!(keyword.as_str(), "auto"|"default"|"none"|"context-menu"|"help"|"pointer"|"progress"|"wait"|"cell"|"crosshair"|"text"|"vertical-text"|"alias"|"copy"|"move"|"no-drop"|"not-allowed"|"grab"|"grabbing"|"e-resize"|"n-resize"|"ne-resize"|"nw-resize"|"s-resize"|"se-resize"|"sw-resize"|"w-resize"|"ew-resize"|"ns-resize"|"nesw-resize"|"nwse-resize"|"col-resize"|"row-resize"|"all-scroll"|"zoom-in"|"zoom-out") { return None; }
    let mut result = Vec::new();
    for image_value in images {
        let words = split_ws_paren(image_value.trim());
        let (first,hotspot) = words.split_first()?;
        if !hotspot.is_empty() && (hotspot.len() != 2 || !hotspot.iter().all(|n| n.parse::<f32>().is_ok_and(f32::is_finite))) { return None; }
        let mut cursor = if let Some(candidates) = image_set(first,context) {
            if !candidates.iter().all(|c| c.image.starts_with("url(")) { return None; }
            image(first,context)?
        } else { url(first,context)? };
        for n in hotspot { cursor.push(' '); cursor.push_str(&n.parse::<f32>().ok()?.to_string()); }
        result.push(cursor);
    }
    result.push(keyword);
    Some(result.join(", "))
}

pub(super) fn selected_image(value: &str, resolution: Resolution) -> Option<(String, f32)> {
    let candidates = image_set(value, None)?;
    let mut best: Option<Candidate> = None;
    for candidate in candidates {
        if candidate
            .media_type
            .as_deref()
            .is_some_and(|t| !crate::source_type_supported(t))
        {
            continue;
        }
        if best.as_ref().is_none_or(|old| {
            if old.scale < resolution.0 {
                candidate.scale > old.scale
            } else {
                candidate.scale >= resolution.0 && candidate.scale < old.scale
            }
        }) {
            best = Some(candidate)
        }
    }
    Some(best.map_or_else(|| ("none".into(), 1.0), |c| (c.image, c.scale)))
}

pub(super) fn replacement_image(value: &str, resolution: Resolution) -> Option<(String, f32)> {
    let list = super::content::List::specified(value)?;
    let visual = list.replacement()?;
    let selected = selected_image(visual, resolution);
    let (image, density) = selected.as_ref().map_or((visual, 1.0), |(s, d)| (s.as_str(), *d));
    let mut input = cssparser::ParserInput::new(image);
    let mut parser = cssparser::Parser::new(&mut input);
    let url = parser.expect_url().ok()?;
    parser.expect_exhausted().ok()?;
    Some((url.to_string(), density))
}

fn bounded_nesting(value: &str) -> bool {
    let mut depth = 0usize;
    for c in value.chars() {
        if c == '(' {
            depth += 1;
            if depth > 32 {
                return false;
            }
        } else if c == ')' {
            depth = depth.saturating_sub(1)
        }
    }
    true
}

fn scheme_images(value: &str) -> Option<[&str; 2]> {
    let (name, body) = value.split_once('(')?;
    if !name.eq_ignore_ascii_case("light-dark") || !bounded_nesting(body) { return None }
    let parts = split_top_level(body.strip_suffix(')')?, ',');
    let [light, dark] = parts.as_slice() else { return None };
    Some([light.trim(), dark.trim()])
}

fn cross_fade(value: &str) -> Option<(&str, &str, f32)> {
    let (function, body) = value.split_once('(')?;
    if !function.eq_ignore_ascii_case("-webkit-cross-fade") {
        return None;
    }
    if !bounded_nesting(body) { return None }
    let parts = split_top_level(body.strip_suffix(')')?, ',');
    let [left, right, weight] = parts.as_slice() else {
        return None;
    };
    let weight = weight.trim();
    let fraction = if let Some(p) = weight.strip_suffix('%') {
        p.trim().parse::<f32>().ok()? / 100.0
    } else {
        weight.parse::<f32>().ok()?
    };
    fraction
        .is_finite()
        .then_some((left.trim(), right.trim(), fraction.clamp(0.0, 1.0)))
}

pub(super) fn image(value: &str, context: Option<Context>) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    if lower.contains("sibling-") {
        let sample = super::math::image_with_siblings(value, (1, 1))?;
        if sample != value {
            image(&sample, context)?;
            return Some(value.to_owned());
        }
    }
    if lower.starts_with("light-dark(") {
        let [light, dark] = scheme_images(value)?;
        let light = image(light, context)?;
        let dark = image(dark, context)?;
        return Some(if let Some(context) = context {
            let selected = if context.dark { dark } else { light };
            if selected == "none" { "image(rgba(0, 0, 0, 0))".into() } else { selected }
        } else {
            format!("light-dark({light}, {dark})")
        });
    }
    if lower.starts_with("-webkit-cross-fade(") {
        let (a, b, weight) = cross_fade(value)?;
        return Some(format!(
            "-webkit-cross-fade({}, {}, {weight})",
            image(a, context)?,
            image(b, context)?
        ));
    }
    if let Some(color) = lower
        .strip_prefix("image(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let color = color.trim();
        let value = gradient::color_text(color, context)?;
        return Some(format!("image({value})"));
    }
    if lower == "none" {
        return Some(lower);
    }
    if lower.starts_with("url(") {
        return url(value, context);
    }
    if lower.starts_with("image-set(") || lower.starts_with("-webkit-image-set(") {
        let candidates = image_set(value, context)?;
        let values = candidates
            .into_iter()
            .map(|c| {
                let mut s = format!("{} {}", c.image, c.descriptor);
                if let Some(t) = c.media_type {
                    s.push_str(&format!(" type({})", quoted(&t)))
                }
                s
            })
            .collect::<Vec<_>>();
        return Some(format!("image-set({})", values.join(", ")));
    }
    let gradient = Gradient::parse(&lower, context)?;
    Some(if lower.starts_with("-webkit-") || lower.starts_with("-moz-") {
        value.to_owned()
    } else {
        gradient.css(context)
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColorRamp {
    pub colors: Vec<crate::color::CssColor>,
    pub hints: Vec<(usize, String)>,
    pub space: crate::color::InterpolationSpace,
    pub hue: crate::color::HueDirection,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GradientImage {
    pub ramp: ColorRamp,
    pub layer: crate::BackgroundGradientLayer,
    pub radial: Option<crate::RadialGradientGeometry>,
    pub positions: Vec<Option<String>>,
    pub center: String,
    pub corner: Option<String>,
    pub repeating: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ImageSource {
    CrossFade(Vec<(ImageSource, f32)>),
    Solid([u8; 4]),
    None,
    Url(String, f32),
    Gradient(GradientImage),
}

pub(crate) fn source(item: &str, style: &crate::LayoutStyle) -> Option<ImageSource> {
    let selected = selected_image(item, style.image_device_scale);
    let (item, density) = selected.as_ref().map_or((item, 1.0), |(s, d)| (s.as_str(), *d));
    let current = style.color.unwrap_or(crate::color::BLACK);
    let dark = style.color_scheme_dark;
    let lower = item.to_ascii_lowercase();
    if let Some(pair) = scheme_images(item) {
        let selected = source(pair[usize::from(dark)], style)?;
        return Some(match selected {
            ImageSource::None => ImageSource::Solid([0; 4]),
            source => source,
        });
    }
    if let Some((a, b, weight)) = cross_fade(item) {
        let mut layers = Vec::new();
        for (input, weight) in [(a, 1.0 - weight), (b, weight)] {
            if weight == 0.0 {
                continue;
            }
            match source(input, style)? {
                ImageSource::CrossFade(children) => {
                    layers.extend(children.into_iter().map(|(s, w)| (s, w * weight)))
                }
                image => layers.push((image, weight)),
            }
        }
        return Some(ImageSource::CrossFade(layers));
    }
    Some(if lower == "none" {
        ImageSource::None
    } else if let Some(color) = lower
        .strip_prefix("image(")
        .and_then(|s| s.strip_suffix(')'))
    {
        ImageSource::Solid(crate::color::CssColor::parse(color.trim(), dark, current)?.to_rgba8())
    } else if let Some(url) = decoded_url(item) {
        ImageSource::Url(url.to_string(), density)
    } else {
        ImageSource::Gradient(Gradient::parse(&lower, None)?.paint_data(current, dark)?)
    })
}

pub(crate) fn marker_source(style: &crate::LayoutStyle) -> Option<Box<ImageSource>> {
    let value = style.longhands.as_deref()?.get("list-style-image")?;
    if value == "none" { return None; }
    source(value, style).map(Box::new)
}

pub(super) fn sources(value: &str, style: &crate::LayoutStyle) -> Option<std::sync::Arc<[ImageSource]>> {
    let mut result = Vec::new();
    for item in split_top_level(value, ',') {
        let item = item.trim();
        let source = source(item, style)?;
        result.push(source);
    }
    (!result.iter().all(|s| matches!(s, ImageSource::None))).then(|| result.into())
}

pub(super) fn images(value: &str, context: Option<Context>) -> Option<String> {
    split_top_level(value, ',')
        .into_iter()
        .map(|s| image(s.trim(), context))
        .collect::<Option<Vec<_>>>()
        .map(|list| list.join(", "))
}

pub(crate) fn layer_count(images: Option<&str>) -> usize {
    images.filter(|s| s.contains(',')).map_or(1, |s| split_top_level(s, ',').len().max(1))
}

fn used_layer_list(value: String, count: usize) -> String {
    if count == 1 && !value.contains(',') {
        return value;
    }
    let parts = split_top_level(&value, ',');
    if count == parts.len() || parts.is_empty() {
        return value;
    }
    parts.into_iter().map(str::trim).cycle().take(count).collect::<Vec<_>>().join(", ")
}

pub(super) fn may_use_line_units(text: &str) -> bool {
    text.as_bytes().windows(2).any(|w| w.eq_ignore_ascii_case(b"lh")) || text.contains('\\')
}

pub(crate) fn needs_line_height(style: &crate::LayoutStyle) -> bool {
    style.image_uses_line_units
        || style.before_pseudo.as_deref().is_some_and(|p| p.image_uses_line_units)
        || style.after_pseudo.as_deref().is_some_and(|p| p.image_uses_line_units)
}

pub(crate) fn resolve_line_units(style: &mut crate::LayoutStyle, line: f32, root_line: f32) {
    let values = [
        ("background-image", style.background_image_css.as_deref()),
        ("mask-image", style.mask_image_css.as_deref()),
        ("border-image-source", style.border_image_css.as_deref()),
        ("box-shadow", style.box_shadow_css.as_deref()),
    ];
    let layers = style.image_longhands.iter().flat_map(|map| map.iter())
        .map(|(&name, text)| (name, Some(text.as_str())));
    let pending: Vec<_> = values.into_iter().chain(layers).filter_map(|(name, text)| {
        let text = text.filter(|text| may_use_line_units(text))?;
        let computed = super::math::resolve_line_units(text, line, root_line)?;
        (computed != text).then_some((name, computed))
    }).collect();
    for (name, text) in pending { super::apply_resolved_value(style, name, &text); }
}

fn may_use_container_units(text: &str) -> bool {
    text.as_bytes().windows(2).any(|w| w.eq_ignore_ascii_case(b"cq")) || text.contains('\\')
}

pub(crate) fn needs_container_bases(style: &crate::LayoutStyle) -> bool {
    [(style.background_images.is_some(), &style.background_image_css),
        (style.mask_images.is_some(), &style.mask_image_css),
        (style.border_image.is_some(), &style.border_image_css)]
        .into_iter().any(|(has_image, css)| has_image && css.as_deref().is_some_and(may_use_container_units))
}

pub(crate) fn needs_image_ch(style: &crate::LayoutStyle) -> bool {
    style.background_images.is_some() && style.image_longhands.as_deref().is_some_and(|values| {
        ["background-size", "background-position-x", "background-position-y"].into_iter()
            .filter_map(|name| values.get(name)).any(|value| value.split(|c: char| !c.is_ascii_alphabetic())
                .any(|unit| unit.eq_ignore_ascii_case("ch")))
    })
}

impl GradientImage {
    pub(crate) fn with_container_lengths(&self, bases: Option<[f32; 4]>) -> std::borrow::Cow<'_, Self> {
        use crate::{BackgroundGradientLayer, RadialGradientSize};
        use std::borrow::Cow;

        let Some(bases) = bases else { return Cow::Borrowed(self) };
        let resolve = |value: &mut String| {
            if may_use_container_units(value) {
                if let Some(computed) = super::math::resolve_container_units(value, bases) { *value = computed; }
            }
        };
        let mut gradient = self.clone();
        resolve(&mut gradient.center);
        let stops = match &mut gradient.layer {
            BackgroundGradientLayer::Linear { stop_positions, .. } => stop_positions,
            _ => &mut gradient.positions,
        };
        stops.iter_mut().flatten().for_each(resolve);
        for (_, position) in &mut gradient.ramp.hints { resolve(position); }
        if let Some(RadialGradientSize::Calculated(radii)) = gradient.radial.as_mut().map(|r| &mut r.size) {
            std::sync::Arc::make_mut(radii).iter_mut().for_each(resolve);
        }
        Cow::Owned(gradient)
    }
}

pub(crate) fn computed_properties(
    style: &crate::LayoutStyle,
    root: f32,
    zero_advance: &dyn Fn() -> f32,
    viewport: (f32, f32),
    base: Option<&str>,
    out: &mut std::collections::HashMap<&'static str, String>,
) {
    let context = Some(Context {
        dark: style.color_scheme_dark,
        font: style.font_size.unwrap_or(16.0),
        zero_advance: Some(zero_advance),
        line: &|| crate::inline::used_line_height(style),
        current: style.color.unwrap_or(crate::color::BLACK),
        root,
        viewport,
        base,
    });
    if let Some(value) = style.longhands.as_deref().and_then(|map| map.get("content")) {
        if let Some(css) = super::content::serialize(value, context) { out.insert("content", css); }
    }
    if let Some(value) = style.longhands.as_deref().and_then(|map| map.get("list-style-image")) {
        if let Some(css) = image(value, context) { out.insert("list-style-image", css); }
    }
    if let (Some(position), Some(image), Some(kind)) = (out.get("list-style-position"), out.get("list-style-image"), out.get("list-style-type")) {
        out.insert("list-style", super::list_style::serialize([position, image, kind]));
    }
    if let Some(shape) = style.motion.as_ref().and_then(|motion| motion.shape()) {
        if let Some(computed) = super::shape::Shape::parse(&shape.css(), context) {
            out.insert("offset-path", computed.css());
        }
    }
    out.insert(
        "clip-path",
        if let Some(reference) = &style.clip_reference {
            let specified = reference.css();
            if reference.url.starts_with('#') { specified } else { url(&specified, context).unwrap_or(specified) }
        } else {
            style
                .clip_shape
                .as_ref()
                .and_then(|s| super::shape::Shape::parse(&s.css(), context))
                .map_or_else(|| "none".into(), |s| s.css())
        },
    );
    let backgrounds = layer_count(style.background_image_css.as_deref());
    let masks = layer_count(style.mask_image_css.as_deref());
    for &(name, initial) in super::decoration::INITIAL {
        if name.starts_with("corner-") {
            out.insert(name, super::border_shape::computed_corner(style, name).unwrap_or_else(|| initial.into()));
            continue;
        }
        let raw = style
            .image_longhands
            .as_ref()
            .and_then(|v| v.get(name))
            .map(String::as_str);
        let raw = raw.or_else(|| match name {
            "background-size" => style.background_size_expression.as_deref(),
            _ => None,
        });
        let value = raw.and_then(|v| super::decoration::serialize(name, v, context))
            .unwrap_or_else(|| initial.into());
        let value = if name.starts_with("background-") {
            used_layer_list(value, backgrounds)
        } else if name.starts_with("mask-") && name != "mask-type" {
            used_layer_list(value, masks)
        } else {
            value
        };
        out.insert(name, value);
    }
    if style.image_longhands.as_ref().is_some_and(|map| ["background-position", "background-position-x", "background-position-y"]
        .iter().any(|name| map.contains_key(name))) {
        let x = super::split_top_level(&out["background-position-x"], ',');
        let y = super::split_top_level(&out["background-position-y"], ',');
        let position = x.iter().zip(&y).map(|(x,y)| format!("{} {}", x.trim(), y.trim())).collect::<Vec<_>>().join(", ");
        out.insert("background-position", position);
    }
    for (name, value) in [
        ("background-image", style.background_image_css.as_deref()),
        ("mask-image", style.mask_image_css.as_deref()),
        ("border-image-source", style.border_image_css.as_deref()),
        ("box-shadow", style.box_shadow_css.as_deref()),
    ] {
        out.insert(
            name,
            value
                .and_then(|v| serialize(name, v, context))
                .unwrap_or_else(|| "none".into()),
        );
    }
    if style.box_shadow_css.is_none() {
        if style.box_shadow.is_some() {
            out.insert("box-shadow", style.box_shadows().map(|s| format!("{} {}px {}px {}px {}px{}", s.color.to_css(),
                s.offset_x, s.offset_y, s.blur, s.spread, if s.inset { " inset" } else { "" })).collect::<Vec<_>>().join(", "));
        }
    }
    super::decoration::computed_radii(style, out);
    let border_image = super::image_shorthand::border_text(|key| out.get(key).map(String::as_str));
    out.insert("border-image", border_image);
    for (name, mask) in [("mask", true), ("background", false)] {
        if let Some(value) =
            super::image_shorthand::serialize(mask, |key| out.get(key).map(String::as_str))
        {
            out.insert(name, value);
        }
    }
}

pub(super) fn serialize(name: &str, value: &str, context: Option<Context>) -> Option<String> {
    if name == "cursor" && value.to_ascii_lowercase().contains("image-set(") { return cursor_images(value, context); }
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    ) {
        return Some(lower);
    }
    if super::supports_variable_substitution_syntax(value)
        == super::VariableSubstitutionSyntax::Valid
    {
        return Some(value.into());
    }
    match name {
        "-webkit-border-radius" => super::decoration::radius(name, &lower, context),
        "border-image" => {
            let normalized = super::image_shorthand::border(value)?
                .into_iter()
                .map(|(k, v)| Some((k, serialize(k, &v, context)?)))
                .collect::<Option<std::collections::BTreeMap<_, _>>>()?;
            Some(super::image_shorthand::border_text(|k| {
                normalized.get(k).map(String::as_str)
            }))
        }
        "background" if context.is_none() => super::image_shorthand::specified_background(value),
        "background" | "mask" | "-webkit-mask" => {
            let mask = name != "background";
            let parts = super::image_shorthand::expand(value, mask)?;
            let normalized = parts
                .into_iter()
                .map(|(k, v)| Some((k, serialize(k, &v, context)?)))
                .collect::<Option<std::collections::BTreeMap<_, _>>>()?;
            super::image_shorthand::serialize(mask, |k| normalized.get(k).map(String::as_str))
        }
        "border-image-source" => image(value, context),
        "background-image" | "mask-image" | "-webkit-mask-image" => {
            images(value, context)
        }
        "clip-path" | "-webkit-clip-path" => {
            if lower == "none" {
                Some(lower)
            } else if lower.starts_with("url(") {
                url(value, context)
            } else {
                super::shape::Shape::parse(value, context).map(|s| s.css())
            }
        }
        "border-radius"
        | "border-top-left-radius"
        | "border-top-right-radius"
        | "border-bottom-right-radius"
        | "border-start-start-radius" | "border-start-end-radius" | "border-end-start-radius" | "border-end-end-radius"
        | "border-bottom-left-radius" => super::decoration::radius(name, &lower, context),
        "box-shadow" => super::shadow::serialize(&lower, context),
        "background-color" => gradient::color_text(&lower, context)
            .or_else(|| super::parse_color(&lower).map(|_| value.to_owned())),
        "background-origin" => split_top_level(&lower, ',')
            .iter()
            .map(|s| match s.trim() {
                v @ ("border-box" | "content-box" | "padding-box") => Some(v),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .map(|v| v.join(", ")),
        "shape-outside" => super::decoration::serialize(name, value, context),
        _ => super::decoration::serialize(name, &lower, context),
    }
}

pub(super) const BACKGROUND_SOURCE: u8 = 1;
pub(super) const MASK_SOURCE: u8 = 2;
pub(super) const CLIP_SOURCE: u8 = 4;
pub(super) const BORDER_SOURCE: u8 = 8;

pub(crate) fn inherit_sources(style: &mut crate::LayoutStyle, parent: Option<&crate::LayoutStyle>) {
    let sources = std::mem::take(&mut style.inherited_image_sources);
    if sources & CLIP_SOURCE != 0 {
        style.clip_reference = parent.and_then(|p| p.clip_reference.clone());
        style.clip_path = parent.and_then(|p| p.clip_path.clone());
        style.clip_shape = parent.and_then(|p| p.clip_shape.clone());
    }
    if sources & MASK_SOURCE != 0 {
        style.mask_image_css = parent.and_then(|p| p.mask_image_css.clone());
        style.mask_image = parent.and_then(|p| p.mask_image.clone());
        style.mask_images = parent.and_then(|p| p.mask_images.clone());
    }
    if sources & BORDER_SOURCE != 0 {
        let source = parent.and_then(|p| p.border_image_css.as_deref()).unwrap_or("none");
        super::apply_value(style, "border-image-source", source);
    }
    if sources & BACKGROUND_SOURCE != 0 {
        let source = parent.and_then(|p| p.background_image_css.as_deref()).unwrap_or("none");
        super::apply_value(style, "background-image", source);
    }
}

pub(crate) fn inherit(style: &mut crate::LayoutStyle, parent: &crate::LayoutStyle) {
    super::border_shape::inherit(style, parent);
    let Some(parent) = &parent.image_longhands else {
        return;
    };
    for (&name, value) in parent.iter() {
        let own = style
            .image_longhands
            .as_ref()
            .and_then(|v| v.get(name))
            .map(String::as_str);
        let inherited = matches!(
            name,
            "image-rendering" | "image-orientation" | "clip-rule" | "mask-type"
        );
        if own == Some("inherit") && !name.ends_with("-radius") || (inherited && own.is_none()) {
            std::sync::Arc::make_mut(style.image_longhands.get_or_insert_with(Default::default))
                .insert(name, value.clone());
        }
    }
}

pub(crate) fn blends_background(style: &crate::LayoutStyle) -> bool {
    style.image_longhands.as_ref().and_then(|map| map.get("background-blend-mode"))
        .is_some_and(|list| list.split(',').any(|v| v.trim() != "normal" && v.trim() != "inherit"))
}

pub(super) fn uses_layer_geometry(style: &crate::LayoutStyle) -> bool {
    (style.background_image.is_some() && style.background_repeat != Some((false, false)))
        || style.border_shape.is_some() || style.corner_shapes.is_some() || blends_background(style) || style
        .image_longhands
        .as_ref()
        .and_then(|v| v.get("background-attachment"))
        .is_some_and(|s| s.split(',').any(|v| matches!(v.trim(), "fixed" | "local")))
        || style.image_longhands.as_ref().and_then(|v| v.get("background-clip"))
            .is_some_and(|s| s.contains("border-area"))
        || style
            .image_longhands
            .as_ref()
            .and_then(|v| v.get("background-repeat"))
            .is_some_and(|s| {
                s.split(|c: char| c.is_ascii_whitespace() || c == ',')
                    .any(|s| matches!(s, "space" | "round"))
            })
}

pub(super) fn needs_layer(value: &str, selected: Option<&(String, f32)>) -> bool {
    let (value, density) = selected.map_or((value.trim(), 1.0), |(image, density)| (image.as_str(), *density));
    if density != 1.0 && decoded_url(value).is_some()
        || value.get(..11).is_some_and(|s| s.eq_ignore_ascii_case("light-dark("))
        || value.starts_with("-webkit-cross-fade(")
        || value.starts_with("image(")
        || value.starts_with("repeating-radial-gradient(")
        || value.starts_with("repeating-conic-gradient(")
    {
        return true;
    }
    let Some((kind, body)) = value.split_once('(') else {
        return false;
    };
    let args = super::split_top_level(body.strip_suffix(')').unwrap_or(body), ',');
    let first = args.first().copied().unwrap_or("");
    if kind.ends_with("linear-gradient") {
        return first.contains("to ")
            && (first.contains("top") || first.contains("bottom"))
            && (first.contains("left") || first.contains("right"));
    }
    if !matches!(kind, "radial-gradient" | "conic-gradient") {
        return false;
    }
    (first.contains("at ")
        && super::split_ws_paren(first.split("at ").last().unwrap_or(""))
            .iter()
            .any(|v| {
                !v.ends_with('%') && !matches!(*v, "left" | "right" | "bottom" | "top" | "center")
            }))
        || kind == "radial-gradient"
            && args.iter().any(|s| {
                super::split_ws_paren(s.trim())
                    .iter()
                    .skip(1)
                    .any(|v| !v.ends_with('%') && gradient::length(v, None).is_some())
            })
}
