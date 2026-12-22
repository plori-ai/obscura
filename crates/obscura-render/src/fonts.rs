use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use crate::LayoutStyle;

pub(crate) const INITIAL_FAMILY: &str = "\"Times New Roman\"";

pub(crate) const INITIAL: &[(&str, &str)] = &[
    ("font-style", "normal"), ("font-stretch", "100%"), ("font-kerning", "auto"),
    ("font-feature-settings", "normal"), ("font-variant-caps", "normal"),
    ("font-variant-ligatures", "normal"), ("font-variant-numeric", "normal"),
    ("font-variant-position", "normal"), ("font-variant-east-asian", "normal"),
    ("font-variant-emoji", "normal"), ("font-variant-alternates", "normal"),
    ("font-language-override", "normal"), ("font-size-adjust", "none"),
    ("font-synthesis", "weight style small-caps"), ("font-synthesis-weight", "auto"),
    ("font-synthesis-style", "auto"), ("font-synthesis-small-caps", "auto"), ("font-palette", "normal"),
];

pub(crate) const VARIANTS: &[&str] = &[
    "font-variant-ligatures", "font-variant-caps", "font-variant-alternates", "font-variant-numeric",
    "font-variant-east-asian", "font-variant-position", "font-variant-emoji",
];

pub(crate) fn variants(value: &str) -> Option<Vec<String>> {
    let mut groups = vec![String::new(); VARIANTS.len()];
    if !matches!(value, "normal" | "none") {
        for token in value.split_ascii_whitespace() {
            if matches!(token, "normal" | "none") { return None; }
            let i = VARIANTS.iter().position(|key| specified(key, token).is_some())?;
            if !groups[i].is_empty() { groups[i].push(' '); }
            groups[i].push_str(token);
        }
    } else if value == "none" {
        groups[0] = value.into();
    }
    groups.into_iter().zip(VARIANTS).map(|(value, key)| {
        if value.is_empty() { Some("normal".into()) } else { specified(key, &value) }
    }).collect()
}

pub(crate) fn variant_shorthand<'a>(values: impl Iterator<Item=&'a str>) -> String {
    let value = values.filter(|v| *v != "normal").collect::<Vec<_>>().join(" ");
    if value.is_empty() { "normal".into() } else { value }
}

pub(crate) type Properties = Option<Arc<BTreeMap<&'static str, String>>>;

pub(crate) fn synthetic_weight_allowed(properties: &Properties) -> bool {
    properties.as_ref().and_then(|p| p.get("font-synthesis-weight")).is_none_or(|mode| mode != "none")
}

pub(crate) fn synthetic_platform_weight(requested: u16, matched: u16) -> bool {
    requested > matched.saturating_add(200)
}

#[cfg(feature = "paint")]
pub(crate) fn synthesized_svg_outline(
    database: &usvg::fontdb::Database,
    glyph: &usvg::layout::PositionedGlyph,
    size: f32,
    variations: &[usvg::FontVariation],
    optical_sizing: usvg::FontOpticalSizing,
) -> Option<tiny_skia::Path> {
    use cosmic_text::ttf_parser::{Face, Tag};
    use swash::zeno::{Command, Point};
    use tiny_skia::{PathBuilder, PathSegment};

    let requested = glyph.synthetic_weight()?;
    database.with_face_data(glyph.font, |data, index| {
        let mut face = Face::parse(data, index).ok()?;
        let weight = Tag::from_bytes(b"wght");
        if face.variation_axes().into_iter().any(|axis| axis.tag == weight && axis.max_value >= f32::from(requested)) {
            return None;
        }
        let optical_size = Tag::from_bytes(b"opsz");
        if optical_sizing == usvg::FontOpticalSizing::Auto {
            face.set_variation(optical_size, glyph.font_size());
        }
        for variation in variations {
            face.set_variation(Tag::from_bytes(&variation.tag), variation.value);
        }
        let mut outline = crate::canvas::GlyphPath {
            builder: PathBuilder::new(), x: 0.0, y: 0.0, scale: size / f32::from(face.units_per_em()),
        };
        face.outline_glyph(glyph.id, &mut outline)?;
        let outline = outline.builder.finish()?;
        let point = |p: tiny_skia::Point| Point::new(p.x, -p.y);
        let outline: Vec<_> = outline.segments().map(|segment| match segment {
            PathSegment::MoveTo(p) => Command::MoveTo(point(p)),
            PathSegment::LineTo(p) => Command::LineTo(point(p)),
            PathSegment::QuadTo(a, b) => Command::QuadTo(point(a), point(b)),
            PathSegment::CubicTo(a, b, c) => Command::CurveTo(point(a), point(b), point(c)),
            PathSegment::Close => Command::Close,
        }).collect();
        let mut expanded = Vec::new();
        cosmic_text::embolden_outline(&outline, size, &mut expanded);
        let mut builder = PathBuilder::new();
        for edge in expanded {
            match edge {
                Command::MoveTo(p) => builder.move_to(p.x, p.y),
                Command::LineTo(p) => builder.line_to(p.x, p.y),
                Command::QuadTo(a, b) => builder.quad_to(a.x, a.y, b.x, b.y),
                Command::CurveTo(a, b, c) => builder.cubic_to(a.x, a.y, b.x, b.y, c.x, c.y),
                Command::Close => builder.close(),
            }
        }
        builder.finish()
    }).flatten()
}

pub(crate) fn descriptor(name: &str) -> Option<(&'static str, &'static str)> {
    let name = if name == "font-width" { "font-stretch" } else { name };
    INITIAL.iter().copied().find(|(n, _)| *n == name)
}

pub(crate) fn width(value: &str) -> Option<f32> {
    Some(match value {
        "ultra-condensed" => 50., "extra-condensed" => 62.5, "condensed" => 75.,
        "semi-condensed" => 87.5, "normal" => 100., "semi-expanded" => 112.5,
        "expanded" => 125., "extra-expanded" => 150., "ultra-expanded" => 200.,
        _ => {
            if let Some(n) = value.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()) {
                return (n >= 0.).then_some(n);
            }
            let (n, percent) = crate::color::opacity(value)?;
            if !percent || (n < 0. && !value.contains('(')) { return None; }
            n.max(0.) * 100.
        }
    })
}

pub(crate) fn tags(value: &str) -> Option<BTreeMap<[u8; 4], u32>> {
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let mut result = BTreeMap::new();
    loop {
        let token = parser.expect_string_cloned().ok()?;
        let tag: [u8; 4] = token.as_bytes().try_into().ok()?;
        if !tag.iter().all(|b| (32..=126).contains(b)) { return None; }
        let n = if parser.try_parse(|p| p.expect_ident_matching("off")).is_ok() { 0 }
            else if parser.try_parse(|p| p.expect_ident_matching("on")).is_ok() { 1 }
            else if let Ok(n) = parser.try_parse(|p| p.expect_integer()) { u32::try_from(n).ok()? }
            else { 1 };
        result.insert(tag, n);
        if parser.is_exhausted() { return Some(result); }
        parser.expect_comma().ok()?;
    }
}

pub(crate) type UnicodeRanges = Option<Arc<[(u32, u32)]>>;

pub(crate) fn ranges(value: &str) -> UnicodeRanges {
    let mut input = cssparser::ParserInput::new(value);
    let ranges = cssparser::Parser::new(&mut input).parse_comma_separated::<_, _, ()>(|p| {
        let range = cssparser::UnicodeRange::parse(p)?;
        Ok((range.start, range.end))
    }).ok()?;
    if ranges.contains(&(0, 0x10ffff)) { None } else { Some(ranges.into()) }
}

pub(crate) fn covers(ranges: &UnicodeRanges, ch: char) -> bool {
    ranges.as_ref().is_none_or(|ranges| ranges.iter().any(|&(a, b)| (a..=b).contains(&(ch as u32))))
}

pub(crate) struct FontSource {
    css: String,
    pub(crate) url: Option<String>,
    #[cfg(feature = "paint")]
    pub(crate) local: Option<String>,
}

pub(crate) fn sources(value: &str) -> Vec<FontSource> {
    crate::style::split_top_level(value, ',').into_iter().filter_map(|entry| {
        let mut input = cssparser::ParserInput::new(entry.trim());
        let mut p = cssparser::Parser::new(&mut input);
        if p.try_parse(|p| p.expect_function_matching("local")).is_ok() {
            let name: String = p.parse_nested_block::<_, _, ()>(|p| {
                if let Ok(s) = p.try_parse(|p| p.expect_string_cloned()) { return Ok(s.to_string()); }
                let mut words = Vec::new();
                while !p.is_exhausted() { words.push(p.expect_ident_cloned()?.to_string()); }
                let name = words.join(" ");
                if name.is_empty() || matches!(name.to_ascii_lowercase().as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default") {
                    return Err(p.new_custom_error(()));
                }
                Ok(name)
            }).ok()?;
            let mut css = String::from("local(");
            cssparser::serialize_string(&name, &mut css).ok()?;
            css.push(')');
            return p.is_exhausted().then_some(FontSource { css, url: None, #[cfg(feature = "paint")] local: Some(name) });
        }
        let url = p.expect_url().ok()?.to_string();
        let mut css = String::from("url(");
        cssparser::serialize_string(&url, &mut css).ok()?;
        css.push(')');
        if p.try_parse(|p| p.expect_function_matching("format")).is_ok() {
            let fmt = p.parse_nested_block::<_, _, ()>(|p| Ok(p.expect_ident_or_string()?.to_ascii_lowercase())).ok()?;
            let base = fmt.strip_suffix("-variations").unwrap_or(&fmt);
            if !matches!(base, "truetype" | "opentype" | "woff" | "woff2" | "collection" | "svg" | "embedded-opentype") { return None; }
            css.push_str(&format!(" format(\"{fmt}\")"));
        }
        if p.try_parse(|p| p.expect_function_matching("tech")).is_ok() {
            let tech = p.parse_nested_block::<_, _, ()>(|p| p.parse_comma_separated(|p| {
                let name = p.expect_ident_cloned()?.to_ascii_lowercase();
                if !matches!(name.as_str(), "features-opentype" | "features-aat" | "features-graphite" | "color-colrv0" | "color-colrv1" | "color-svg" | "color-sbix" | "color-cbdt" | "variations" | "palettes" | "incremental") {
                    return Err(p.new_custom_error(()));
                }
                Ok(name)
            })).ok()?;
            css.push_str(&format!(" tech({})", tech.join(", ")));
        }
        p.is_exhausted().then_some(FontSource { css, url: Some(url), #[cfg(feature = "paint")] local: None })
    }).collect()
}

pub(crate) fn source_css(value: &str) -> Option<String> {
    let entries = sources(value);
    (!entries.is_empty()).then(|| entries.into_iter().map(|s| s.css).collect::<Vec<_>>().join(", "))
}

fn palette(value: &str, computed: bool, depth: usize) -> Option<String> {
    if depth >= 48 { return None; }
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    if let Ok(keyword) = parser.try_parse(|p| p.expect_ident_cloned()) {
        if !parser.is_exhausted() { return None; }
        if keyword.starts_with("--") { return Some(keyword.to_string()); }
        let lower = keyword.to_ascii_lowercase();
        return matches!(lower.as_str(), "normal" | "light" | "dark").then_some(lower);
    }
    let (function, body) = value.split_once('(')?;
    if !function.eq_ignore_ascii_case("palette-mix") { return None; }
    let parts = crate::style::split_top_level(body.strip_suffix(')')?, ',');
    let [method, first, second] = parts.as_slice() else { return None };
    let method = method.trim().to_ascii_lowercase();
    let words = method.split_ascii_whitespace().collect::<Vec<_>>();
    if words.first() != Some(&"in") { return None; }
    let space = *words.get(1)?;
    crate::color::InterpolationSpace::parse(space)?;
    let modifier = match &words[2..] {
        [] => "",
        [hue @ ("shorter" | "longer" | "increasing" | "decreasing"), "hue"] if matches!(space, "hsl" | "hwb" | "lch" | "oklch") => *hue,
        _ => return None,
    };
    let entry = |stop: &str| -> Option<(String, Option<(f32, bool)>)> {
        let tokens = crate::style::split_ws_paren(stop.trim());
        let percent = |s: &str| crate::color::opacity(s).and_then(|(v, percent)|
            (percent && (0.0..=1.0).contains(&v)).then_some((v, !computed && s.contains('('))));
        match tokens.as_slice() {
            [name] => Some((palette(name, computed, depth + 1)?, None)),
            [a, b] => if let Some(n) = percent(a) { Some((palette(b, computed, depth + 1)?, Some(n))) }
                else { Some((palette(a, computed, depth + 1)?, Some(percent(b)?))) },
            _ => None,
        }
    };
    let (mut a, aw) = entry(first)?;
    let (mut b, bw) = entry(second)?;
    let (wa, ca) = aw.unwrap_or((1. - bw.unwrap_or((0.5, false)).0, false));
    let (wb, cb) = bw.unwrap_or((1. - wa, false));
    if wa + wb == 0. { return None; }
    let complementary = (wa + wb - 1.).abs() < f32::EPSILON && !ca && !cb;
    let weight = |n: f32, calc: bool| {
        let text = format!("{}%", crate::color::number(n * 100.));
        if calc { format!(" calc({text})") } else { format!(" {text}") }
    };
    if aw.is_some() && (!complementary || wa != 0.5) || aw.is_none() && !cb && wa != 0.5 { a.push_str(&weight(wa, ca)); }
    if bw.is_some() && !complementary { b.push_str(&weight(wb, cb)); }
    let space = if space == "xyz" { "xyz-d65" } else { space };
    let hue = if matches!(modifier, "" | "shorter") { String::new() } else { format!(" {modifier} hue") };
    Some(format!("palette-mix(in {space}{hue}, {a}, {b})"))
}

pub(crate) fn specified(name: &str, value: &str) -> Option<String> {
    let (name, initial) = descriptor(name)?;
    let lower = value.trim().to_ascii_lowercase();
    let words = lower.as_str();
    let one = |choices: &str| choices.split_whitespace().any(|word| word == words).then_some(lower.clone());
    let ordered = |groups: &[&str]| crate::style::ordered_keywords(value, initial, groups);
    match name {
        "font-variant-east-asian" => ordered(&["jis78 jis83 jis90 jis04 simplified traditional", "full-width proportional-width", "ruby"]),
        "font-variant-numeric" => ordered(&["lining-nums oldstyle-nums", "proportional-nums tabular-nums", "diagonal-fractions stacked-fractions", "ordinal", "slashed-zero"]),
        "font-variant-ligatures" if words == "none" => Some(lower),
        "font-variant-ligatures" => ordered(&["common-ligatures no-common-ligatures", "discretionary-ligatures no-discretionary-ligatures", "historical-ligatures no-historical-ligatures", "contextual no-contextual"]),
        "font-variant-caps" => one("normal small-caps all-small-caps petite-caps all-petite-caps unicase titling-caps"),
        "font-variant-position" => one("normal super sub"),
        "font-variant-emoji" => one("normal text emoji unicode"),
        "font-variant-alternates" => crate::font_feature_values::specified(value),
        "font-synthesis" => crate::style::ordered_keywords(value, "none", &["weight", "style", "small-caps"]),
        "font-synthesis-weight" | "font-synthesis-style" | "font-synthesis-small-caps" => one("auto none"),
        "font-kerning" => one("auto normal none"),
        "font-stretch" => {
            width(words)?;
            crate::style::specified_math_value(name, words)
        }
        "font-style" => {
            if let Some(v) = one("normal italic oblique") { return Some(v); }
            let angle = crate::style::angle_degrees(words.strip_prefix("oblique " )?.trim())?;
            (-90.0..=90.0).contains(&angle).then(|| format!("oblique {angle}deg"))
        }
        "font-feature-settings" if words != "normal" => {
            let mut values = Vec::new();
            for (tag, n) in tags(value)? {
                let mut text = String::new();
                cssparser::serialize_string(std::str::from_utf8(&tag).ok()?, &mut text).ok()?;
                if n != 1 { text.push_str(&format!(" {n}")); }
                values.push(text);
            }
            Some(values.join(", "))
        }
        "font-language-override" if words != "normal" => {
            let mut input = cssparser::ParserInput::new(value);
            let mut p = cssparser::Parser::new(&mut input);
            let tag = p.expect_string_cloned().ok()?;
            if !p.is_exhausted() || !(1..=4).contains(&tag.len()) || !tag.bytes().all(|b| (32..=126).contains(&b)) { return None; }
            let mut text = String::new();
            cssparser::serialize_string(&tag, &mut text).ok()?;
            Some(text)
        }
        "font-size-adjust" if words != "none" => {
            if words == "from-font" { return Some(lower); }
            let n = words.parse::<f32>().ok()?;
            (n.is_finite() && n >= 0.).then(|| n.to_string())
        }
        "font-palette" => palette(value, false, 0),
        _ => (words == initial).then_some(lower),
    }
}

pub(crate) fn set(style: &mut LayoutStyle, name: &str, value: &str) {
    let Some((key, initial)) = descriptor(name) else { return };
    let lower = value.trim().to_ascii_lowercase();
    if key == "font-synthesis" {
        let wide = matches!(lower.as_str(), "initial" | "unset" | "inherit" | "revert" | "revert-layer");
        if !wide && specified(key, value).is_none() { return; }
        for (longhand, keyword) in SYNTHESIS {
            let component = if wide { &lower } else if lower.split_ascii_whitespace().any(|v| v == keyword) { "auto" } else { "none" };
            set(style, longhand, component);
        }
        return;
    }
    let parsed = match lower.as_str() {
        "inherit" | "unset" | "revert" | "revert-layer" => {
            if let Some(fields) = &mut style.font_properties { Arc::make_mut(fields).remove(key); }
            if key == "font-style" { style.font_style_italic = None; }
            return;
        }
        "initial" => initial.to_string(),
        _ => {
            let Some(mut parsed) = specified(name, value) else { return };
            if key == "font-palette" { parsed = palette(value, true, 0).unwrap_or(parsed); }
            if key == "font-stretch" {
                if !crate::color::context_dependent(&parsed) {
                    let Some(n) = width(&parsed) else { return };
                    parsed = format!("{n}%");
                }
            }
            parsed
        }
    };
    if key == "font-style" { style.font_style_italic = Some(parsed != "normal"); }
    if style.font_properties.as_ref().and_then(|fields| fields.get(key)) != Some(&parsed) {
        Arc::make_mut(style.font_properties.get_or_insert_with(Default::default)).insert(key, parsed);
    }
}

pub(crate) fn resolve_width(style: &mut LayoutStyle, lengths: crate::color::ColorLengths) {
    let Some(fields) = style.font_properties.as_mut() else { return; };
    if let Some(value) = fields.get("font-stretch").filter(|v| v.contains('(')) {
        if let Some((n, true)) = crate::color::numeric_in(value, lengths) {
            Arc::make_mut(fields).insert("font-stretch", format!("{}%", n.max(0.) * 100.));
        }
    }
}

pub(crate) fn inherit(style: &mut LayoutStyle, parent: &Properties) {
    if let Some(parent) = parent {
        match &mut style.font_properties {
            None => style.font_properties = Some(parent.clone()),
            Some(fields) if !Arc::ptr_eq(fields, parent) && parent.keys().any(|k| !fields.contains_key(k)) => {
                let fields = Arc::make_mut(fields);
                for (&k, v) in parent.iter() {
                    fields.entry(k).or_insert_with(|| v.clone());
                }
            }
            _ => {}
        }
    }
}

const SYNTHESIS: [(&str, &str); 3] = [
    ("font-synthesis-weight", "weight"), ("font-synthesis-style", "style"), ("font-synthesis-small-caps", "small-caps")
];

pub(crate) fn synthesis(fields: &Properties) -> String {
    let value = SYNTHESIS.iter().filter_map(|(key, word)| {
        let mode = fields.as_ref().and_then(|f| f.get(key));
        (mode.map(String::as_str) != Some("none")).then_some(*word)
    }).collect::<Vec<_>>().join(" ");
    if value.is_empty() { "none".into() } else { value }
}

fn reset_by_font(key: &str) -> bool {
    !key.starts_with("font-synthesis") && key != "font-palette"
}

pub(crate) fn reset(style: &mut LayoutStyle, inherit: bool) {
    static INITIAL_FIELDS: OnceLock<Arc<BTreeMap<&'static str, String>>> = OnceLock::new();
    let previous = style.font_properties.take();
    if !inherit {
        style.font_properties = Some(INITIAL_FIELDS.get_or_init(|| Arc::new(INITIAL.iter()
            .filter(|(key, _)| reset_by_font(key))
            .map(|&(key, value)| (key, value.to_string())).collect())).clone());
    }
    if let Some(previous) = previous {
        for (&key, value) in previous.iter().filter(|(key, _)| !reset_by_font(key)) {
            Arc::make_mut(style.font_properties.get_or_insert_with(Default::default)).insert(key, value.clone());
        }
    }
}

#[cfg(feature = "paint")]
pub(crate) fn set_shaping_language(features: &mut cosmic_text::FontFeatures, value: &str) {
    let mut input = cssparser::ParserInput::new(value);
    let mut parser = cssparser::Parser::new(&mut input);
    let Ok(tag) = parser.expect_string_cloned() else { return; };
    let tag = tag.trim_end_matches(' ');
    if (1..=4).contains(&tag.len()) && tag.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        features.language = format!("x-hbot{tag}").parse().ok();
    }
}

#[cfg(feature = "paint")]
pub(crate) fn shaping_features(style: &LayoutStyle) -> Option<Arc<cosmic_text::FontFeatures>> {
    use cosmic_text::{FontFeatures, FeatureTag};
    let fields = style.font_properties.as_ref()?;
    let mut features = FontFeatures::new();
    if let Some(value) = fields.get("font-language-override") {
        set_shaping_language(&mut features, value);
    }
    for (key, value) in fields.iter().filter(|(name, _)| **name != "font-feature-settings") {
        for word in value.split_whitespace() {
            let (list, n): (&[&[u8;4]], u32) = match (*key, word) {
                ("font-kerning", "none") => (&[b"kern"], 0),
                ("font-kerning", "normal") => (&[b"kern"], 1),
                (_, "small-caps") if *key == "font-variant-caps" => (&[b"smcp"],1),
                (_, "all-small-caps") => (&[b"smcp",b"c2sc"],1),
                (_, "petite-caps") => (&[b"pcap"],1), (_, "all-petite-caps") => (&[b"pcap",b"c2pc"],1),
                (_, "unicase") => (&[b"unic"],1), (_, "titling-caps") => (&[b"titl"],1),
                (_, "jis78") => (&[b"jp78"],1), (_, "jis83") => (&[b"jp83"],1), (_, "jis90") => (&[b"jp90"],1),
                (_, "jis04") => (&[b"jp04"],1), (_, "simplified") => (&[b"smpl"],1), (_, "traditional") => (&[b"trad"],1),
                (_, "full-width") => (&[b"fwid"],1), (_, "proportional-width") => (&[b"pwid"],1), (_, "ruby") => (&[b"ruby"],1),
                (_, "lining-nums") => (&[b"lnum"],1), (_, "oldstyle-nums") => (&[b"onum"],1),
                (_, "proportional-nums") => (&[b"pnum"],1), (_, "tabular-nums") => (&[b"tnum"],1),
                (_, "ordinal") => (&[b"ordn"],1), (_, "slashed-zero") => (&[b"zero"],1),
                (_, "diagonal-fractions") => (&[b"frac"],1), (_, "stacked-fractions") => (&[b"afrc"],1),
                (_, "historical-forms") => (&[b"hist"],1), (_, "sub") => (&[b"subs"],1), (_, "super") => (&[b"sups"],1),
                ("font-variant-ligatures", "none") => (&[b"liga",b"clig",b"dlig",b"hlig",b"calt"],0),
                (_, "common-ligatures" | "no-common-ligatures") => (&[b"liga",b"clig"], u32::from(!word.starts_with("no-"))),
                (_, "discretionary-ligatures" | "no-discretionary-ligatures") => (&[b"dlig"], u32::from(!word.starts_with("no-"))),
                (_, "historical-ligatures" | "no-historical-ligatures") => (&[b"hlig"], u32::from(!word.starts_with("no-"))),
                (_, "contextual" | "no-contextual") => (&[b"calt"], u32::from(!word.starts_with("no-"))),
                _ => continue,
            };
            for tag in list { features.set(FeatureTag::new(tag), n); }
        }
    }
    if let Some(named) = &style.named_font_features {
        for (tag, value) in named.iter() { features.set(FeatureTag::new(tag), *value); }
    }
    if let Some(authored) = fields.get("font-feature-settings").and_then(|v| tags(v)) {
        for (tag, n) in authored { features.set(FeatureTag::new(&tag), n); }
    }
    (!features.features.is_empty() || features.language.is_some()).then(|| Arc::new(features))
}
