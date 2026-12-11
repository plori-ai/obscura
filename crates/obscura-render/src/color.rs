pub(crate) mod attributes;
mod line_ink;
pub(crate) use line_ink::{computed_line_ink, inherit_line_inks, inherit_specified_line_ink, line_ink, line_ink_index,
    parse_line_ink, set_line_ink, specified_line_ink, store_line_ink, InkOperation, LineInk, LineInks};
use color::{DynamicColor, Flags, Missing};
pub use color::{ColorSpaceTag as ColorSpace, HueDirection};
use cssparser::{Parser, ParserInput, ParseError, ToCss, Token};

type ResultAt<'i, T> = Result<T, ParseError<'i, ()>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CssColor {
    Rgba([u8; 4]),
    Legacy(DynamicColor),
    Space(DynamicColor),
    LinearDisplayP3(DynamicColor),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpolationSpace {
    Predefined(ColorSpace),
    LinearDisplayP3,
}

impl From<ColorSpace> for InterpolationSpace {
    fn from(tag: ColorSpace) -> Self { Self::Predefined(tag) }
}

impl InterpolationSpace {
    pub fn parse(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case("display-p3-linear") { return Some(Self::LinearDisplayP3); }
        space(&name.to_ascii_lowercase()).map(Self::Predefined)
    }

    fn tag(self) -> ColorSpace {
        match self { Self::LinearDisplayP3 => ColorSpace::DisplayP3, Self::Predefined(tag) => tag }
    }
}

fn transfer(mut color: DynamicColor, from: ColorSpace, to: ColorSpace) -> DynamicColor {
    let [r, g, b, _] = color.components;
    color.components[..3].copy_from_slice(&from.convert(to, [r, g, b]));
    color
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorLengths {
    pub em: f32,
    pub rem: f32,
    pub ch: f32,
    pub line: (f32, f32),
    pub container: [f32; 2],
    pub viewport: [f32; 2],
    pub siblings: [u32; 2],
}

impl Default for ColorLengths {
    fn default() -> Self { Self { em: 16., rem: 16., ch: 8., line: (16., 16.), container: [0.; 2], viewport: [0.; 2], siblings: [1; 2] } }
}

#[derive(Default)]
pub(crate) struct ColorDependencies {
    pub relative: bool,
    pub ch: bool,
    pub lh: bool,
    pub rlh: bool,
    pub siblings: bool,
}

impl ColorDependencies {
    fn include(&mut self, value: &str) {
        if !value.contains('(') { return; }
        let mut input = ParserInput::new(value);
        self.read(&mut Parser::new(&mut input), 0);
    }

    fn read(&mut self, p: &mut Parser, depth: u8) {
        if depth > 48 { return; }
        while let Ok(token) = p.next() {
            match token {
                Token::Dimension { unit, .. } => {
                    self.relative |= crate::style::math::relative_length_unit(unit);
                    self.ch |= unit.eq_ignore_ascii_case("ch");
                    self.lh |= unit.eq_ignore_ascii_case("lh");
                    self.rlh |= unit.eq_ignore_ascii_case("rlh");
                }
                Token::Function(name) => {
                    self.siblings |= name.eq_ignore_ascii_case("sibling-index") || name.eq_ignore_ascii_case("sibling-count");
                    let _ = p.parse_nested_block(|inner| -> ResultAt<()> { self.read(inner, depth + 1); Ok(()) });
                }
                Token::ParenthesisBlock => {
                    let _ = p.parse_nested_block(|inner| -> ResultAt<()> { self.read(inner, depth + 1); Ok(()) });
                }
                _ => {}
            }
        }
    }

    pub fn for_style(style: &crate::LayoutStyle) -> Self {
        let mut needs = Self::default();
        let width = style.font_properties.as_ref().and_then(|v| v.get("font-stretch")).map(String::as_str);
        for value in [style.background_ink_source.as_deref(), style.foreground_source.as_deref(), style.variation_source.as_deref(), width].into_iter().flatten() {
            needs.include(value);
        }
        if let Some(inks) = style.line_inks.as_deref() {
            for ink in inks {
                ink.dependencies(&mut needs);
            }
        }
        needs
    }
}

pub(crate) fn context_dependent(value: &str) -> bool {
    let mut needs = ColorDependencies::default();
    needs.include(value);
    needs.relative || needs.siblings
}

fn hue_index(space: ColorSpace) -> Option<usize> {
    match space {
        ColorSpace::Hsl | ColorSpace::Hwb => Some(0),
        ColorSpace::Lch | ColorSpace::Oklch => Some(2),
        _ => None,
    }
}

fn polar_srgb(source: DynamicColor) -> [f32; 3] {
    let [x, y, z, _] = source.components;
    if !matches!(source.cs, ColorSpace::Lab | ColorSpace::Lch) {
        return source.cs.convert(ColorSpace::Srgb, [x, y, z]);
    }
    let [l, a, b] = source.cs.convert(ColorSpace::Lab, [x, y, z]);
    let fy = (l + 16.) / 116.;
    let inverse = |t: f32| if t <= 24. / 116. { (108. / 841.) * (t - 16. / 116.) } else { t * t * t };
    // Chromium's gfx::LabToXYZD50 uses the ICC D50 white point.
    let xyz = [0.9642 * inverse(fy + a / 500.), inverse(fy), 0.8251 * inverse(fy - b / 200.)];
    ColorSpace::XyzD50.convert(ColorSpace::Srgb, xyz)
}

fn converted_color(source: DynamicColor, space: ColorSpace) -> DynamicColor {
    let mut color = source.convert(space);
    if source.cs == space { return color; }
    let Some(hue) = hue_index(space) else { return color };
    let carried = hue_index(source.cs).is_some_and(|index| source.flags.missing().contains(index));
    // Blink color.cc uses kAchromaticChromaThreshold for LCH/OKLCH and exact grey for HSL/HWB, unlike the CSS Color 4 epsilon table.
    const ACHROMATIC_CHROMA_THRESHOLD: f32 = 0.02;
    let powerless = if hue == 2 {
        if !carried && color.flags.missing().contains(hue) {
            let [a,b,c,_] = source.components;
            color.components[hue] = source.cs.convert(space, [a,b,c])[hue];
        }
        color.components[1] <= ACHROMATIC_CHROMA_THRESHOLD
    } else {
        let [r, g, b] = polar_srgb(source);
        let min = r.min(g).min(b);
        let max = r.max(g).max(b);
        let delta = max - min;
        let light = min.midpoint(max);
        let saturation = if light == 0. || light == 1. { 0. } else { (max - light) / light.min(1. - light) };
        let angle = if delta == 0. { 0. } else if r == max { (g - b) / delta }
            else if g == max { (b - r) / delta + 2. } else { (r - g) / delta + 4. };
        let hsl = space == ColorSpace::Hsl;
        let adjusted = angle * 60. + if hsl && saturation < 0. { 180. } else { 0. };
        color.components[0] = if carried { 0. } else { adjusted.rem_euclid(360.) };
        if hsl {
            if !color.flags.missing().contains(1) { color.components[1] = saturation.abs() * 100.; }
            if !color.flags.missing().contains(2) { color.components[2] = light * 100.; }
            saturation == 0.
        } else {
            let black = 1. - max;
            if !color.flags.missing().contains(1) { color.components[1] = min * 100.; }
            if !color.flags.missing().contains(2) { color.components[2] = black * 100.; }
            min + black >= 1.
        }
    };
    let mut missing = color.flags.missing() & !Missing::single(hue);
    if carried || powerless { missing.insert(hue); }
    color.flags.set_missing(missing);
    color
}

impl CssColor {
    pub fn parse(value: &str, dark: bool, current: Self) -> Option<Self> {
        Self::parse_declaration(value, dark, current).map(|(color, _)| color)
    }

    pub(crate) fn parse_declaration(value: &str, dark: bool, current: Self) -> Option<(Self, bool)> {
        Self::parse_contextual(value, dark, current, ColorLengths::default())
    }

    fn parse_contextual(value: &str, dark: bool, current: Self, lengths: ColorLengths) -> Option<(Self, bool)> {
        if value.contains('(') && crate::style::has_invalid_supports_value_syntax(value) { return None; }
        let mut input = ParserInput::new(value);
        let mut parser = Parser::new(&mut input);
        let mut context = Context {dark, current, lengths, uses_current: false};
        let color = parser.parse_entirely(|p| parse(p, &mut context, 0)).ok()?;
        Some((color, context.uses_current || context_dependent(value)))
    }

    fn dynamic(self) -> DynamicColor {
        match self {
            Self::Rgba(bytes) => DynamicColor {
                cs: ColorSpace::Srgb,
                components: bytes.map(|v| f32::from(v) / 255.0),
                flags: Flags::default(),
            },
            Self::Space(color) | Self::Legacy(color) => color,
            Self::LinearDisplayP3(color) => transfer(color, ColorSpace::LinearSrgb, ColorSpace::Srgb),
        }
    }

    fn in_space(self, space: InterpolationSpace) -> DynamicColor {
        if let (Self::LinearDisplayP3(color), InterpolationSpace::LinearDisplayP3) = (self, space) { return color; }
        let mut source = self.dynamic();
        if matches!(source.cs, ColorSpace::Lab | ColorSpace::Oklab)
            && !matches!(space.tag(), ColorSpace::Lab | ColorSpace::Oklab) {
            source.flags.set_missing(source.flags.missing() & !(Missing::single(1) | Missing::single(2)));
        }
        let color = converted_color(source, space.tag());
        match space {
            InterpolationSpace::Predefined(_) => color,
            InterpolationSpace::LinearDisplayP3 => transfer(color, ColorSpace::Srgb, ColorSpace::LinearSrgb),
        }
    }

    pub fn channels(self) -> (InterpolationSpace, [Option<f32>; 4]) {
        let (space, color) = match self {
            Self::LinearDisplayP3(color) => (InterpolationSpace::LinearDisplayP3, color),
            _ => { let color = self.dynamic(); (color.cs.into(), color) }
        };
        (space, std::array::from_fn(|i| (!color.flags.missing().contains(i)).then_some(color.components[i])))
    }

    pub fn is_legacy(self) -> bool { matches!(self, Self::Rgba(_) | Self::Legacy(_)) }

    pub fn to_rgba8(self) -> [u8; 4] {
        match self {
            Self::Rgba(bytes) => bytes,
            Self::Legacy(color) if color.cs == ColorSpace::Hwb => {
                let [h, w, b, a] = color.components.map(f64::from);
                let (w, b) = (w / 100., b / 100.);
                let rgb = if w + b >= 1. { [w / (w + b); 3] } else {
                    [0., 8., 4.].map(|n| {
                        let k = (n + h / 30.).rem_euclid(12.);
                        let pure = 0.5 - 0.5 * (k - 3.).min(9. - k).clamp(-1., 1.);
                        pure * (1. - w - b) + w
                    })
                };
                let [r, g, b] = rgb.map(|n| byte(n as f32));
                [r, g, b, byte(a as f32)]
            }
            Self::Legacy(color) if color.cs == ColorSpace::Hsl => {
                let [h, s, l, a] = color.components;
                crate::style::hsl_to_rgba(h, s / 100., l / 100., byte(a))
            }
            _ => self.dynamic().convert(ColorSpace::Srgb).components.map(byte),
        }
    }

    pub(crate) fn srgb_components(self) -> [f32; 4] {
        self.dynamic().convert(ColorSpace::Srgb).components
    }

    pub fn interpolator(self, other: Self, space: impl Into<InterpolationSpace>, hue: HueDirection) -> impl Fn(f32) -> Self {
        let space = space.into();
        let mut a = self.in_space(space);
        let mut b = other.in_space(space);
        for i in 0..4 {
            if a.flags.missing().contains(i) != b.flags.missing().contains(i) {
                let (missing, present) = if a.flags.missing().contains(i) { (&mut a, &b) } else { (&mut b, &a) };
                missing.components[i] = present.components[i];
                missing.flags.set_missing(missing.flags.missing() & !Missing::single(i));
            }
        }
        let curve = a.interpolate(b, space.tag(), hue);
        move |t| match space {
            InterpolationSpace::LinearDisplayP3 => Self::LinearDisplayP3(curve.eval(t)),
            InterpolationSpace::Predefined(_) => Self::Space(curve.eval(t)),
        }
    }

    pub fn interpolate(self, other: Self, space: impl Into<InterpolationSpace>, hue: HueDirection, t: f32) -> Self {
        self.interpolator(other, space, hue)(t)
    }

    fn default_space(self, other: Self) -> ColorSpace {
        if self.is_legacy() && other.is_legacy() { ColorSpace::Srgb } else { ColorSpace::Oklab }
    }

    pub fn interpolate_default(self, other: Self, t: f32) -> Self {
        let space = self.default_space(other);
        let mut value = self.interpolate(other, space, HueDirection::Shorter, t).dynamic();
        let alpha = value.components[3];
        if alpha < 0.0 {
            value.components = [0.; 4];
        } else if alpha > 1.0 {
            for c in &mut value.components[..3] { *c *= alpha; }
        }
        if space == ColorSpace::Oklab { value.components[0] = value.components[0].clamp(0., 1.); }
        value.components[3] = value.components[3].clamp(0., 1.);
        if space == ColorSpace::Srgb { Self::Legacy(value) } else { Self::Space(value) }
    }

    pub(crate) fn add(self, other: Self) -> Self {
        self.add_scaled(other, 1.)
    }

    pub(crate) fn add_scaled(self, other: Self, weight: f32) -> Self {
        let space = self.default_space(other);
        let mut a = self.dynamic().convert(space);
        let b = other.dynamic().convert(space);
        let alpha = (a.components[3] + weight * b.components[3]).clamp(0., 1.);
        if alpha == 0. { return Self::Rgba([0; 4]); }
        for i in 0..3 {
            a.components[i] = (a.components[i] * a.components[3] + weight * b.components[i] * b.components[3]) / alpha;
        }
        a.components[3] = alpha;
        if space == ColorSpace::Srgb { Self::Legacy(a) } else { Self::Space(a) }
    }

    pub fn to_css(self) -> String {
        match self {
            Self::Rgba([r, g, b, 255]) => format!("rgb({r}, {g}, {b})"),
            Self::Rgba([r, g, b, a]) => {
                let unit = f32::from(a) / 255.0;
                let hundredth = (unit * 100.0).round() / 100.0;
                let alpha = if byte(hundredth) == a { hundredth } else { (unit * 1000.0).round() / 1000.0 };
                format!("rgba({r}, {g}, {b}, {alpha})")
            }
            Self::Legacy(_) => Self::Rgba(self.to_rgba8()).to_css(),
            Self::Space(color) => serialize_space(color),
            Self::LinearDisplayP3(color) => serialize_components("color(display-p3-linear ", color),
        }
    }
}

pub(crate) fn number(v: f32) -> String {
    if v == 0. || v.is_nan() { return "0".into(); }
    if !v.is_finite() { return if v.is_sign_positive() { "calc(infinity)" } else { "calc(-infinity)" }.into(); }
    let v = f64::from(v);
    let factor = 10f64.powi(5 - v.abs().log10().floor() as i32);
    ((v * factor).round() / factor).to_string()
}

fn serialize_space(mut color: DynamicColor) -> String {
    use ColorSpace::*;
    if matches!(color.cs, Hsl | Hwb) { color = color.convert(Srgb); }
    if matches!(color.cs, Lch | Oklch) { color.components[2] = color.components[2].rem_euclid(360.); }
    let prefix = match color.cs {
        Lab => "lab(", Oklab => "oklab(", Lch => "lch(", Oklch => "oklch(",
        Srgb => "color(srgb ", LinearSrgb => "color(srgb-linear ", DisplayP3 => "color(display-p3 ",
        A98Rgb => "color(a98-rgb ", ProphotoRgb => "color(prophoto-rgb ", Rec2020 => "color(rec2020 ",
        XyzD50 => "color(xyz-d50 ", XyzD65 => "color(xyz-d65 ", _ => return color.to_string(),
    };
    serialize_components(prefix, color)
}

fn serialize_components(prefix: &str, color: DynamicColor) -> String {
    let channel = |i: usize| if color.flags.missing().contains(i) { "none".into() } else { number(color.components[i]) };
    let mut text = format!("{prefix}{} {} {}", channel(0), channel(1), channel(2));
    if color.flags.missing().contains(3) || color.components[3] != 1. {
        text.push_str(" / ");
        text.push_str(&channel(3));
    }
    text.push(')');
    text
}

pub(crate) const BLACK: CssColor = CssColor::Rgba([0, 0, 0, 255]);

fn byte(v: f32) -> u8 { (v * 255.0).round().clamp(0.0, 255.0) as u8 }

struct Context {
    dark: bool,
    current: CssColor,
    lengths: ColorLengths,
    uses_current: bool,
}

fn parse<'i>(p: &mut Parser<'i, '_>, ctx: &mut Context, depth: u8) -> ResultAt<'i, CssColor> {
    if depth > 48 { return Err(p.new_custom_error(())); }
    match p.next()?.clone() {
        Token::Hash(hash) | Token::IDHash(hash) => {
            let (r, g, b, a) = cssparser::color::parse_hash_color(hash.as_bytes()).map_err(|_| p.new_custom_error(()))?;
            Ok(CssColor::Rgba([r, g, b, byte(a)]))
        }
        Token::Ident(name) => {
            let name = name.to_ascii_lowercase();
            if name == "currentcolor" { ctx.uses_current = true; return Ok(ctx.current); }
            if name == "transparent" { return Ok(CssColor::Rgba([0; 4])); }
            if let Ok((r, g, b)) = cssparser::color::parse_named_color(&name) {
                return Ok(CssColor::Rgba([r, g, b, 255]));
            }
            system_color(&name, ctx.dark).ok_or_else(|| p.new_custom_error(()))
        }
        Token::Function(name) => {
            let result = p.parse_nested_block(|p| match name.to_ascii_lowercase().as_str() {
                "light-dark" => {
                    let light = parse(p, ctx, depth + 1)?;
                    p.expect_comma()?;
                    let night = parse(p, ctx, depth + 1)?;
                    Ok(if ctx.dark { night } else { light })
                }
                "color-mix" => mix(p, ctx, depth + 1),
                "alpha" => {
                    p.expect_ident_matching("from")?;
                    let state = p.state();
                    let current_origin = p.try_parse(|p| p.expect_ident_matching("currentcolor")).is_ok();
                    p.reset(&state);
                    let origin = parse(p, ctx, depth + 1)?;
                    let linear_p3 = matches!(origin, CssColor::LinearDisplayP3(_));
                    let mut color = match origin {
                        CssColor::LinearDisplayP3(v) => v,
                        _ if origin.is_legacy() => origin.dynamic().convert(ColorSpace::Srgb),
                        _ => origin.dynamic(),
                    };
                    if !p.is_exhausted() {
                        p.expect_delim('/')?;
                        let (unit, value) = component(p, &["", "", ""], Some(&color), ctx.lengths, depth + 1)?;
                        if matches!(unit, Unit::Angle | Unit::Length) { return Err(p.new_custom_error(())); }
                        let mut missing = color.flags.missing() & !Missing::single(3);
                        if unit == Unit::None { missing.insert(3); }
                        color.components[3] = value.clamp(0., 1.);
                        color.flags = Flags::from_missing(missing);
                    }
                    Ok(if linear_p3 { CssColor::LinearDisplayP3(color) }
                        else if !current_origin && origin.is_legacy() && color.flags.missing().is_empty() { CssColor::Legacy(color) }
                        else { CssColor::Space(color) })
                }
                "contrast-color" => {
                    let color = parse(p, ctx, depth + 1)?.dynamic().convert(ColorSpace::LinearSrgb);
                    let [r, g, b, _] = color.components;
                    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    Ok(if luminance > 0.17913 { BLACK } else { CssColor::Rgba([255; 4]) })
                }
                function => functional(p, function, ctx, depth + 1),
            })?;
            Ok(result)
        }
        _ => Err(p.new_custom_error(())),
    }
}

fn system_color(name: &str, dark: bool) -> Option<CssColor> {
    let light = [255; 3];
    let ink = [0; 3];
    let value = match name {
        "canvas" | "background" | "window" | "menu" | "scrollbar" | "activecaption" |
        "appworkspace" | "inactivecaption" | "infobackground" => if dark { [18; 3] } else { light },
        "field" => if dark { [59; 3] } else { light },
        "canvastext" | "fieldtext" | "buttontext" | "buttonborder" | "windowtext" |
        "captiontext" | "infotext" | "menutext" | "windowframe" | "activeborder" |
        "inactiveborder" | "threeddarkshadow" | "threedhighlight" | "threedlightshadow" | "threedshadow" => if dark { light } else { ink },
        "buttonface" | "threedface" | "buttonhighlight" | "buttonshadow" => if dark { [107; 3] } else { [239; 3] },
        "graytext" | "inactivecaptiontext" => [128; 3],
        "linktext" => if dark { [158,158,255] } else { [0,0,238] },
        "visitedtext" => if dark { [208,173,240] } else { [85,26,139] },
        "activetext" => [255,0,0],
        "mark" => [255,255,0],
        "marktext" => ink,
        "highlighttext" | "accentcolortext" => light,
        "selecteditemtext" => if dark { [59; 3] } else { light },
        "accentcolor" => [0, 117, 255],
        "selecteditem" => if dark { [153, 200, 255] } else { [25, 103, 210] },
        "highlight" => return Some(CssColor::Rgba([0, 65, 198, 204])),
        _ => return None,
    };
    Some(CssColor::Rgba([value[0], value[1], value[2], 255]))
}

fn space(name: &str) -> Option<ColorSpace> {
    match name {
        "hsl" => Some(ColorSpace::Hsl),
        "hwb" => Some(ColorSpace::Hwb),
        "rec2020" => Some(ColorSpace::Rec2020),
        other => other.parse().ok(),
    }
}

#[derive(Clone, Copy)]
struct Weight {
    fraction: f32,
    calculated: bool,
}

fn weight<'i>(p: &mut Parser<'i, '_>, lengths: ColorLengths, depth: u8) -> ResultAt<'i, Weight> {
    let state = p.state();
    let calculated = matches!(p.next()?, Token::Function(_));
    p.reset(&state);
    let (unit, fraction) = component(p, &["", "", ""], None, lengths, depth)?;
    if unit != Unit::Percent || !calculated && !(0.0..=1.0).contains(&fraction) {
        return Err(p.new_custom_error(()));
    }
    Ok(Weight { fraction: fraction.clamp(0., 1.), calculated })
}

fn mix<'i>(p: &mut Parser<'i, '_>, ctx: &mut Context, depth: u8) -> ResultAt<'i, CssColor> {
    let explicit = p.try_parse(|p| p.expect_ident_matching("in")).is_ok();
    let space = if explicit {
        let name = p.expect_ident_cloned()?.to_ascii_lowercase();
        InterpolationSpace::parse(&name).ok_or_else(|| p.new_custom_error(()))?
    } else { ColorSpace::Oklab.into() };
    let mut hue = HueDirection::Shorter;
    if let Some(method) = explicit.then(|| p.try_parse(|p| p.expect_ident_cloned()).ok()).flatten() {
        if !matches!(space.tag(), ColorSpace::Hsl | ColorSpace::Hwb | ColorSpace::Lch | ColorSpace::Oklch) {
            return Err(p.new_custom_error(()));
        }
        hue = match method.to_ascii_lowercase().as_str() {
            "shorter" => HueDirection::Shorter, "longer" => HueDirection::Longer,
            "increasing" => HueDirection::Increasing, "decreasing" => HueDirection::Decreasing,
            _ => return Err(p.new_custom_error(())),
        };
        p.expect_ident_matching("hue")?;
    }
    let mut stop = |p: &mut Parser<'i, '_>| -> ResultAt<'i, _> {
        let first = p.try_parse(|p| weight(p, ctx.lengths, depth)).ok();
        let color = parse(p, ctx, depth)?;
        let amount = first.or_else(|| p.try_parse(|p| weight(p, ctx.lengths, depth)).ok());
        Ok((color, amount))
    };
    if explicit { p.expect_comma()?; }
    let (a, first) = stop(p)?;
    p.expect_comma()?;
    let (b, second) = stop(p)?;
    let wa = first.map(|v| v.fraction).unwrap_or(1. - second.map_or(0.5, |v| v.fraction));
    let wb = second.map(|v| v.fraction).unwrap_or(1. - wa);
    let total = wa + wb;
    if total == 0. && ![first, second].into_iter().flatten().any(|w| w.calculated) { return Err(p.new_custom_error(())); }
    let mixed = a.interpolate(b, space, hue, if total == 0. { 0.5 } else { wb / total });
    let color = mixed.in_space(space).multiply_alpha(total.min(1.0));
    Ok(match space {
        InterpolationSpace::LinearDisplayP3 => CssColor::LinearDisplayP3(color),
        InterpolationSpace::Predefined(_) => CssColor::Space(color),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Unit { Number, Percent, Angle, Length, None }

fn percentage_basis(cs: ColorSpace, rgb: bool) -> [f32; 3] {
    match cs {
        ColorSpace::Hsl | ColorSpace::Hwb => [0.,100.,100.],
        ColorSpace::Lab => [100.,125.,125.], ColorSpace::Lch => [100.,150.,0.],
        ColorSpace::Oklab => [1.,0.4,0.4], ColorSpace::Oklch => [1.,0.4,0.],
        _ if rgb => [255.;3], _ => [1.;3],
    }
}

fn functional<'i>(p: &mut Parser<'i, '_>, function: &str, ctx: &mut Context, depth: u8) -> ResultAt<'i, CssColor> {
    let relative = p.try_parse(|p| p.expect_ident_matching("from")).is_ok();
    let origin = if relative { Some(parse(p, ctx, depth)?) } else { None };
    let mut linear_p3 = false;
    let cs = match function {
        "rgb" | "rgba" => ColorSpace::Srgb, "hsl" | "hsla" => ColorSpace::Hsl,
        "hwb" => ColorSpace::Hwb, "lab" => ColorSpace::Lab, "lch" => ColorSpace::Lch,
        "oklab" => ColorSpace::Oklab, "oklch" => ColorSpace::Oklch,
        "color" => {
            let name = p.expect_ident_cloned()?.to_ascii_lowercase();
            linear_p3 = name == "display-p3-linear";
            match InterpolationSpace::parse(&name).map(InterpolationSpace::tag) {
                Some(tag) if !matches!(tag, ColorSpace::Hsl | ColorSpace::Hwb | ColorSpace::Lab | ColorSpace::Oklab | ColorSpace::Lch | ColorSpace::Oklch) => tag,
                _ => return Err(p.new_custom_error(())),
            }
        }
        _ => return Err(p.new_custom_error(())),
    };
    let rgb = matches!(function, "rgb" | "rgba");
    let names = match cs {
        ColorSpace::Hsl => ["h","s","l"], ColorSpace::Hwb => ["h","w","b"],
        ColorSpace::Lab | ColorSpace::Oklab => ["l","a","b"],
        ColorSpace::Lch | ColorSpace::Oklch => ["l","c","h"],
        ColorSpace::XyzD50 | ColorSpace::XyzD65 => ["x","y","z"], _ => ["r","g","b"],
    };
    let basis = percentage_basis(cs, rgb);
    let head = if linear_p3 { InterpolationSpace::LinearDisplayP3 } else { cs.into() };
    let mut origin = origin.map(|c| {
        let mut source = c.dynamic();
        if source.cs == cs { return c.in_space(head); }
        source.flags = Flags::default();
        CssColor::Space(source).in_space(head)
    });
    if let Some(c) = &mut origin {
        if rgb { for v in &mut c.components[..3] { *v *= 255.; } }
    }
    let mut missing = Missing::default();
    let mut components = [0., 0., 0., 1.];
    let mut comma = false;
    let mut first_unit = Unit::Number;
    for i in 0..4 {
        if i == 1 { comma = p.try_parse(|p| p.expect_comma()).is_ok(); }
        if comma {
            if relative || first_unit == Unit::None || !matches!(function, "rgb" | "rgba" | "hsl" | "hsla") { return Err(p.new_custom_error(())); }
            if i == 2 { p.expect_comma()?; }
        }
        if i == 3 {
            if p.is_exhausted() {
                if let Some(c) = origin {
                    components[i] = c.components[i];
                    if c.flags.missing().contains(i) { missing.insert(i); }
                }
                break;
            }
            if comma { p.expect_comma()?; } else { p.expect_delim('/')?; }
        }
        let (unit, v) = component(p, &names, origin.as_ref(), ctx.lengths, depth)?;
        if i == 0 { first_unit = unit; }
        let hue = i < 3 && names[i] == "h";
        if unit == Unit::Length || (hue && unit == Unit::Percent) || (!hue && unit == Unit::Angle) ||
            (comma && (unit == Unit::None || (rgb && i < 3 && unit != first_unit) ||
            (cs == ColorSpace::Hsl && (i == 1 || i == 2) && unit != Unit::Percent))) {
            return Err(p.new_custom_error(()));
        }
        if unit == Unit::None { missing.insert(i); }
        let scale = if unit == Unit::Percent && i < 3 { basis[i] } else { 1.0 };
        let mut v = v * scale;
        if rgb && i < 3 { v /= 255.; }
        if i == 3 || (rgb && !relative) { v = v.clamp(0., 1.); }
        if !relative && matches!(cs, ColorSpace::Hsl | ColorSpace::Hwb) && matches!(i, 1 | 2) {
            v = if cs == ColorSpace::Hsl { v.clamp(0., 100.) } else { v.max(0.) };
        }
        if i == 0 && matches!(cs, ColorSpace::Lab | ColorSpace::Lch | ColorSpace::Oklab | ColorSpace::Oklch) {
            v = v.clamp(0., basis[0]);
        }
        if i == 1 && matches!(cs, ColorSpace::Lch | ColorSpace::Oklch) { v = v.max(0.); }
        components[i] = if hue { if v.is_finite() { v.rem_euclid(360.) } else { 0. } } else { v };
    }
    if rgb && comma {
        components[3] = f32::from(byte(components[3])) / 255.;
    }
    let color = DynamicColor { cs, components, flags: Flags::from_missing(missing) };
    if linear_p3 {
        Ok(CssColor::LinearDisplayP3(color))
    } else if !relative && (rgb || matches!(cs, ColorSpace::Hsl | ColorSpace::Hwb)) {
        Ok(CssColor::Legacy(color))
    } else {
        Ok(CssColor::Space(color))
    }
}

fn component<'i>(p: &mut Parser<'i, '_>, names: &[&str; 3], origin: Option<&DynamicColor>, lengths: ColorLengths, depth: u8) -> ResultAt<'i, (Unit, f32)> {
    if depth > 48 { return Err(p.new_custom_error(())); }
    let state = p.state();
    match p.next()?.clone() {
        Token::Number { value, .. } => Ok((Unit::Number, value)),
        Token::Percentage { unit_value, .. } => Ok((Unit::Percent, unit_value)),
        Token::Ident(name) if name.eq_ignore_ascii_case("none") => Ok((Unit::None, 0.)),
        Token::Ident(name) if origin.is_some() => {
            let c = origin.unwrap();
            let i = if name.eq_ignore_ascii_case("alpha") { 3 } else {
                names.iter().position(|n| name.eq_ignore_ascii_case(n)).ok_or_else(|| p.new_custom_error(()))?
            };
            Ok((Unit::Number, c.components[i]))
        }
        Token::Dimension { .. } | Token::Function(_) => {
            p.reset(&state);
            let (unit, value) = crate::style::math::color_channel(p, names, origin.map(|color| &color.components), lengths)
                .ok_or_else(|| p.new_custom_error(()))?;
            match unit.as_str() {
                "" => Ok((Unit::Number, value)),
                "%" => Ok((Unit::Percent, value / 100.)),
                "deg" => Ok((Unit::Angle, value)),
                "px" => Ok((Unit::Length, value)),
                _ => Err(p.new_custom_error(())),
            }
        }
        _ => Err(p.new_custom_error(())),
    }
}

pub(crate) fn parse_style_color(value: &str, dark: bool) -> Option<CssColor> {
    CssColor::parse(value, dark, BLACK)
}

pub(crate) fn set_background(style: &mut crate::LayoutStyle, value: &str) {
    let raw = value.trim();
    if raw.eq_ignore_ascii_case("inherit") {
        style.background_ink_source = Some(raw.into());
    } else if matches!(raw, "initial" | "unset" | "revert" | "revert-layer") {
        style.background_color = None;
        style.background_ink_source = None;
    } else if let Some((color, uses_current)) = CssColor::parse_declaration(raw, style.color_scheme_dark, style.color.unwrap_or(BLACK)) {
        style.background_color = Some(color);
        style.background_ink_source = uses_current.then(|| raw.into());
    }
}

#[derive(Clone, Default)]
pub(crate) struct BackgroundCascade {
    color: Option<CssColor>,
    expression: Option<(std::sync::Arc<str>, bool, ColorLengths)>,
}

impl BackgroundCascade {
    pub(crate) fn remember(&mut self, style: &crate::LayoutStyle, lengths: ColorLengths) {
        self.color = style.background_color;
        match &style.background_ink_source {
            Some(source) if source.eq_ignore_ascii_case("inherit") => {}
            source => self.expression = source.as_ref().map(|s| (s.clone(), style.color_scheme_dark, lengths)),
        }
    }

    pub(crate) fn resolve(&mut self, style: &mut crate::LayoutStyle, lengths: ColorLengths) {
        if let Some(source) = &style.background_ink_source {
            let current = style.color.unwrap_or(BLACK);
            style.background_color = if source.eq_ignore_ascii_case("inherit") {
                match &self.expression {
                    Some((css, dark, context)) => CssColor::parse_contextual(css, *dark, current, *context).map(|v| v.0),
                    None => self.color,
                }
            } else {
                CssColor::parse_contextual(source, style.color_scheme_dark, current, lengths).map(|v| v.0)
            };
        }
        self.remember(style, lengths);
    }
}

pub(crate) fn opacity(value: &str) -> Option<(f32, bool)> {
    numeric(value, [16.; 2])
}

pub(crate) fn numeric(value: &str, fonts: [f32; 2]) -> Option<(f32, bool)> {
    numeric_in(value, ColorLengths { em: fonts[0], rem: fonts[1], ch: fonts[0] * 0.5, ..Default::default() })
}

pub(crate) fn numeric_in(value: &str, lengths: ColorLengths) -> Option<(f32, bool)> {
    numeric_result_in(value, lengths).filter(|(number, _)| number.is_finite())
}

pub(crate) fn numeric_result(value: &str, fonts: [f32; 2]) -> Option<(f32, bool)> {
    numeric_result_in(value, ColorLengths { em: fonts[0], rem: fonts[1], ch: fonts[0] * 0.5, ..Default::default() })
}

fn numeric_result_in(value: &str, lengths: ColorLengths) -> Option<(f32, bool)> {
    let mut input = ParserInput::new(value);
    let mut parser = Parser::new(&mut input);
    let (unit, number) = parser.parse_entirely(|p| component(p, &["", "", ""], None, lengths, 0)).ok()?;
    matches!(unit, Unit::Percent | Unit::Number).then_some((number, unit == Unit::Percent))
}

pub(crate) fn specified(value: &str) -> Option<String> {
    let parsed = parse_style_color(value, false)?;
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    specified_token(&mut p, parsed, 0).ok()
}

fn specified_token<'i>(p: &mut Parser<'i, '_>, parsed: CssColor, depth: u8) -> ResultAt<'i, String> {
    if depth > 48 { return Err(p.new_custom_error(())); }
    let token = p.next()?.clone();
    let name = match token {
        Token::Ident(name) => return Ok(name.to_ascii_lowercase()),
        Token::Function(name) => name.to_ascii_lowercase(),
        _ => return Ok(parsed.to_css()),
    };
    let nested = |p: &mut Parser<'i, '_>| -> ResultAt<'i, String> {
        let state = p.state();
        let mut ctx = Context {dark: false, current: BLACK, lengths: ColorLengths::default(), uses_current: false};
        let value = parse(p, &mut ctx, depth + 1)?;
        p.reset(&state);
        specified_token(p, value, depth + 1)
    };
    p.parse_nested_block(|p| {
        if name == "contrast-color" { return Ok(format!("contrast-color({})", nested(p)?)); }
        if name == "light-dark" {
            let light = nested(p)?;
            p.expect_comma()?;
            return Ok(format!("light-dark({light}, {})", nested(p)?));
        }
        if name == "color-mix" {
            let mut method = String::new();
            if p.try_parse(|p| p.expect_ident_matching("in")).is_ok() {
                while let Ok(word) = p.try_parse(|p| p.expect_ident_cloned()) {
                    if !method.is_empty() { method.push(' '); }
                    method.push_str(&word.to_ascii_lowercase());
                }
                p.expect_comma()?;
            }
            let stop = |p: &mut Parser<'i, '_>| -> ResultAt<'i, _> {
                let percentage = |p: &mut Parser<'i, '_>| -> ResultAt<'i, _> {
                    let start = p.position();
                    let w = weight(p, ColorLengths::default(), depth + 1)?;
                    let text = if w.calculated {
                        crate::style::math::specified_channel_math(p.slice_from(start).trim(), false).unwrap_or_else(|| p.slice_from(start).trim().to_string())
                    } else { format!("{}%", number(w.fraction * 100.)) };
                    Ok((w, text))
                };
                let before = p.try_parse(percentage).ok();
                let color = nested(p)?;
                let amount = before.or_else(|| p.try_parse(percentage).ok());
                Ok((color, amount))
            };
            let (mut a, first) = stop(p)?;
            p.expect_comma()?;
            let (mut b, second) = stop(p)?;
            if first.iter().chain(&second).any(|(w, _)| w.calculated) {
                if let Some((_, text)) = first { a.push(' '); a.push_str(&text); }
                if let Some((_, text)) = second { b.push(' '); b.push_str(&text); }
            } else {
                let wa = first.map(|v| v.0.fraction).unwrap_or(1. - second.as_ref().map_or(0.5, |v| v.0.fraction));
                let wb = second.map(|v| v.0.fraction).unwrap_or(1. - wa);
                let complementary = (wa + wb - 1.).abs() < f32::EPSILON;
                if !complementary || wa != 0.5 { a.push_str(&format!(" {}%", number(wa * 100.))); }
                if !complementary { b.push_str(&format!(" {}%", number(wb * 100.))); }
            }
            let method = method.strip_suffix(" shorter hue").unwrap_or(&method);
            let method = if method == "xyz" { "xyz-d65" } else { method };
            let prefix = if method.is_empty() || method == "oklab" { String::new() } else { format!("in {method}, ") };
            return Ok(format!("color-mix({prefix}{a}, {b})"));
        }
        if p.try_parse(|p| p.expect_ident_matching("from")).is_ok() {
            let origin = nested(p)?;
            let name = match name.as_str() { "rgba" => "rgb", "hsla" => "hsl", other => other };
            let mut text = format!("{name}(from {origin}");
            if name == "color" {
                let space = p.expect_ident_cloned()?.to_ascii_lowercase();
                text.push(' ');
                text.push_str(if space == "xyz" { "xyz-d65" } else { &space });
            }
            while !p.is_exhausted() {
                text.push(' ');
                let start = p.position();
                let token = p.next()?.clone();
                if matches!(token, Token::Function(_)) {
                    p.parse_nested_block(|p| { while p.next().is_ok() {} Ok(()) })?;
                    let source = p.slice_from(start).trim();
                    text.push_str(&crate::style::math::specified_channel_math(source, false).unwrap_or_else(|| source.to_string()));
                } else {
                    text.push_str(&token.to_css_string());
                }
            }
            text.push(')');
            return Ok(text);
        }
        let start = p.state();
        let mut unresolved = false;
        while !p.is_exhausted() {
            let state = p.state();
            if matches!(p.next()?, Token::Function(_)) {
                p.reset(&state);
                if crate::style::math::unresolved_channel(p) { unresolved = true; }
            }
        }
        if unresolved {
            p.reset(&start);
            let mut out = Vec::new();
            let function = match name.as_str() { "rgba" => "rgb", "hsla" => "hsl", other => other };
            let basis = percentage_basis(parsed.dynamic().cs, function == "rgb");
            let color_space = function == "color";
            if color_space {
                let space = p.expect_ident_cloned()?.to_ascii_lowercase();
                out.push(if space == "xyz" { "xyz-d65".into() } else { space });
            }
            for i in 0..4 {
                if p.is_exhausted() { break; }
                let _ = p.try_parse(|p| p.expect_comma());
                if i == 3 { let _ = p.try_parse(|p| p.expect_delim('/')); out.push("/".into()); }
                let start = p.position();
                let token = p.next()?.clone();
                let text = match token {
                    Token::Function(_) => {
                        p.parse_nested_block(|p| { while p.next().is_ok() {} Ok(()) })?;
                        let source = p.slice_from(start).trim();
                        crate::style::math::specified_channel_math(source, false).unwrap_or_else(|| source.to_string())
                    }
                    Token::Number {value, ..} if function == "rgb" && i < 3 => number(value.clamp(0., 255.)),
                    Token::Percentage {unit_value, ..} if function == "rgb" && i < 3 => number(unit_value.clamp(0., 1.) * 255.),
                    Token::Number {value, ..} if function == "hsl" && i == 1 => number(value.max(0.)),
                    Token::Percentage {unit_value, ..} if function == "hsl" && i == 1 => number(unit_value.max(0.) * 100.),
                    Token::Percentage {unit_value, ..} => number(unit_value * basis.get(i).copied().unwrap_or(1.)),
                    Token::Dimension {value, unit, ..} if unit.eq_ignore_ascii_case("deg") => number(value),
                    _ => token.to_css_string(),
                };
                out.push(text);
            }
            return Ok(format!("{function}({})", out.join(" ")));
        }
        if let CssColor::Space(color) | CssColor::LinearDisplayP3(color) = parsed {
            if color.components.iter().any(|n| n.is_nan()) {
                let mut components = color.components.iter().enumerate().map(|(i, n)| {
                    if color.flags.missing().contains(i) { "none".into() }
                    else if n.is_nan() { "calc(NaN)".into() } else { number(*n) }
                }).collect::<Vec<_>>();
                if color.components[3] == 1. { components.pop(); } else { components.insert(3, "/".into()); }
                if name == "color" {
                    p.reset(&start);
                    let space = p.expect_ident_cloned()?.to_ascii_lowercase();
                    components.insert(0, if space == "xyz" { "xyz-d65".into() } else { space });
                    while p.next().is_ok() {}
                }
                return Ok(format!("{name}({})", components.join(" ")));
            }
        }
        Ok(parsed.to_css())
    })
}

pub(crate) fn resolve_foreground(style: &mut crate::LayoutStyle, parent: Option<CssColor>, lengths: ColorLengths) -> Option<CssColor> {
    if let Some(source) = &style.foreground_source {
        style.color = CssColor::parse_contextual(source, style.color_scheme_dark, parent.unwrap_or(BLACK), lengths).map(|v| v.0);
    }
    style.color = style.color.or(parent);
    style.color
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converted_chroma_keeps_its_magnitude_when_the_hue_is_powerless() {
        for (rectangular, polar) in [(ColorSpace::Lab, ColorSpace::Lch), (ColorSpace::Oklab, ColorSpace::Oklch)] {
            for chroma in [0.019, 0.02, 0.021] {
                let source = DynamicColor { cs: rectangular, components: [0.5, 0., chroma, 1.], flags: Flags::default() };
                let converted = CssColor::Space(source).in_space(polar.into());
                assert_eq!(converted.components[1], chroma);
                assert_eq!(converted.flags.missing().contains(2), chroma <= 0.02);
                assert_eq!(converted.components[2], 90.);
            }
        }
    }

    #[test]
    fn lab_black_has_no_rgb_hue_after_chromatic_adaptation() {
        for value in ["lab(0 0 0)", "lch(0 0 70)", "lch(none none 250)"] {
            let source = CssColor::parse(value, false, BLACK).unwrap();
            for space in [ColorSpace::Hsl, ColorSpace::Hwb] {
                let polar = source.in_space(space.into());
                assert!(polar.flags.missing().contains(0), "{value} {space:?}");
            }
        }
    }

    #[test]
    fn a_representable_green_tint_keeps_its_hue_in_rgb_polar_spaces() {
        for space in [ColorSpace::Hsl, ColorSpace::Hwb] {
            for green in [0.5, 0.5000001] {
                let source = CssColor::parse(&format!("color(srgb 0.5 {green} 0.5)"), false, BLACK).unwrap();
                let converted = source.in_space(space.into());
                assert_eq!(converted.flags.missing().contains(0), green == 0.5);
                if green > 0.5 { assert_eq!(converted.components[0], 120.); }
            }
        }
    }
}
