use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use cssparser::{Parser, ParserInput, Token};

pub(crate) type Rules = HashMap<String, HashMap<(String, String), Vec<u32>>>;
pub(crate) type Features = Option<Arc<BTreeMap<[u8; 4], u32>>>;

fn kind(name: &str) -> bool {
    matches!(name, "annotation" | "ornaments" | "stylistic" | "swash" | "styleset" | "character-variant")
}

pub(crate) fn rule(rules: &mut Rules, families: &str, body: &str) {
    obscura_dom::font_features::visit_values(body, |kind, key, values| {
        for family in families.split(',') {
            rules.entry(family.trim().trim_matches(['\'', '"']).to_ascii_lowercase()).or_default()
                .insert((kind.to_owned(), key.to_owned()), values.clone());
        }
    });
}

fn alternates(value: &str) -> Option<Vec<(String, Vec<String>)>> {
    let mut input = ParserInput::new(value);
    let mut p = Parser::new(&mut input);
    let mut functions = Vec::new();
    while !p.is_exhausted() {
        let (name, args) = match p.next().ok()?.clone() {
            Token::Ident(v) if v.eq_ignore_ascii_case("historical-forms") => ("historical-forms".into(), Vec::new()),
            Token::Function(v) => {
                let name = v.to_ascii_lowercase();
                if !kind(&name) { return None; }
                let args = p.parse_nested_block::<_, _, ()>(|p| p.parse_comma_separated(|p| {
                    let id = p.expect_ident_cloned()?;
                    if matches!(id.to_ascii_lowercase().as_str(), "initial" | "inherit" | "unset" | "revert" | "revert-layer" | "revert-rule" | "default") {
                        return Err(p.new_custom_error(()));
                    }
                    Ok(id.to_string())
                })).ok()?;
                if args.len() != 1 && !matches!(name.as_str(), "styleset" | "character-variant") { return None; }
                (name, args)
            }
            _ => return None,
        };
        if functions.iter().any(|(n, _)| n == &name) { return None; }
        functions.push((name, args));
    }
    (!functions.is_empty()).then_some(functions)
}

pub(crate) fn specified(value: &str) -> Option<String> {
    if value.eq_ignore_ascii_case("normal") { return Some("normal".into()); }
    let order = ["stylistic", "historical-forms", "styleset", "character-variant", "swash", "ornaments", "annotation"];
    let mut functions = alternates(value)?;
    functions.sort_by_key(|(name, _)| order.iter().position(|kind| kind == name));
    let mut css = Vec::new();
    for (kind, args) in functions {
        if args.is_empty() { css.push(kind); continue; }
        let mut names = Vec::new();
        for arg in args {
            let mut ident = String::new();
            cssparser::serialize_identifier(&arg, &mut ident).ok()?;
            names.push(ident);
        }
        css.push(format!("{kind}({})", names.join(", ")));
    }
    Some(css.join(" "))
}

pub(crate) fn resolve(style: &crate::LayoutStyle, rules: &Rules) -> Features {
    if rules.is_empty() { return None; }
    let value = style.font_properties.as_ref()?.get("font-variant-alternates")?;
    let family = style.font_family.as_deref()?.split(',').find_map(|family|
        rules.get(&family.trim().trim_matches(['\'', '"']).to_ascii_lowercase()))?;
    let mut features = BTreeMap::new();
    for (kind, names) in alternates(value)? {
        for name in names {
            let Some(values) = family.get(&(kind.clone(), name)) else { continue; };
            match kind.as_str() {
                "styleset" | "character-variant" => {
                    let character = kind == "character-variant";
                    let count = if character { 1 } else { values.len() };
                    for &index in &values[..count] {
                        if !(1..=99).contains(&index) { continue; }
                        let mut tag = if character { *b"cv00" } else { *b"ss00" };
                        tag[2] += (index / 10) as u8;
                        tag[3] += (index % 10) as u8;
                        features.insert(tag, if character { values.get(1).copied().unwrap_or(1) } else { 1 });
                    }
                }
                "swash" => { features.insert(*b"swsh", values[0]); features.insert(*b"cswh", values[0]); }
                "annotation" => { features.insert(*b"nalt", values[0]); }
                "ornaments" => { features.insert(*b"ornm", values[0]); }
                "stylistic" => { features.insert(*b"salt", values[0]); }
                _ => {}
            }
        }
    }
    (!features.is_empty()).then(|| Arc::new(features))
}
