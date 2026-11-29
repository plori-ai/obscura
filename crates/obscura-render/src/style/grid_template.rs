use cssparser::{Parser, ParserInput, Token};
use std::collections::HashMap;

pub(super) const NAMES: [&str; 6] = ["grid-template-rows", "grid-template-columns", "grid-template-areas",
    "grid-auto-flow", "grid-auto-rows", "grid-auto-columns"];
const INITIAL: [&str; 6] = ["none", "none", "none", "row", "auto", "auto"];

pub(super) fn initial_value(name: &str) -> Option<&'static str> {
    match name {
        "grid" | "grid-template" => Some("none"),
        _ => NAMES.iter().position(|&property| property == name).map(|i| INITIAL[i]),
    }
}

fn words(value: &str) -> Option<Vec<String>> {
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    let mut list: Vec<String> = Vec::new();
    while !p.is_exhausted() {
        p.skip_whitespace();
        let start = p.position();
        let token = p.next().ok()?.clone();
        let text = match token {
            Token::QuotedString(s) => {
                let row = area_tokens(&s)?.join(" ");
                let mut text = String::new();
                cssparser::serialize_string(&row, &mut text).ok()?;
                text
            }
            Token::Function(_) | Token::SquareBracketBlock => {
                p.parse_nested_block(|p| {
                    while p.next().is_ok() {}
                    Ok::<_, cssparser::ParseError<'_, ()>>(())
                }).ok()?;
                p.slice_from(start).trim().to_owned()
            }
            Token::Ident(_) | Token::Dimension { .. } | Token::Percentage { .. } | Token::Number { .. } | Token::Delim('/') =>
                p.slice_from(start).trim().to_owned(),
            _ => return None,
        };
        list.push(text);
    }
    (!list.is_empty()).then_some(list)
}

fn area_tokens(row: &str) -> Option<Vec<String>> {
    let name_code_point = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_') || !c.is_ascii();
    let mut tokens = Vec::new();
    let mut chars = row.chars().peekable();
    while let Some(&c) = chars.peek() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
            chars.next();
        } else if c == '.' {
            while chars.next_if_eq(&'.').is_some() {}
            tokens.push(".".to_owned());
        } else if name_code_point(c) {
            let mut name = String::new();
            while let Some(c) = chars.next_if(|&c| name_code_point(c)) { name.push(c); }
            tokens.push(name);
        } else { return None; }
    }
    Some(tokens)
}

pub(super) fn area_matrix(value: &str) -> Option<Vec<Vec<String>>> {
    let rows = words(value)?;
    areas(&rows)?;
    rows.iter().map(|row| Some(row.strip_prefix('"')?.strip_suffix('"')?.split(' ').map(str::to_owned).collect())).collect()
}

fn areas(rows: &[String]) -> Option<String> {
    let mut bounds = HashMap::new();
    let mut width = None;
    for (y, row) in rows.iter().enumerate() {
        let cells = row.strip_prefix('"')?.strip_suffix('"')?.split_ascii_whitespace().collect::<Vec<_>>();
        if cells.is_empty() || width.replace(cells.len()).is_some_and(|w| w != cells.len()) { return None; }
        for (x, cell) in cells.into_iter().enumerate() {
            if cell == "." { continue; }
            let rect = bounds.entry(cell).or_insert((x, x, y, y, 0));
            rect.0 = rect.0.min(x); rect.1 = rect.1.max(x); rect.3 = y; rect.4 += 1;
        }
    }
    bounds.values().all(|&(l,r,t,b,n)| (r-l+1)*(b-t+1) == n).then(|| rows.join(" "))
}

/// The `<track-list> | <auto-track-list>` grammar of CSS Grid 2 section 7.2: line-name lists that are never
/// adjacent and hold only custom identifiers other than `span` and `auto`, `repeat()` with a positive or automatic
/// count, track sizes, and at most one automatic repetition, which allows only fixed sizes anywhere in the list.
pub(super) fn track_list(value: &str) -> bool {
    words(value).is_some_and(|list| track_tokens(&list, None))
}

fn track_tokens(list: &[String], auto_repeat_context: Option<bool>) -> bool {
    let mut previous_names = false;
    let mut sizes = 0;
    let mut auto_repeats = 0;
    let mut all_fixed = true;
    for token in list {
        let lower = token.to_ascii_lowercase();
        if token.starts_with('[') {
            if previous_names || !line_names(token) { return false; }
            previous_names = true;
            continue;
        }
        previous_names = false;
        sizes += 1;
        if let Some(inner) = lower.strip_prefix("repeat(").and_then(|inner| inner.strip_suffix(')')) {
            if auto_repeat_context.is_some() { return false; }
            let Some((count, body)) = inner.split_once(',') else { return false; };
            let automatic = matches!(count.trim(), "auto-fill" | "auto-fit");
            if !automatic && !count.trim().parse::<u32>().is_ok_and(|n| n > 0) { return false; }
            let Some(body) = words(body.trim()) else { return false; };
            if !track_tokens(&body, Some(automatic)) { return false; }
            auto_repeats += usize::from(automatic);
            all_fixed &= body.iter().all(|t| t.starts_with('[') || fixed_size(t));
            continue;
        }
        if !track_size(&lower) { return false; }
        all_fixed &= fixed_size(&lower);
    }
    if sizes == 0 { return false; }
    match auto_repeat_context {
        Some(true) => all_fixed,
        Some(false) => true,
        None => auto_repeats == 0 || (auto_repeats == 1 && all_fixed),
    }
}

fn line_names(token: &str) -> bool {
    let Some(inner) = token.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else { return false; };
    let mut input = ParserInput::new(inner);
    let mut p = Parser::new(&mut input);
    while !p.is_exhausted() {
        match p.next() {
            Ok(Token::Ident(name)) if !matches!(name.to_ascii_lowercase().as_str(),
                "span" | "auto" | "initial" | "inherit" | "unset" | "default" | "revert" | "revert-layer") => {}
            _ => return false,
        }
    }
    true
}

/// `<track-breadth>`, or `<inflexible-breadth>` without `fr`, or `<fixed-breadth>` without keywords.
fn breadth(value: &str, flex: bool, keywords: bool) -> bool {
    let value = value.trim();
    if matches!(value.to_ascii_lowercase().as_str(), "auto" | "min-content" | "max-content") { return keywords; }
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    let valid = match p.next() {
        Ok(Token::Dimension { value, unit, .. }) => *value >= 0.0 && if unit.eq_ignore_ascii_case("fr") { flex } else {
            super::math::absolute_length_px(1.0, &unit.to_ascii_lowercase()).is_some() || super::math::relative_length_unit(unit)
        },
        Ok(Token::Percentage { unit_value, .. }) => *unit_value >= 0.0,
        Ok(Token::Number { value, .. }) => *value == 0.0,
        Ok(Token::Function(name)) => {
            let name = name.to_ascii_lowercase();
            matches!(name.as_str(), "calc" | "min" | "max" | "clamp" | "-webkit-calc")
                && super::math::length_percentage_css(value.strip_prefix("-webkit-").unwrap_or(value), None).is_some()
        }
        _ => false,
    };
    valid && (p.is_exhausted() || value.ends_with(')'))
}

fn minmax(value: &str) -> Option<(String, String)> {
    let inner = value.trim().strip_prefix("minmax(")?.strip_suffix(')')?;
    match super::split_top_level(inner, ',').as_slice() {
        [min, max] => Some((min.trim().to_owned(), max.trim().to_owned())),
        _ => None,
    }
}

fn track_size(value: &str) -> bool {
    if let Some((min, max)) = minmax(value) { return breadth(&min, false, true) && breadth(&max, true, true); }
    if let Some(inner) = value.strip_prefix("fit-content(").and_then(|inner| inner.strip_suffix(')')) {
        return breadth(inner, false, false);
    }
    breadth(value, true, true)
}

fn fixed_size(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    if let Some((min, max)) = minmax(&value) {
        return (breadth(&min, false, false) && breadth(&max, true, true)) || (breadth(&min, false, true) && breadth(&max, false, false));
    }
    breadth(&value, false, false)
}

fn tracks(list: &[String], implicit: bool) -> Option<String> {
    if list.is_empty() { return None; }
    if !implicit && (list == ["none"] || list[0].eq_ignore_ascii_case("subgrid") &&
        list[1..].iter().all(|v| v.starts_with('[') || v.starts_with("repeat("))) { return Some(list.join(" ")); }
    if !implicit { return track_tokens(list, None).then(|| list.join(" ")); }
    let mut size = false;
    for token in list {
        if !implicit && token.starts_with('[') { continue; }
        let lower = token.to_ascii_lowercase();
        if !super::valid_grid_auto_track(&lower) && (implicit || !lower.starts_with("repeat(") ||
            super::parse_track_list_named(token).0.is_empty()) { return None; }
        size = true;
    }
    size.then(|| list.join(" "))
}

pub(super) fn longhand(name: &str, value: &str) -> Option<String> {
    let list = words(value)?;
    match name {
        "grid-auto-rows" | "grid-auto-columns" => tracks(&list, true),
        "grid-template-areas" if list != ["none"] => areas(&list),
        "grid-template-areas" => Some("none".into()),
        _ => tracks(&list, false),
    }
}

pub fn expand_grid(name: &str, value: &str) -> Option<Vec<String>> {
    let n = match name { "grid" => 6, "grid-template" => 3, _ => return None };
    let mut result = INITIAL[..n].iter().map(|v| v.to_string()).collect::<Vec<_>>();
    let tokens = words(value)?;
    if tokens == ["none"] { return Some(result); }
    let mut halves = tokens.split(|v| v == "/");
    let rows = halves.next()?;
    let columns = halves.next();
    if halves.next().is_some() { return None; }
    for (index, side) in [Some(rows), columns].into_iter().enumerate() {
        if let Some(auto) = side.filter(|s| s.iter().any(|v| v.eq_ignore_ascii_case("auto-flow"))) {
            if n != 6 || columns.is_none() { return None; }
            let mut at = 0;
            let (mut flow, mut dense) = (false, false);
            while let Some(token) = auto.get(at) {
                if token.eq_ignore_ascii_case("dense") && !dense { dense = true; }
                else if token.eq_ignore_ascii_case("auto-flow") && !flow { flow = true; }
                else { break; }
                at += 1;
            }
            if !flow { return None; }
            result[1-index] = tracks(if index == 0 { columns? } else { rows }, false)?;
            result[3] = match (index,dense) { (0,false) => "row", (0,true) => "dense", (_,false) => "column", (_,true) => "column dense" }.into();
            if at < auto.len() { result[4+index] = tracks(&auto[at..], true)?; }
            return Some(result);
        }
    }
    if rows.iter().any(|s| s.starts_with('"')) {
        let (mut names, mut sizes) = (Vec::new(), Vec::new());
        let mut it = rows.iter().peekable();
        while let Some(token) = it.next() {
            if token.starts_with('[') {
                if let Some(last) = sizes.last_mut().filter(|v: &&mut String| v.starts_with('[')) {
                    last.pop(); last.push(' '); last.push_str(&token[1..]);
                } else { sizes.push(token.clone()); }
                continue;
            }
            if !token.starts_with('"') { return None; }
            names.push(token.clone());
            if it.peek().is_some_and(|s| !s.starts_with(['[','"'])) {
                let track = it.next()?;
                if !super::valid_grid_auto_track(&track.to_ascii_lowercase()) { return None; }
                sizes.push(track.clone());
            } else { sizes.push("auto".into()); }
        }
        result[0] = sizes.join(" ");
        result[2] = areas(&names)?;
        if let Some(columns) = columns {
            if columns.iter().any(|s| s.to_ascii_lowercase().starts_with("repeat(")) { return None; }
            result[1] = tracks(columns, false)?;
        }
    } else {
        result[0] = tracks(rows, false)?;
        result[1] = tracks(columns?, false)?;
    }
    Some(result)
}

pub fn serialize_grid(values: &[String]) -> Option<String> {
    let [rows, columns, names, rest @ ..] = values else { return None; };
    if !rest.is_empty() {
        let [flow, implicit_rows, implicit_columns] = rest else { return None; };
        if (flow.as_str(),implicit_rows.as_str(),implicit_columns.as_str()) != ("row","auto","auto") {
            if names != "none" { return None; }
            let col = flow.starts_with("column");
            if (col && (columns != "none" || implicit_rows != "auto")) || (!col && (rows != "none" || implicit_columns != "auto")) { return None; }
            let mut auto = String::from("auto-flow");
            if flow.contains("dense") { auto.push_str(" dense"); }
            let size = if col { implicit_columns } else { implicit_rows };
            if size != "auto" { auto.push(' '); auto.push_str(size); }
            return Some(if col { format!("{rows} / {auto}") } else { format!("{auto} / {columns}") });
        }
    }
    if names == "none" {
        return Some(if rows == "none" && columns == "none" { "none".into() } else { format!("{rows} / {columns}") });
    }
    if columns.to_ascii_lowercase().contains("repeat(") { return None; }
    let areas = words(names)?;
    let mut names = areas.iter();
    let mut text = Vec::new();
    for t in words(rows)? {
        if t.starts_with('[') { text.push(t); }
        else {
            if !super::valid_grid_auto_track(&t.to_ascii_lowercase()) { return None; }
            text.push(names.next()?.clone());
            if t != "auto" { text.push(t); }
        }
    }
    if names.next().is_some() { return None; }
    let rows = text.join(" ");
    Some(if columns == "none" { rows } else { format!("{rows} / {columns}") })
}
