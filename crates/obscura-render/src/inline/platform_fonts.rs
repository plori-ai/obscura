use super::FontDeclaration;
use cosmic_text::fontdb::{Database, Source};
use std::sync::Arc;

const SERIF: &str = "\0serif";
const SANS: &str = "\0sans-serif";
const MONO: &str = "\0monospace";
const SYSTEM: &str = "\0system-ui";

pub(super) fn key(name: &str, quoted: bool) -> Option<&'static str> {
    match name {
        "times new roman" | "times" => Some(SERIF),
        "arial" | "helvetica" => Some(SANS),
        "courier new" | "courier" => Some(MONO),
        "serif" if !quoted => Some(SERIF),
        "sans-serif" if !quoted => Some(SANS),
        "monospace" if !quoted => Some(MONO),
        "system-ui" if !quoted => Some(SYSTEM),
        _ => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn load(db: &mut Database, declarations: &mut Vec<FontDeclaration>) {
    let mut files = std::collections::HashMap::new();
    for (key, faces) in native::generic_files() {
        let mut ids = Vec::new();
        for (path, index) in faces {
            let loaded = files.entry(path).or_insert_with_key(|path|
                std::fs::read(path).ok().map(|bytes| db.load_font_source(Source::Binary(Arc::new(bytes)))).unwrap_or_default());
            if let Some(&id) = loaded.iter().find(|&&id| db.face(id).is_some_and(|face| face.index == index)) {
                if !ids.contains(&id) { ids.push(id); }
            }
        }
        declarations.extend(ids.into_iter().map(|id| (id, Some(key.to_owned()), None, None, None, None)));
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn load(_: &mut Database, _: &mut Vec<FontDeclaration>) {}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn glyph_file(ch: char) -> Option<(std::path::PathBuf, u32)> {
    native::glyph_file(ch)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn glyph_file(_: char) -> Option<(std::path::PathBuf, u32)> { None }

#[cfg(all(unix, not(target_os = "macos")))]
mod native {
    use super::{MONO, SANS, SERIF, SYSTEM};
    use fontconfig::{CharSet, Fontconfig, ObjectSet, Pattern, FC_FAMILY, FC_FILE, FC_INDEX};
    use std::{collections::HashMap, ffi::{CStr, CString}, path::PathBuf};

    type FaceFile = (PathBuf, u32);

    fn file(pattern: &Pattern<'_>) -> Option<FaceFile> {
        Some((pattern.filename().ok()?.into(), pattern.face_index().ok()? as u32 & 0xffff))
    }

    fn selected(fc: &Fontconfig, names: &[&CStr]) -> Option<(String, FaceFile)> {
        let mut pattern = Pattern::new(fc).ok()?;
        for name in names { pattern.add_string(FC_FAMILY, name).ok()?; }
        let matched = pattern.font_match().ok()?;
        Some((matched.get_string(FC_FAMILY).ok()?.to_owned(), file(&matched)?))
    }

    fn family_files(fc: &Fontconfig, family: &str) -> Option<Vec<FaceFile>> {
        let mut pattern = Pattern::new(fc).ok()?;
        pattern.add_string(FC_FAMILY, &CString::new(family).ok()?).ok()?;
        let mut objects = ObjectSet::new(fc).ok()?;
        objects.add(FC_FILE).ok()?;
        objects.add(FC_INDEX).ok()?;
        let fonts = fontconfig::list_fonts(&pattern, Some(&objects)).ok()?;
        Some(fonts.iter().filter_map(|pattern| file(&pattern)).collect())
    }

    pub(super) fn generic_files() -> Vec<(&'static str, Vec<FaceFile>)> {
        let Some(fc) = Fontconfig::new() else { return Vec::new() };
        let mut files = HashMap::new();
        let mut generics = Vec::new();
        for (key, names) in [(SERIF, &[c"Times New Roman", c"serif"][..]), (SANS, &[c"Arial", c"sans-serif"]),
            (MONO, &[c"Courier New", c"monospace"]), (SYSTEM, &[c"system-ui"])] {
            let Some((family, first)) = selected(&fc, names) else { continue };
            let faces = files.entry(family).or_insert_with_key(|family| family_files(&fc, family).unwrap_or_default());
            let mut ordered = Vec::with_capacity(faces.len() + 1);
            ordered.push(first);
            ordered.extend_from_slice(faces);
            generics.push((key, ordered));
        }
        generics
    }

    pub(super) fn glyph_file(ch: char) -> Option<FaceFile> {
        let fc = Fontconfig::new()?;
        let mut pattern = Pattern::new(&fc).ok()?;
        pattern.add_string(FC_FAMILY, c"sans").ok()?;
        let mut characters = CharSet::new(&fc).ok()?;
        characters.add_char(ch).ok()?;
        pattern.add_charset(characters).ok()?;
        let matched = pattern.font_match().ok()?;
        let face = file(&matched);
        face
    }
}

pub(crate) fn configure_svg_fonts(svg: &mut usvg::fontdb::Database) {
    let (db, families) = super::base_font_database(false);
    let mut sources = std::collections::HashSet::new();
    for face in db.faces() {
        if let Source::Binary(bytes) = &face.source {
            if sources.insert(Arc::as_ptr(bytes) as *const ()) {
                svg.load_font_source(usvg::fontdb::Source::Binary(bytes.clone()));
            }
        }
    }
    let family = |name| super::resolve_loaded_font(Some(name), 400, false, families).family.internal.to_string();
    svg.set_serif_family(family("serif"));
    svg.set_sans_serif_family(family("sans-serif"));
    svg.set_monospace_family(family("monospace"));
}

/// Select SVG text faces with the HTML family resolver, so a family name or
/// generic resolves to the same face in SVG as in HTML. Families only the SVG
/// database knows (web fonts loaded for the document) keep usvg's own query.
pub(crate) fn svg_font_selector() -> usvg::FontSelectionFn<'static> {
    let document_fonts = usvg::FontResolver::default_font_selector();
    Box::new(move |font, svg| {
        let (db, families) = super::base_font_database(false);
        let names: Vec<String> = font.families().iter().map(|family| match family {
            usvg::FontFamily::Serif => "serif".into(),
            usvg::FontFamily::SansSerif => "sans-serif".into(),
            usvg::FontFamily::Cursive => "cursive".into(),
            usvg::FontFamily::Fantasy => "fantasy".into(),
            usvg::FontFamily::Monospace => "monospace".into(),
            usvg::FontFamily::Named(name) => name.clone(),
        }).collect();
        let known = |name: &str| {
            let lower = name.to_ascii_lowercase();
            families.contains_key(&lower) || key(&lower, false).is_some()
                || super::bundled_family_for_css_token(&lower).is_some()
        };
        let document_only = |name: &str| svg.faces().any(|face| face.families.iter().any(|(family, _)| family.eq_ignore_ascii_case(name)));
        let first = names.iter().position(|name| known(name) || document_only(name)).unwrap_or(names.len());
        if names.get(first).is_some_and(|name| !known(name)) {
            return document_fonts(font, svg);
        }
        let width = match font.stretch() {
            usvg::FontStretch::UltraCondensed => 50.,
            usvg::FontStretch::ExtraCondensed => 62.5,
            usvg::FontStretch::Condensed => 75.,
            usvg::FontStretch::SemiCondensed => 87.5,
            usvg::FontStretch::Normal => 100.,
            usvg::FontStretch::SemiExpanded => 112.5,
            usvg::FontStretch::Expanded => 125.,
            usvg::FontStretch::ExtraExpanded => 150.,
            usvg::FontStretch::UltraExpanded => 200.,
        };
        let stack = names[first..].join(",");
        let italic = font.style() != usvg::FontStyle::Normal;
        let resolved = super::resolve_font_for_character(Some(&stack), font.weight(), italic, width, families, None);
        let (Source::Binary(bytes), index) = db.face_source(resolved.font_id?)? else { return document_fonts(font, svg) };
        let source = Arc::as_ptr(&bytes) as *const ();
        let id = svg.faces().find(|face| face.index == index && matches!(&face.source,
            usvg::fontdb::Source::Binary(svg_bytes) if Arc::as_ptr(svg_bytes) as *const () == source)).map(|face| face.id);
        id.or_else(|| document_fonts(font, svg))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_text_selects_the_face_html_text_selects() {
        let mut svg = usvg::fontdb::Database::new();
        configure_svg_fonts(&mut svg);
        let svg = Arc::new(svg);
        let (db, families) = crate::inline::base_font_database(false);
        for family in ["serif", "sans-serif", "monospace", "system-ui", "cursive", "Times", "Helvetica", "Courier",
            "Arial", "Times New Roman", "Courier New", "Unknown Family, Helvetica", "Unknown Family"] {
            for (weight, style, italic) in [(400, "normal", false), (700, "normal", false), (400, "italic", true), (700, "oblique", true)] {
                let markup = format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'><text y='30' \
                    style='font-family:{family};font-weight:{weight};font-style:{style};font-size:20px'>Wavy</text></svg>");
                let mut options = usvg::Options::default();
                options.fontdb = Arc::clone(&svg);
                options.font_resolver.select_font = svg_font_selector();
                let tree = usvg::Tree::from_str(&markup, &options).unwrap();
                let Some(usvg::Node::Text(text)) = tree.root().children().first() else { panic!("{family}: no text") };
                let glyph = &text.layouted()[0].positioned_glyphs[0];
                let html = crate::inline::resolve_font_for_character(Some(family), weight, italic, 100., families, None);
                let (Source::Binary(expected), index) = db.face_source(html.font_id.unwrap()).unwrap() else { panic!() };
                let face = svg.face(glyph.font).unwrap();
                let usvg::fontdb::Source::Binary(actual) = &face.source;
                assert!(Arc::as_ptr(actual) as *const () == Arc::as_ptr(&expected) as *const () && face.index == index,
                    "{family} {weight} {style}: SVG used {:?}, HTML used {}", face.families, html.family.internal);
            }
        }
    }
}
