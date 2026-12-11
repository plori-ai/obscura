use super::*;

pub const SPECIFIED_PROPERTIES: &[&str] = &[
    "align-content", "align-items", "align-self", "all", "aspect-ratio", "backdrop-filter",
    "backface-visibility", "block-size", "bottom", "color-interpolation-filters",
    "contain-intrinsic-block-size", "contain-intrinsic-height", "contain-intrinsic-inline-size",
    "contain-intrinsic-size", "contain-intrinsic-width", "container", "container-name",
    "container-type", "content", "d", "filter", "flex-grow", "flex-shrink", "flood-color", "flood-opacity",
    "grid-area", "grid-auto-columns", "grid-auto-flow", "grid-auto-rows", "grid-column",
    "grid-column-end", "grid-column-start", "grid-row", "grid-row-end", "grid-row-start",
    "grid-template-areas", "grid-template-columns", "grid-template-rows", "inline-size", "inset",
    "inset-block", "inset-block-end", "inset-block-start", "inset-inline", "inset-inline-end",
    "inset-inline-start", "isolation", "justify-content", "justify-items", "justify-self", "left",
    "lighting-color", "margin-block", "margin-block-end", "margin-block-start", "margin-inline",
    "margin-inline-end", "margin-inline-start", "max-block-size", "max-inline-size",
    "min-block-size", "min-inline-size", "mix-blend-mode", "padding-block", "padding-block-end",
    "padding-block-start", "padding-inline", "padding-inline-end", "padding-inline-start",
    "perspective", "perspective-origin", "place-content", "place-items", "place-self", "right",
    "rotate", "scale", "scroll-snap-align", "scroll-snap-stop", "scroll-snap-type", "top", "transform", "transform-box", "transform-origin", "transform-style",
    "scroll-margin", "scroll-margin-top", "scroll-margin-right", "scroll-margin-bottom",
    "scroll-margin-left", "scroll-margin-block", "scroll-margin-block-end", "scroll-margin-block-start",
    "scroll-margin-inline", "scroll-margin-inline-end", "scroll-margin-inline-start", "scroll-padding",
    "scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left",
    "scroll-padding-block", "scroll-padding-block-end", "scroll-padding-block-start", "scroll-padding-inline",
    "scroll-padding-inline-end", "scroll-padding-inline-start",
    "translate",
];

pub fn specified_value(name: &str, value: &str) -> Option<String> {
    let value = value.trim();
    let lower = value.to_ascii_lowercase();
    if matches!(lower.as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "revert-rule") {
        return Some(lower);
    }
    if pending_substitution(value, &lower) {
        return (!has_invalid_supports_value_syntax(value) && supports_variable_substitution_syntax(value) != VariableSubstitutionSyntax::Invalid)
            .then(|| value.to_owned());
    }
    if alignment::property(name) || name.starts_with("contain-intrinsic-") {
        let parts = if alignment::property(name) { alignment::expand(name,value)? } else { intrinsic_size::expand(name,value)? };
        return Some(if parts.len() == 2 && parts[0] == parts[1] { parts[0].clone() } else { parts.join(" ") });
    }
    match name {
        _ if scroll_snap::edges(name).is_some() => {
            let mut parts = scroll_snap::expand(name, value)?;
            decoration::compress(&mut parts);
            Some(parts.join(" "))
        }
        "scroll-snap-type" | "scroll-snap-align" | "scroll-snap-stop" => scroll_snap::specified(name, value),
        "content" => content::serialize(value, None),
        "inline-size" | "block-size" | "min-block-size" | "min-inline-size" | "max-inline-size" | "max-block-size" => {
            if matches!(lower.as_str(), "auto" | "min-content" | "max-content" | "fit-content" | "stretch") ||
                (name.starts_with("max-") && lower == "none") { return Some(lower); }
            if lower.starts_with("fit-content(") {
                return Some(format!("fit-content({})", gradient::length(value.get(12..)?.strip_suffix(')')?, None)?));
            }
            if lower.starts_with("calc-size(") { return math::declaration(name, value, true)?.ok(); }
            if let Some(math) = math::declaration(name, value, true) { return math.ok(); }
            if negative_length(value) { return None; }
            gradient::length(value, None)
        }
        "margin-inline" | "margin-block" | "padding-inline" | "padding-block" |
        "margin-inline-start" | "margin-inline-end" | "margin-block-start" | "margin-block-end" |
        "padding-inline-start" | "padding-inline-end" | "padding-block-start" | "padding-block-end" => {
            let pair = name.ends_with("-inline") || name.ends_with("-block");
            let parts = split_ws_paren(value);
            if parts.is_empty() || parts.len() > if pair { 2 } else { 1 } { return None; }
            let parts = parts.into_iter().map(|part| {
                if name.starts_with("margin-") && part.eq_ignore_ascii_case("auto") { return Some("auto".into()); }
                if name.starts_with("padding-") && negative_length(part) { return None; }
                math::declaration(name, part, true).unwrap_or_else(|| gradient::length(part, None).ok_or(())).ok()
            }).collect::<Option<Vec<_>>>()?;
            Some(if parts.len() == 2 && parts[0] == parts[1] { parts[0].clone() } else { parts.join(" ") })
        }
        "container-name" => Some(container_names_css(&parse_container_names(value)?)),
        "container-type" => Some(parse_container_type(value)?.css().to_owned()),
        "container" => {
            let (names, kind) = parse_container_shorthand(value)?;
            let mut css = container_names_css(&names);
            if kind != crate::ContainerType::Normal {
                css.push_str(" / ");
                css.push_str(kind.css());
            }
            Some(css)
        }
        "aspect-ratio" => aspect_ratio::AspectRatio::parse(value).map(|r| r.css()),
        "d" => crate::svg_style::css_path(value, false),
        "color-interpolation-filters" => crate::svg_style::property(name)?.parse(value).map(|s| s.to_ascii_lowercase()),
        "flood-color" | "lighting-color" => gradient::color_text(value, None),
        "flood-opacity" => {
            crate::style::css_opacity(value)?;
            Some(value.to_owned())
        }
        "filter" | "backdrop-filter" if lower == "none" => Some(lower),
        "filter" | "backdrop-filter" => specified_filter(value),
        "translate" | "scale" if lower == "none" => Some(lower),
        "scale" | "rotate" if math::contains_function(value) => super::specified_math_value(name, value),
        "scale" => scale_components(value).map(scale_css),
        "translate" => specified_translate(value),
        "inset" | "inset-block" | "inset-inline" | "inset-block-start" | "inset-block-end"
        | "inset-inline-start" | "inset-inline-end" | "top" | "right" | "bottom" | "left" => specified_inset(name, value),
        "rotate" if lower == "none" => Some(lower),
        "rotate" => rotation::Rotation::parse(value).map(|v| v.specified()),
        "transform" if lower != "none" => specified_transform(value),
        "grid-template-rows" | "grid-template-columns" | "grid-template-areas" |
        "grid-auto-rows" | "grid-auto-columns" => grid_template::longhand(name, value),
        "grid-auto-flow" => parse_grid_auto_flow(value).map(|flow| grid_auto_flow_css(flow).to_owned()),
        "flex-grow" | "flex-shrink" => {
            let mut input = cssparser::ParserInput::new(value);
            let mut parser = cssparser::Parser::new(&mut input);
            let factor = parse_font_variation_number(&mut parser)
                .or_else(|| value.contains('(').then(|| math::number(value)).flatten())?;
            (parser.is_exhausted() && (factor >= 0.0 || value.contains('(')))
                .then(|| if value.contains('(') { value.to_owned() } else { factor.to_string() })
        }
        "grid-area" | "grid-row" | "grid-column" | "grid-row-start" | "grid-row-end"
        | "grid-column-start" | "grid-column-end" => grid_declaration(name, value),
        "transform-origin" | "perspective-origin" => {
            let allows_depth = name == "transform-origin";
            parse_transform_origin(&lower, allows_depth)?;
            let words = split_ws_paren(&lower);
            if !allows_depth && words.len() == 4 {
                let (x,y) = gradient::position_components(&words, None, true)?;
                return Some(format!("{x} {y}"));
            }
            let (x, y, z) = origin_tokens(&lower, allows_depth)?;
            let length = |v: &str| if v.parse::<f32>() == Ok(0.) { "0px".to_owned() } else { v.to_owned() };
            let mut result = format!("{} {}", length(x), length(y));
            if let Some(z) = z.filter(|v| parse_transform_z_length(v) != Some(crate::TransformLength::px(0.))) {
                result.push(' ');
                result.push_str(z);
            }
            Some(result)
        }
        "mix-blend-mode" => blend_keyword(value).map(str::to_owned),
        "isolation" | "transform-box" | "transform-style" | "backface-visibility" | "perspective" | "transform" =>
            supports_declaration(name, value).then_some(lower),
        _ => None,
    }
}

fn pending_substitution(value: &str, lower: &str) -> bool {
    fn scan(input: &mut cssparser::Parser, depth: usize) -> bool {
        if depth == 48 { return false; }
        let mut found = false;
        while let Ok(token) = input.next() {
            if found { continue; }
            match token {
                cssparser::Token::Function(name) if ["var", "env", "attr"].iter().any(|v| name.eq_ignore_ascii_case(v)) => found = true,
                cssparser::Token::Function(_) | cssparser::Token::ParenthesisBlock |
                cssparser::Token::SquareBracketBlock | cssparser::Token::CurlyBracketBlock => {
                    found = input.parse_nested_block(|p| Ok::<_, cssparser::ParseError<'_, ()>>(scan(p, depth + 1))).unwrap_or(false);
                }
                _ => {}
            }
        }
        found
    }

    if !value.contains('(') || !(value.contains('\\') || lower.contains("var(") || lower.contains("env(") || lower.contains("attr(")) {
        return false;
    }
    let mut source = cssparser::ParserInput::new(value);
    scan(&mut cssparser::Parser::new(&mut source), 0)
}

pub(super) fn grid_line(value: &str) -> Option<(String, bool)> {
    grid_line_in(value, true, math::Context::default())
}

fn grid_line_in(value: &str, specified: bool, context: math::Context<'_>) -> Option<(String, bool)> {
    let mut input = cssparser::ParserInput::new(value);
    let mut p = cssparser::Parser::new(&mut input);
    let mut span = false;
    let mut name = None;
    let mut number = None;
    let mut calculated = false;
    while !p.is_exhausted() {
        p.skip_whitespace();
        if let Ok(ident) = p.try_parse(|p| p.expect_ident_cloned()) {
            match ident.to_ascii_lowercase().as_str() {
                "auto" if name.is_none() && !span && number.is_none() && p.is_exhausted() => return Some(("auto".into(), false)),
                "span" if !span => span = true,
                "auto" | "span" | "default" | "inherit" | "initial" | "unset" | "revert" | "revert-layer" => return None,
                _ if name.is_none() => { let mut s = String::new(); cssparser::serialize_identifier(&ident, &mut s).ok()?; name = Some(s); }
                _ => return None,
            }
        } else if number.is_none() {
            if let Ok(n) = p.try_parse(|p| p.expect_integer()) {
                number = Some(n.to_string());
            } else {
                number = Some(math::grid_integer(&mut p, specified, context)?);
                calculated = true;
            }
        } else { return None; }
    }
    if name.is_none() && number.is_none() { return None; }
    let ident_only = name.is_some() && number.is_none() && !span;
    let mut parts = Vec::new();
    if span { parts.push("span".into()); }
    if let Some(mut value) = number {
        if let Ok(n) = value.parse::<i32>() {
            if n == 0 || span && n < 0 {
                if !calculated { return None; }
                value = "1".into();
            }
        }
        if !span || value != "1" || name.is_none() { parts.push(value); }
    }
    parts.extend(name);
    Some((parts.join(" "), ident_only))
}

pub(super) fn expand_grid_placement(name: &str, value: &str) -> Option<Vec<String>> {
    let parts = split_top_level(value, '/');
    let edges: Vec<&str> = match (name, parts.len()) {
        ("grid-area", 1..=4) => grid_area_edges(&parts).to_vec(),
        ("grid-row" | "grid-column", 1..=2) => {
            let start = parts[0].trim();
            vec![start, parts.get(1).map_or_else(|| grid_area_omitted_side(start), |end| end.trim())]
        }
        _ => return None,
    };
    edges.into_iter().map(|edge| grid_line(edge).map(|(line, _)| line)).collect()
}

pub(super) fn grid_declaration(name: &str, value: &str) -> Option<String> {
    grid_declaration_in(name, value, true, math::Context::default())
}

pub(super) fn grid_declaration_in(name: &str, value: &str, specified: bool, context: math::Context<'_>) -> Option<String> {
    let limit = match name { "grid-area" => 4, "grid-row" | "grid-column" => 2, _ => 1 };
    let parts = split_top_level(value, '/');
    if parts.len() > limit { return None; }
    parts.into_iter().map(|s| grid_line_in(s, specified, context).map(|(s, _)| s))
        .collect::<Option<Vec<_>>>().map(|v| v.join(" / "))
}

fn specified_filter(value: &str) -> Option<String> {
    parse_filter_list(value, false)?;
    let mut functions = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        let open = rest.find('(')?;
        let close = open + 1 + find_matching_paren(&rest[open + 1..])?;
        let name = rest[..open].to_ascii_lowercase();
        let args = rest[open + 1..close].trim();
        let argument = match name.as_str() {
            "url" => {
                functions.push(image_values::url(&rest[..=close], None)?);
                rest = rest[close + 1..].trim_start();
                continue;
            }
            "drop-shadow" => {
                let mut lengths = Vec::new();
                let mut color = None;
                for item in split_ws_paren(args) {
                    if let Some(value) = gradient::color_text(item, None) { color = Some(value); }
                    else if math::contains_function(item) { lengths.push(math::Calculation::parse(item, math::Grammar::Length)?.css(None)?); }
                    else { lengths.push(gradient::length(item, None).unwrap_or_else(|| item.to_owned())); }
                }
                color.into_iter().chain(lengths).collect::<Vec<_>>().join(" ")
            }
            _ if math::contains_function(args) => {
                let grammar = match name.as_str() {
                    "blur" => math::Grammar::Length, "hue-rotate" => math::Grammar::Angle,
                    _ => math::Grammar::NumberPercent,
                };
                math::Calculation::parse(args, grammar)?.css(None)?
            }
            "blur" if args.parse::<f32>() == Ok(0.) => "0px".into(),
            "hue-rotate" if args.parse::<f32>() == Ok(0.) => "0deg".into(),
            "grayscale" | "opacity" | "invert" | "sepia" if !args.is_empty() && !args.contains('(') => {
                if let Some(p) = args.strip_suffix('%') { format!("{}%", p.parse::<f32>().ok()?.min(100.)) }
                else { args.parse::<f32>().ok()?.min(1.).to_string() }
            }
            _ => args.to_owned(),
        };
        functions.push(format!("{name}({argument})"));
        rest = rest[close + 1..].trim_start();
    }
    Some(functions.join(" "))
}

fn specified_transform(value: &str) -> Option<String> {
    parse_transform_ops(value)?;
    let mut list = Vec::new();
    for (name, args) in obscura_dom::matrix::functions(value)? {
        let lower = name.to_ascii_lowercase();
        let mut arguments = Vec::new();
        for (i, value) in split_top_level(&args, ',').into_iter().enumerate() {
            let value = value.trim();
            let argument = if math::contains_function(value) {
                value.to_owned()
            } else if lower.starts_with("scale") {
                scale_number(value)?.to_string()
            } else if value.parse::<f32>() == Ok(0.) {
                if lower.starts_with("translate") || lower == "perspective" { "0px".to_string() }
                else if lower.starts_with("skew") || lower.starts_with("rotate") && (lower != "rotate3d" || i == 3) {
                    "0deg".to_string()
                } else { "0".to_string() }
            } else { value.to_ascii_lowercase() };
            arguments.push(argument);
        }
        let mut name = lower;
        if name.ends_with(['x','y','z']) && name != "matrix" {
            let last = name.pop()?;
            name.push(last.to_ascii_uppercase());
        }
        list.push(format!("{name}({})", arguments.join(", ")));
    }
    Some(list.join(" "))
}

pub(crate) fn grid_auto_flow_css(flow: taffy::GridAutoFlow) -> &'static str {
    match flow {
        taffy::GridAutoFlow::Row => "row",
        taffy::GridAutoFlow::RowDense => "dense",
        taffy::GridAutoFlow::Column => "column",
        taffy::GridAutoFlow::ColumnDense => "column dense",
    }
}

pub(crate) fn scale_css([x, y, z]: [f32; 3]) -> String {
    if z != 1. { format!("{x} {y} {z}") }
    else if x != y { format!("{x} {y}") } else { x.to_string() }
}

fn specified_translate(value: &str) -> Option<String> {
    let parts = split_ws_paren(value);
    let components = translate_components(value)?;
    let mut values = parts.iter().map(|v| gradient::length(v, None)).collect::<Option<Vec<_>>>()?;
    while values.len() > 1 && components[values.len()-1] == crate::TransformLength::px(0.) { values.pop(); }
    Some(values.join(" "))
}

pub(super) fn negative_length(text: &str) -> bool {
    let mut input = cssparser::ParserInput::new(text);
    match cssparser::Parser::new(&mut input).next() {
        Ok(cssparser::Token::Dimension { value, .. } | cssparser::Token::Number { value, .. }) => *value < 0.,
        Ok(cssparser::Token::Percentage { unit_value, .. }) => *unit_value < 0.,
        _ => false,
    }
}

fn specified_inset(name: &str, value: &str) -> Option<String> {
    let max = match name { "inset" => 4, "inset-block" | "inset-inline" => 2, _ => 1 };
    let parts = split_ws_paren(value);
    if parts.is_empty() || parts.len() > max { return None; }
    let mut values = parts.iter().map(|v| if v.eq_ignore_ascii_case("auto") { Some("auto".to_owned()) }
        else { gradient::length(v, None) }).collect::<Option<Vec<_>>>()?;
    if values.len() == 4 && values[1] == values[3] { values.pop(); }
    if values.len() == 3 && values[0] == values[2] { values.pop(); }
    if values.len() == 2 && values[0] == values[1] { values.pop(); }
    Some(values.join(" "))
}

pub(crate) fn computed_translate(style: &LayoutStyle, rem: f32, viewport: (f32, f32)) -> String {
    let Some((x, y)) = style.individual_translate else { return "none".into(); };
    let serialize = |dimension: crate::Dimension, expression: Option<&str>| {
        let em = style.font_size.unwrap_or(16.);
        let (vw, vh) = (viewport.0 / 100., viewport.1 / 100.);
        if let Some(expression) = expression {
            return super::computed_length_percentage(expression, style, rem, viewport)
                .unwrap_or_else(|| expression.to_owned());
        }
        match dimension.resolve(em, rem, vw, vh) {
            crate::Dimension::Percent(v) => format!("{}%", math::numeric_text(f64::from(v) * 100.)),
            crate::Dimension::Px(v) => format!("{}px", math::numeric_text(v.into())),
            _ => "0px".into(),
        }
    };
    let x = serialize(x, style.individual_translate_expressions[0].as_deref());
    let y = serialize(y, style.individual_translate_expressions[1].as_deref());
    if let Some(z) = style.individual_translate_z.as_deref() {
        let z = serialize(z.value, z.expression.as_deref());
        if z != "0px" { return format!("{x} {y} {z}"); }
    }
    if y == "0px" { x } else { format!("{x} {y}") }
}
