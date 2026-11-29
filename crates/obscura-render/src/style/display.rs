pub(super) fn specified(value: &str) -> Option<&'static str> {
    let text = value.trim().to_ascii_lowercase();
    let legacy = match text.as_str() {
        "none" => "none", "contents" => "contents", "inline-block" => "inline-block",
        "inline-flex" | "-webkit-inline-flex" => "inline-flex", "inline-grid" => "inline-grid",
        "inline-table" => "inline-table", "-webkit-flex" => "flex",
        "table-cell" => "table-cell", "table-caption" => "table-caption", "table-column" => "table-column",
        "table-column-group" => "table-column-group", "table-row" => "table-row", "table-row-group" => "table-row-group",
        "table-header-group" => "table-header-group", "table-footer-group" => "table-footer-group",
        "ruby-text" => "ruby-text", "-webkit-box" => "-webkit-box", "-webkit-inline-box" => "-webkit-inline-box",
        _ => "",
    };
    if !legacy.is_empty() { return Some(legacy); }
    let mut outer = None;
    let mut inner = None;
    let mut list = false;
    for word in text.split_ascii_whitespace() {
        match word {
            "block" | "inline" if outer.is_none() => outer = Some(word),
            "flow" | "flow-root" | "table" | "grid" | "flex" | "ruby" | "math" if inner.is_none() => inner = Some(word),
            "list-item" if !list => list = true,
            _ => return None,
        }
    }
    if !list && outer.is_none() && inner.is_none() { return None; }
    let inner = inner.unwrap_or("flow");
    let inline = outer.map_or(matches!(inner,"ruby"|"math"), |v| v == "inline");
    Some(match (inline,inner,list) {
        (true,"flow",true) => "inline list-item", (false,"flow",true) => "list-item",
        (true,"flow-root",true) => "inline flow-root list-item", (false,"flow-root",true) => "flow-root list-item",
        (true,"flow",false) => "inline", (false,"flow",false) => "block",
        (true,"flow-root",false) => "inline-block", (false,"flow-root",false) => "flow-root",
        (true,"table",false) => "inline-table", (false,"table",false) => "table",
        (true,"flex",false) => "inline-flex", (false,"flex",false) => "flex",
        (true,"grid",false) => "inline-grid", (false,"grid",false) => "grid",
        (true,"ruby",false) => "ruby", (false,"ruby",false) => "block ruby",
        (true,"math",false) => "math", (false,"math",false) => "block math",
        _ => return None,
    })
}
