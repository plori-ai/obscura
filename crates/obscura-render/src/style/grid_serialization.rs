use super::grid_area_omitted_side;
use crate::LayoutStyle;
use std::collections::HashMap;
use taffy::GridPlacement;

pub(super) fn placement(value: &GridPlacement) -> String {
    match value {
        GridPlacement::Auto => "auto".into(),
        GridPlacement::Line(line) => line.as_i32().to_string(),
        GridPlacement::Span(count) => format!("span {count}"),
        GridPlacement::NamedLine(name, 0) => name.clone(),
        GridPlacement::NamedLine(name, count) => format!("{count} {name}"),
        GridPlacement::NamedSpan(name, 1) => format!("span {name}"),
        GridPlacement::NamedSpan(name, count) => format!("span {count} {name}"),
    }
}

fn edges(raw: Option<&str>, line: Option<&taffy::Line<GridPlacement>>) -> [String; 2] {
    if let Some(raw) = raw {
        let (start, end) = raw.split_once('/').unwrap_or_else(|| (raw, grid_area_omitted_side(raw)));
        return [start.trim().into(), end.trim().into()];
    }
    line.map_or_else(|| ["auto".into(), "auto".into()], |line| [
        placement(&line.start), placement(&line.end)
    ])
}

fn shorthand(parts: &[&str], defaults: &[&str]) -> String {
    let len = parts[1..].iter().zip(defaults).rposition(|(actual, default)| actual != default)
        .map_or(1, |index| index + 2);
    parts[..len].join(" / ")
}

fn breadth(length: taffy::style::CompactLength, expressions: &[std::sync::Arc<super::GridCalcExpression>]) -> Option<String> {
    use taffy::style::CompactLength as L;
    let n = length.value();
    Some(match length.tag() {
        L::LENGTH_TAG => format!("{n}px"),
        L::PERCENT_TAG => format!("{}%", n * 100.),
        L::FR_TAG => format!("{n}fr"),
        L::MIN_CONTENT_TAG => "min-content".into(),
        L::MAX_CONTENT_TAG => "max-content".into(),
        L::FIT_CONTENT_PX_TAG => format!("fit-content({n}px)"),
        L::FIT_CONTENT_PERCENT_TAG => format!("fit-content({}%)", n * 100.),
        L::AUTO_TAG => "auto".into(),
        _ if length.is_calc() => expressions.iter().find(|e| std::sync::Arc::as_ptr(e).cast() == length.calc_value())?.expression.clone(),
        _ => return None,
    })
}

fn track(track: &taffy::TrackSizingFunction, expressions: &[std::sync::Arc<super::GridCalcExpression>]) -> Option<String> {
    let min = breadth(track.min.into_raw(), expressions)?;
    let max = breadth(track.max.into_raw(), expressions)?;
    Some(if min == max || track.min.is_auto() && (track.max.is_fr() || track.max.is_fit_content()) { max }
        else { format!("minmax({min}, {max})") })
}

fn implicit(tracks: &[taffy::TrackSizingFunction], expressions: &[std::sync::Arc<super::GridCalcExpression>]) -> Option<String> {
    if tracks.is_empty() { return Some("auto".into()); }
    tracks.iter().map(|t| track(t, expressions)).collect::<Option<Vec<_>>>().map(|v| v.join(" "))
}

fn template_axis(style: &LayoutStyle, column: bool) -> Option<String> {
    let (tracks, names, index) = if column {
        (&style.grid_template_columns, &style.grid_col_line_names, 0)
    } else {
        (&style.grid_template_rows, &style.grid_row_line_names, 1)
    };
    let mut parts = Vec::new();
    if column && style.grid_template_columns_subgrid { parts.push("subgrid".to_owned()); }
    for i in 0..=tracks.len() {
        if let Some(names) = names {
            let names: Vec<_> = names.iter().filter(|(_, line)| usize::try_from(*line).ok() == Some(i + 1))
                .map(|(name, _)| name.as_str()).collect();
            if !names.is_empty() { parts.push(format!("[{}]", names.join(" "))); }
        }
        let Some(component) = tracks.get(i) else { break; };
        let expr = &style.grid_calc_expressions[index];
        parts.push(match component {
            taffy::GridTemplateComponent::Single(value) => track(value, expr)?,
            taffy::GridTemplateComponent::Repeat(value) => {
                let count = match value.count {
                    taffy::RepetitionCount::AutoFill => "auto-fill".to_owned(),
                    taffy::RepetitionCount::AutoFit => "auto-fit".to_owned(),
                    taffy::RepetitionCount::Count(n) => n.to_string(),
                };
                format!("repeat({count}, {})", implicit(&value.tracks, expr)?)
            }
        });
    }
    Some(if parts.is_empty() { "none".into() } else { parts.join(" ") })
}

/// The resolved value of a grid container's template (CSS Grid 2 section 7.2.6):
/// every used track in pixels, implicit ones included, with the line names of
/// the explicit grid.
pub(crate) fn resolved_template(style: &LayoutStyle, column: bool, tracks: &taffy::DetailedGridTracksInfo,
    px: impl Fn(f32) -> String) -> Option<String> {
    let subgrid = if column { style.grid_template_columns_subgrid } else { false };
    if subgrid || tracks.sizes.len() == 0 { return None; }
    let names = if column { &style.grid_col_line_names } else { &style.grid_row_line_names };
    let first = tracks.negative_implicit_tracks as usize;
    let mut parts = Vec::new();
    for (index, size) in tracks.sizes.iter().chain(std::iter::once(&f32::NAN)).enumerate() {
        let line = index.checked_sub(first).filter(|line| *line <= tracks.explicit_tracks as usize);
        if let (Some(line), Some(names)) = (line, names) {
            let at: Vec<_> = names.iter().filter(|(_, l)| usize::try_from(*l).ok() == Some(line + 1))
                .map(|(name, _)| name.as_str()).collect();
            if !at.is_empty() { parts.push(format!("[{}]", at.join(" "))); }
        }
        if !size.is_nan() { parts.push(px(*size)); }
    }
    Some(parts.join(" "))
}

fn areas(style: &LayoutStyle) -> String {
    let rows = style.grid_areas.as_deref().unwrap_or_default();
    if rows.is_empty() { return "none".into(); }
    rows.iter().map(|cells| {
        let mut text = String::new();
        cssparser::serialize_string(&cells.join(" "), &mut text).unwrap();
        text
    }).collect::<Vec<_>>().join(" ")
}

pub(crate) fn sampled(style: &LayoutStyle, name: &str) -> Option<String> {
    let row = || edges(style.grid_row_raw.as_deref(), style.grid_row.as_ref());
    let column = || edges(style.grid_column_raw.as_deref(), style.grid_column.as_ref());
    Some(match name {
        "grid-row-start" => row()[0].clone(),
        "grid-row-end" => row()[1].clone(),
        "grid-column-start" => column()[0].clone(),
        "grid-column-end" => column()[1].clone(),
        "grid-row" | "grid-column" => {
            let [start, end] = if name == "grid-row" { row() } else { column() };
            shorthand(&[&start, &end], &[grid_area_omitted_side(&start)])
        }
        "grid-area" => {
            let [rs, re] = row();
            let [cs, ce] = column();
            shorthand(&[&rs, &cs, &re, &ce], &[grid_area_omitted_side(&rs), grid_area_omitted_side(&rs), grid_area_omitted_side(&cs)])
        }
        "grid-auto-rows" => implicit(&style.grid_auto_rows, &style.grid_calc_expressions[3])?,
        "grid-auto-columns" => implicit(&style.grid_auto_columns, &style.grid_calc_expressions[2])?,
        "grid-auto-flow" => super::grid_auto_flow_css(style.grid_auto_flow.unwrap_or(taffy::GridAutoFlow::Row)).into(),
        "grid-template-areas" => areas(style),
        "grid-template" => super::serialize_grid(&[template_axis(style, false)?, template_axis(style, true)?, areas(style)])?,
        _ => return None,
    })
}

pub(crate) fn computed(style: &LayoutStyle, out: &mut HashMap<&'static str, String>) {
    let [rs, re] = edges(style.grid_row_raw.as_deref(), style.grid_row.as_ref());
    let [cs, ce] = edges(style.grid_column_raw.as_deref(), style.grid_column.as_ref());
    let row_default = grid_area_omitted_side(&rs);
    let col_default = grid_area_omitted_side(&cs);
    out.insert("grid-area", shorthand(&[&rs, &cs, &re, &ce], &[row_default, row_default, col_default]));
    out.insert("grid-row", shorthand(&[&rs, &re], &[row_default]));
    out.insert("grid-column", shorthand(&[&cs, &ce], &[col_default]));
    out.insert("grid-row-start", rs);
    out.insert("grid-row-end", re);
    out.insert("grid-column-start", cs);
    out.insert("grid-column-end", ce);
    for name in ["grid-auto-columns", "grid-auto-rows", "grid-template-areas", "grid-template"] {
        if let Some(text) = sampled(style, name) { out.insert(name, text); }
    }
    if style.display != crate::Display::Grid {
        if style.grid_template_rows.is_empty() { out.insert("grid-template-rows", "none".into()); }
        if style.grid_template_columns.is_empty() && !style.grid_template_columns_subgrid { out.insert("grid-template-columns", "none".into()); }
    }
}
