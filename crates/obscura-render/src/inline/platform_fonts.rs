use super::FontDeclaration;
use cosmic_text::fontdb::{Database, Source};
use std::sync::Arc;

const SERIF: &str = "\0serif";
const SANS: &str = "\0sans-serif";
const MONO: &str = "\0monospace";
const SYSTEM: &str = "\0system-ui";

pub(super) fn nearest_weight(requested: u16, available: &[u16]) -> u16 {
    let score = weight_score(requested);
    available.iter().copied()
        .min_by_key(|&weight| (score.abs_diff(weight_score(weight)), std::cmp::Reverse(weight)))
        .unwrap_or(requested)
}

#[cfg(target_os = "linux")]
fn weight_score(weight: u16) -> i32 {
    static SCALE: std::sync::OnceLock<Option<[i32; 1001]>> = std::sync::OnceLock::new();
    let scale = SCALE.get_or_init(|| {
        fontconfig::Fontconfig::new()?;
        // SAFETY: the symbol has Fontconfig's documented signature and is called before releasing the handle.
        unsafe {
            let library = libc::dlopen(c"libfontconfig.so.1".as_ptr(), libc::RTLD_LAZY | libc::RTLD_NOLOAD);
            if library.is_null() { return None; }
            let symbol = libc::dlsym(library, c"FcWeightFromOpenTypeDouble".as_ptr());
            let weights = if symbol.is_null() {
                None
            } else {
                let convert = std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(f64) -> f64>(symbol);
                Some(std::array::from_fn(|i| convert(i.max(1) as f64) as i32))
            };
            libc::dlclose(library);
            weights
        }
    });
    scale.as_ref().map_or(i32::from(weight), |scale| scale[usize::from(weight.min(1000))])
}

#[cfg(not(target_os = "linux"))]
fn weight_score(weight: u16) -> i32 { i32::from(weight) }

pub(super) fn key(name: &str, quoted: bool) -> Option<&'static str> {
    if quoted { return None; }
    match name {
        "serif" => Some(SERIF),
        "sans-serif" => Some(SANS),
        "monospace" => Some(MONO),
        "system-ui" => Some(SYSTEM),
        _ => None,
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| fontconfig::Fontconfig::new().is_some())
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn available() -> bool { false }

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn load(db: &mut Database, declarations: &mut Vec<FontDeclaration>) {
    let mut files = std::collections::HashMap::new();
    for (key, faces) in native::generic_files() {
        let mut ids = Vec::new();
        for (path, index) in faces {
            let loaded = files.entry(path).or_insert_with_key(|path| {
                let ids = std::fs::read(path).ok()
                    .map(|bytes| db.load_font_source(Source::Binary(Arc::new(bytes)))).unwrap_or_default();
                declarations.extend(ids.iter().map(|&id| (id, None, None, None, None, None)));
                ids
            });
            if let Some(&id) = loaded.iter().find(|&&id| db.face(id).is_some_and(|face| face.index == index)) {
                if !ids.contains(&id) { ids.push(id); }
            }
        }
        declarations.extend(ids.into_iter().map(|id| (id, Some(key.to_owned()), None, None, None, None)));
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn load(_: &mut Database, _: &mut Vec<FontDeclaration>) {}

type FontBytes = dyn AsRef<[u8]> + Send + Sync;
static NAMED_SOURCES: std::sync::Mutex<Vec<std::sync::Weak<FontBytes>>> = std::sync::Mutex::new(Vec::new());

pub(super) fn named_faces(name: &str) -> Arc<[cosmic_text::fontdb::FaceInfo]> {
    use std::sync::{Mutex, OnceLock};
    type CachedFaces = std::collections::HashMap<String, Arc<[cosmic_text::fontdb::FaceInfo]>>;
    static CACHE: OnceLock<Mutex<CachedFaces>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(faces) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return Arc::clone(faces);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    let files = native::named_files(name);
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let files: Vec<(std::path::PathBuf, u32)> = Vec::new();
    let mut loaded = std::collections::HashMap::new();
    let mut db = Database::new();
    let mut faces = Vec::new();
    for (path, index) in files {
        let ids = loaded.entry(path).or_insert_with_key(|path| {
            std::fs::read(path).ok().map(|bytes| {
                let bytes: Arc<FontBytes> = Arc::new(bytes);
                let mut named = NAMED_SOURCES.lock().unwrap_or_else(|e| e.into_inner());
                named.retain(|source| source.strong_count() > 0);
                named.push(Arc::downgrade(&bytes));
                db.load_font_source(Source::Binary(bytes))
            }).unwrap_or_default()
        });
        faces.extend(ids.iter().filter_map(|&id| db.face(id).filter(|face| face.index == index)).cloned());
    }
    let faces: Arc<[_]> = faces.into();
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= 64 { cache.clear(); }
    Arc::clone(cache.entry(name.to_owned()).or_insert(faces))
}

pub(super) fn is_named_face(face: &usvg::fontdb::FaceInfo) -> bool {
    let usvg::fontdb::Source::Binary(bytes) = &face.source;
    NAMED_SOURCES.lock().unwrap_or_else(|e| e.into_inner()).iter()
        .any(|source| source.as_ptr() as *const () == Arc::as_ptr(bytes) as *const ())
}

#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn glyph_file(ch: char) -> Option<(std::path::PathBuf, u32)> {
    native::glyph_file(ch)
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn glyph_file(_: char) -> Option<(std::path::PathBuf, u32)> { None }

#[cfg(windows)]
pub(super) fn common_files() -> Vec<std::path::PathBuf> {
    let root = std::env::var_os("SYSTEMROOT").unwrap_or_else(|| r"C:\Windows".into());
    let fonts = std::path::Path::new(&root).join("Fonts");
    ["segoeui.ttf", "msyh.ttc", "msjh.ttc", "YuGothR.ttc", "malgun.ttf", "Nirmala.ttc", "Nirmala.ttf",
        "LeelawUI.ttf", "ebrima.ttf", "gadugi.ttf", "seguisym.ttf"].map(|file| fonts.join(file)).into()
}

#[cfg(not(windows))]
pub(super) fn common_files() -> Vec<std::path::PathBuf> { Vec::new() }

pub(super) fn character_face(ch: char) -> Option<cosmic_text::fontdb::FaceInfo> {
    if !super::is_system_fallback_candidate(ch) { return None; }
    let face = super::system_font_face(ch)?;
    face.database().face(face.id).cloned()
}

pub(super) fn use_bundled_emoji() -> bool {
    static USE_BUNDLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *USE_BUNDLED.get_or_init(|| !available() || glyph_file('👪').is_some())
}

/// `gfx::QueryFontconfig`; an empty family is its empty query.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn render_settings(family: &str, pixel_size: i32, bold: bool, italic: bool) -> Option<super::render_params::FontconfigSettings> {
    type Key = (String, i32, bool, bool);
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<Key, Option<super::render_params::FontconfigSettings>>>> =
        std::sync::OnceLock::new();
    let key = (family.to_owned(), pixel_size, bold, italic);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(settings) = cache.lock().ok()?.get(&key) {
        return *settings;
    }
    let settings = native::render_settings(family, pixel_size, bold, italic);
    if let Ok(mut cache) = cache.lock() {
        cache.insert(key, settings);
    }
    settings
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub(super) fn render_settings(_: &str, _: i32, _: bool, _: bool) -> Option<super::render_params::FontconfigSettings> { None }

#[cfg(all(unix, not(target_os = "macos")))]
mod native {
    use super::{MONO, SANS, SERIF, SYSTEM};
    use fontconfig::{CharSet, Fontconfig, ObjectSet, Pattern, FC_FAMILY, FC_FILE, FC_INDEX, FC_LANG, FC_SCALABLE};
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

    pub(super) fn named_files(name: &str) -> Vec<FaceFile> {
        let Some(fc) = Fontconfig::new() else { return Vec::new() };
        let alternate = [("courier", "courier new"), ("times", "times new roman"), ("arial", "helvetica")]
            .into_iter().find_map(|(first, second)| {
                if name == first { Some(second) } else if name == second { Some(first) } else { None }
            });
        let query = |name: &str| {
            let exact = family_files(&fc, name)?;
            if !exact.is_empty() { return Some(exact); }
            let family = CString::new(name).ok()?;
            let mut pattern = Pattern::new(&fc).ok()?;
            pattern.add_string(FC_FAMILY, &family).ok()?;
            pattern.config_substitute().ok()?;
            let configured = pattern.get_string(FC_FAMILY).ok()?;
            let (matched, first) = selected(&fc, &[&family])?;
            let compatible = super::super::metric_family(name)
                .is_some_and(|family| matched.eq_ignore_ascii_case(family));
            if !compatible && !matched.eq_ignore_ascii_case(configured)
                && !matches!(name, "sans" | "serif" | "monospace") {
                return None;
            }
            let mut files = family_files(&fc, &matched).unwrap_or_default();
            if files.is_empty() { files.push(first); }
            Some(files)
        };
        std::iter::once(name).chain(alternate).find_map(query).unwrap_or_default()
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

    pub(super) fn render_settings(family: &str, pixel_size: i32, bold: bool, italic: bool)
        -> Option<crate::inline::render_params::FontconfigSettings> {
        use fontconfig::{FC_ANTIALIAS, FC_AUTOHINT, FC_HINTING, FC_HINT_STYLE, FC_PIXEL_SIZE, FC_RGBA, FC_SCALABLE, FC_SLANT, FC_WEIGHT};
        use fontconfig_sys::{constants as fc, statics::LIB, FcPattern};
        let fc = Fontconfig::new()?;
        let mut query = Pattern::new(&fc).ok()?;
        let raw = query.as_mut_ptr();
        // SAFETY: `Fontconfig::new` succeeded, so the library is loaded; `raw` and every pattern below
        // are live fontconfig patterns owned by a `Pattern` or destroyed before return.
        unsafe {
            (LIB.FcPatternAddBool)(raw, FC_SCALABLE.as_ptr(), 1);
            (LIB.FcPatternAddString)(raw, c"fontwrapper".as_ptr(), c"SFNT".as_ptr().cast());
        }
        let read = |pattern: *mut FcPattern| {
            let mut settings = crate::inline::render_params::FontconfigSettings::default();
            let (mut flag, mut number) = (0, 0);
            // SAFETY: `pattern` is a live pattern; the out-pointers are locals.
            unsafe {
                if (LIB.FcPatternGetBool)(pattern, FC_ANTIALIAS.as_ptr(), 0, &mut flag) == fontconfig_sys::FcResultMatch {
                    settings.antialias = Some(flag != 0);
                }
                if (LIB.FcPatternGetBool)(pattern, FC_AUTOHINT.as_ptr(), 0, &mut flag) == fontconfig_sys::FcResultMatch {
                    settings.autohint = Some(flag != 0);
                }
                if (LIB.FcPatternGetBool)(pattern, FC_HINTING.as_ptr(), 0, &mut flag) == fontconfig_sys::FcResultMatch {
                    let mut style = fc::FC_HINT_NONE;
                    if flag != 0 {
                        (LIB.FcPatternGetInteger)(pattern, FC_HINT_STYLE.as_ptr(), 0, &mut style);
                    }
                    settings.hint_style = Some(style);
                }
                if (LIB.FcPatternGetInteger)(pattern, FC_RGBA.as_ptr(), 0, &mut number) == fontconfig_sys::FcResultMatch {
                    settings.subpixel_rendering = Some(!matches!(number, fc::FC_RGBA_NONE | fc::FC_RGBA_UNKNOWN));
                }
            }
            settings
        };
        if family.is_empty() {
            query.config_substitute().ok()?;
            query.default_substitute();
            // SAFETY: as above; the duplicate is destroyed before return.
            unsafe {
                let defaults = (LIB.FcPatternDuplicate)(raw);
                if defaults.is_null() { return None; }
                for object in [FC_FAMILY, FC_PIXEL_SIZE, fontconfig::FC_SIZE] {
                    (LIB.FcPatternDel)(defaults, object.as_ptr());
                }
                (LIB.FcConfigSubstituteWithPat)(std::ptr::null_mut(), defaults, raw, fontconfig_sys::FcMatchFont);
                let settings = read(defaults);
                (LIB.FcPatternDestroy)(defaults);
                return Some(settings);
            }
        }
        query.add_string(FC_FAMILY, &CString::new(family).ok()?).ok()?;
        // SAFETY: as above.
        unsafe { (LIB.FcPatternAddDouble)(raw, FC_PIXEL_SIZE.as_ptr(), f64::from(pixel_size)); }
        query.add_integer(FC_SLANT, if italic { fc::FC_SLANT_ITALIC } else { fc::FC_SLANT_ROMAN }).ok()?;
        query.add_integer(FC_WEIGHT, if bold { fc::FC_WEIGHT_BOLD } else { fc::FC_WEIGHT_NORMAL }).ok()?;
        let mut matched = query.font_match().ok()?;
        Some(read(matched.as_mut_ptr()))
    }

    pub(super) fn glyph_file(ch: char) -> Option<FaceFile> {
        use fontconfig_sys::{statics::LIB, FcResultMatch};

        let fc = Fontconfig::new()?;
        let mut pattern = Pattern::new(&fc).ok()?;
        pattern.add_string(FC_LANG, c"en-US").ok()?;
        unsafe { (LIB.FcPatternAddBool)(pattern.as_mut_ptr(), FC_SCALABLE.as_ptr(), 1); }
        let mut characters = CharSet::new(&fc).ok()?;
        characters.add_char(ch).ok()?;
        pattern.add_charset(characters).ok()?;
        let fonts = pattern.sort_fonts(fontconfig::UnicodeCoverage::NoTrim).ok()?;
        let result = fonts.iter().find_map(|mut candidate| {
            if !matches!(candidate.get_string(c"fontformat").ok()?, "TrueType" | "CFF") {
                return None;
            }
            let mut charset = std::ptr::null_mut();
            let mut scalable = 0;
            let raw = candidate.as_mut_ptr();
            let covers = unsafe {
                (LIB.FcPatternGetBool)(raw, FC_SCALABLE.as_ptr(), 0, &mut scalable) == FcResultMatch
                    && scalable != 0
                    && (LIB.FcPatternGetCharSet)(raw, c"charset".as_ptr(), 0, &mut charset) == FcResultMatch
                    && !charset.is_null()
                    && (LIB.FcCharSetHasChar)(charset, ch as u32) != 0
            };
            covers.then(|| file(&candidate)).flatten()
        });
        result
    }
}

pub(crate) fn configure_svg_fonts(svg: &mut usvg::fontdb::Database) {
    let (db, families) = super::base_font_database(false);
    let mut sources = std::collections::HashSet::new();
    for face in db.faces() {
        match &face.source {
            Source::Binary(bytes) if sources.insert(Arc::as_ptr(bytes) as *const ()) => {
                svg.load_font_source(usvg::fontdb::Source::Binary(bytes.clone()));
            }
            _ => {}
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
fn svg_font_selector() -> usvg::FontSelectionFn<'static> {
    let document_fonts = usvg::FontResolver::default_font_selector();
    Box::new(move |font, svg| {
        let names = svg_font_names(font);
        let stack = svg_family_stack(&names);
        let platform = svg_platform_fonts(&stack);
        let (db, families) = platform.as_ref();
        let known = |name: &str, quoted: bool| {
            let lower = name.to_lowercase();
            families.contains_key(&lower) || key(&lower, quoted).is_some()
                || super::bundled_family(&lower, quoted).is_some()
        };
        let document_only = |name: &str| svg.faces().any(|face| face.families.iter().any(|(family, _)| family.eq_ignore_ascii_case(name)));
        let first = names.iter().find(|&&(name, quoted)| known(name, quoted) || document_only(name));
        if first.is_some_and(|&(name, quoted)| !known(name, quoted)) {
            return document_fonts(font, svg);
        }
        let width = svg_font_width(font);
        let italic = font.style() != usvg::FontStyle::Normal;
        let resolved = super::resolve_font_for_character(Some(&stack), font.weight(), italic, width, families, None);
        let (Source::Binary(bytes), index) = db.face_source(resolved.font_id?)? else { return document_fonts(font, svg) };
        add_svg_face(svg, bytes, index).or_else(|| document_fonts(font, svg))
    })
}

fn svg_font_names(font: &usvg::Font) -> Vec<(&str, bool)> {
    font.families().iter().map(|family| match family {
        usvg::FontFamily::Serif => ("serif", false),
        usvg::FontFamily::SansSerif => ("sans-serif", false),
        usvg::FontFamily::Cursive => ("cursive", false),
        usvg::FontFamily::Fantasy => ("fantasy", false),
        usvg::FontFamily::Monospace => ("monospace", false),
        usvg::FontFamily::Named(name) => (name.as_str(), !name.eq_ignore_ascii_case("system-ui")),
    }).collect()
}

fn svg_family_stack(names: &[(&str, bool)]) -> String {
    let mut stack = String::new();
    for &(name, quoted) in names {
        if !stack.is_empty() { stack.push(','); }
        if quoted { cssparser::serialize_string(name, &mut stack).unwrap(); }
        else { stack.push_str(name); }
    }
    stack
}

fn svg_platform_fonts(stack: &str) -> std::borrow::Cow<'static, super::FontDatabase> {
    let base = super::base_font_database(false);
    let missing = super::discover_named_faces(Some(stack), &base.1);
    if missing.is_empty() {
        return std::borrow::Cow::Borrowed(base);
    }
    let (mut db, mut families) = base.clone();
    super::register_named_faces(&mut db, &mut families, missing);
    std::borrow::Cow::Owned((db, families))
}

fn svg_font_width(font: &usvg::Font) -> f32 {
    match font.stretch() {
        usvg::FontStretch::UltraCondensed => 50.,
        usvg::FontStretch::ExtraCondensed => 62.5,
        usvg::FontStretch::Condensed => 75.,
        usvg::FontStretch::SemiCondensed => 87.5,
        usvg::FontStretch::Normal => 100.,
        usvg::FontStretch::SemiExpanded => 112.5,
        usvg::FontStretch::Expanded => 125.,
        usvg::FontStretch::ExtraExpanded => 150.,
        usvg::FontStretch::UltraExpanded => 200.,
    }
}

fn add_svg_face(
    svg: &mut Arc<usvg::fontdb::Database>,
    bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    index: u32,
) -> Option<usvg::fontdb::ID> {
    let matches_source = |face: &&usvg::fontdb::FaceInfo| face.index == index &&
        matches!(&face.source, usvg::fontdb::Source::Binary(data)
            if Arc::as_ptr(&bytes) as *const () == Arc::as_ptr(data) as *const ());
    let present = svg.faces().find(matches_source).map(|face| face.id);
    present.or_else(|| {
        let added = Arc::make_mut(svg).load_font_source(usvg::fontdb::Source::Binary(bytes));
        added.into_iter().find(|&id| svg.face(id).is_some_and(|face| face.index == index))
    })
}

fn svg_system_face(
    svg: &mut Arc<usvg::fontdb::Database>,
    ch: char,
) -> Option<usvg::fontdb::ID> {
    use std::{collections::HashMap, path::PathBuf, sync::{Mutex, OnceLock}};

    type Sources = HashMap<PathBuf, Arc<Vec<u8>>>;
    static SOURCES: OnceLock<Mutex<Sources>> = OnceLock::new();

    let face = super::system_font_face(ch)?;
    let db = face.database();
    let (source, index) = db.face_source(face.id)?;
    let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = match source {
        Source::Binary(bytes) | Source::SharedFile(_, bytes) => bytes,
        Source::File(path) => {
            let mut sources = SOURCES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
            if let Some(bytes) = sources.get(&path) {
                bytes.clone()
            } else {
                let bytes = Arc::new(std::fs::read(&path).ok()?);
                const MAX_BYTES: usize = 64 * 1024 * 1024;
                if bytes.len() <= MAX_BYTES {
                    if sources.values().map(|bytes| bytes.len()).sum::<usize>() + bytes.len() > MAX_BYTES {
                        sources.clear();
                    }
                    sources.insert(path, Arc::clone(&bytes));
                }
                bytes
            }
        }
    };
    add_svg_face(svg, bytes, index)
}

fn svg_named_fallback(
    font: &usvg::Font,
    ch: char,
    used: &[usvg::fontdb::ID],
    svg: &mut Arc<usvg::fontdb::Database>,
) -> Option<usvg::fontdb::ID> {
    let names = svg_font_names(font);
    let stack = svg_family_stack(&names);
    let platform = svg_platform_fonts(&stack);
    let (db, families) = platform.as_ref();
    let width = svg_font_width(font);
    let italic = font.style() != usvg::FontStyle::Normal;
    for (name, quoted) in names {
        let lower = name.to_lowercase();
        let generic = key(&lower, quoted);
        let family = generic.and_then(|generic| families.get(generic))
            .or_else(|| generic.is_none().then(|| families.get(&lower)).flatten())
            .or_else(|| super::bundled_family(&lower, quoted).and_then(|family| families.get(&family.to_lowercase())));
        if let Some(family) = family {
            let Some(id) = super::select_loaded_face(family, font.weight(), italic, width, Some(ch))
                .and_then(|face| face.font_id).filter(|&id| super::face_covers(db, id, ch)) else { continue };
            if let Some((Source::Binary(bytes), index)) = db.face_source(id) {
                if let Some(id) = add_svg_face(svg, bytes, index).filter(|id| !used.contains(id)) {
                    return Some(id);
                }
            }
        } else if let Some(id) = svg_document_face(font, name, ch, svg).filter(|id| !used.contains(id)) {
            return Some(id);
        }
    }
    None
}

fn svg_document_face(
    font: &usvg::Font,
    name: &str,
    ch: char,
    svg: &usvg::fontdb::Database,
) -> Option<usvg::fontdb::ID> {
    use usvg::fontdb::{Family, Query, Weight};
    let family = svg.faces().flat_map(|face| &face.families)
        .find_map(|(family, _)| family.eq_ignore_ascii_case(name).then_some(family))?;
    let id = svg.query(&Query {
        families: &[Family::Name(family)],
        weight: Weight(font.weight()),
        stretch: font.stretch().into(),
        style: font.style().into(),
    })?;
    svg.with_face_data(id, |data, index| {
        let face = cosmic_text::ttf_parser::Face::parse(data, index).ok()?;
        (face.glyph_index(ch)?.0 != 0).then_some(id)
    }).flatten()
}

pub(crate) fn svg_font_resolver() -> usvg::FontResolver<'static> {
    use usvg::layout::{Script, UnicodeScript};

    let fallback = usvg::FontResolver::default_fallback_selector();
    usvg::FontResolver {
        select_font: svg_font_selector(),
        select_fallback: Box::new(move |font, ch, used, svg| {
            if let Some(id) = svg_named_fallback(font, ch, used, svg) {
                return Some(id);
            }
            if ch.script() == Script::Unknown {
                return None;
            }
            if !super::is_system_fallback_candidate(ch) {
                return if super::is_private_use(ch) { None } else { fallback(font, ch, used, svg) };
            }
            svg_system_face(svg, ch).filter(|id| !used.contains(id))
                .or_else(|| fallback(font, ch, used, svg))
                .or_else(|| {
                    let mut utf8 = [0; 4];
                    if !super::text_may_need_emoji_font(ch.encode_utf8(&mut utf8)) {
                        return None;
                    }
                    let db = &super::base_font_database(true).0;
                    let face = db.faces().find(|face| super::face_covers(db, face.id, ch))?;
                    let Source::Binary(bytes) = &face.source else { return None };
                    add_svg_face(svg, Arc::clone(bytes), face.index).filter(|id| !used.contains(id))
                })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod font_config { include!("../../tests/support/font_config.rs"); }

    #[test]
    fn svg_text_selects_the_face_html_text_selects() {
        if font_config::rerun("inline::platform_fonts::tests::svg_text_selects_the_face_html_text_selects",
            &["named-font.conf"]) { return; }
        let mut svg = usvg::fontdb::Database::new();
        configure_svg_fonts(&mut svg);
        let svg = Arc::new(svg);
        let base = crate::inline::base_font_database(false);
        for family in ["serif", "sans-serif", "monospace", "system-ui", "cursive", "Times", "Helvetica", "Courier",
            "Arial", "Times New Roman", "Courier New", "Unknown Family, Helvetica", "Unknown Family",
            "Unknown Family, Rectangle Fixture, monospace"] {
            let (mut html_db, mut html_families) = base.clone();
            let discovered = crate::inline::discover_named_faces(Some(family), &html_families);
            crate::inline::register_named_faces(&mut html_db, &mut html_families, discovered);
            for (weight, style, italic) in [1, 250, 400, 450, 550, 599, 650, 700, 801, 1000].into_iter()
                .flat_map(|weight| [(weight, "normal", false), (weight, "italic", true), (weight, "oblique", true)]) {
                let markup = format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'><text y='30' \
                    style='font-family:{family};font-weight:{weight};font-style:{style};font-size:20px'>AAAA</text></svg>");
                let mut options = usvg::Options::default();
                options.fontdb = Arc::clone(&svg);
                options.font_resolver = svg_font_resolver();
                let tree = usvg::Tree::from_str(&markup, &options).unwrap();
                let Some(usvg::Node::Text(text)) = tree.root().children().first() else { panic!("{family}: no text") };
                let glyph = &text.layouted()[0].positioned_glyphs[0];
                let html = crate::inline::resolve_font_for_character(Some(family), weight, italic, 100., &html_families, None);
                let (Source::Binary(expected), index) = html_db.face_source(html.font_id.unwrap()).unwrap() else { panic!() };
                let face = tree.fontdb().face(glyph.font).unwrap();
                let usvg::fontdb::Source::Binary(actual) = &face.source;
                assert!(Arc::as_ptr(actual) as *const () == Arc::as_ptr(&expected) as *const () && face.index == index,
                    "{family} {weight} {style}: SVG used {:?}, HTML used {}", face.families, html.family.internal);
            }
        }
    }

    #[test]
    fn svg_relative_font_weights_follow_the_css_table() {
        let mut svg = usvg::fontdb::Database::new();
        configure_svg_fonts(&mut svg);
        let svg = Arc::new(svg);
        let mut options = usvg::Options::default();
        options.fontdb = Arc::clone(&svg);
        options.font_resolver = svg_font_resolver();
        for inherited in [1, 100, 349, 350, 549, 550, 749, 750, 899, 900, 1000] {
            for relative in ["bolder", "lighter"] {
                let markup = format!("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'>\
                    <g font-weight='{inherited}'><text y='30' font-weight='{relative}' font-size='20'>Wavy</text></g></svg>");
                let tree = usvg::Tree::from_str(&markup, &options).unwrap();
                fn first_text(group: &usvg::Group) -> Option<&usvg::Text> {
                    group.children().iter().find_map(|node| match node {
                        usvg::Node::Text(text) => Some(text.as_ref()),
                        usvg::Node::Group(group) => first_text(group),
                        _ => None,
                    })
                }
                let text = first_text(tree.root()).expect("no text");
                let expected = crate::style::computed_font_weight(Some(relative), inherited);
                assert_eq!(text.chunks()[0].spans()[0].font().weight(), expected, "{relative} of {inherited}");
            }
        }
    }

    #[test]
    fn svg_text_keeps_the_primary_face_around_a_named_character_fallback() {
        if font_config::rerun(
            "inline::platform_fonts::tests::svg_text_keeps_the_primary_face_around_a_named_character_fallback",
            &["named-font.conf"],
        ) {
            return;
        }
        let mut fonts = usvg::fontdb::Database::new();
        configure_svg_fonts(&mut fonts);
        let mut options = usvg::Options::default();
        options.fontdb = Arc::new(fonts);
        options.font_resolver = svg_font_resolver();
        let svg = usvg::Tree::from_str(
            "<svg xmlns='http://www.w3.org/2000/svg' width='300' height='90'>\
              <text x='20' y='55' font-family='Liberation Sans, DejaVu Sans, sans-serif' font-weight='700' font-size='30'>A نص Z</text>\
              </svg>",
            &options,
        ).unwrap();
        let Some(usvg::Node::Text(text)) = svg.root().children().first() else { panic!("missing SVG text") };
        let glyphs: Vec<_> = text.layouted().iter().flat_map(|span| &span.positioned_glyphs).collect();
        assert_eq!(glyphs.len(), 6);
        let advance: f32 = glyphs.iter().map(|glyph| {
            let face = svg.fontdb().with_face_data(glyph.font, |data, index| {
                cosmic_text::ttf_parser::Face::parse(data, index).unwrap().units_per_em()
            }).unwrap();
            glyph.advance() * glyph.font_size() / f32::from(face)
        }).sum();
        for glyph in &glyphs {
            assert_ne!(glyph.id.0, 0, "{:?}", glyph.text);
            let face = svg.fontdb().face(glyph.font).unwrap();
            let expected = if glyph.text.is_ascii() { "LiberationSans-Bold" } else { "DejaVuSans-Bold" };
            assert_eq!(face.post_script_name, expected, "{:?}", glyph.text);
        }
        assert!((advance - 107.8125).abs() < 0.125, "{advance}");
    }

    #[test]
    fn svg_text_and_html_select_the_same_installed_fallback() {
        let ch = '\u{8a0}';
        let mut system = Database::new();
        let data = include_bytes!("../../../../vendor/cosmic-text/fonts/NotoSansArabic.ttf");
        system.load_font_source(Source::Binary(Arc::new(data.as_slice())));
        super::super::SYSTEM_FONT_DATABASE.set(system).unwrap();

        let html = obscura_dom::parse_html(&format!(
            "<p id='copy' style='font:30px sans-serif'>A {ch} Z</p>"
        ));
        let copy = html.get_element_by_id("copy").unwrap();
        let laid = crate::dom::layout_dom(&html, (240., 80.));
        let text_engine = &laid.text_engine;
        let item = laid.ifc_items[&copy];
        let buffer = &text_engine.items[item].buffer;
        let html_glyph = buffer.layout_runs().flat_map(|run| run.glyphs)
            .find(|glyph| glyph.start == 2).unwrap();
        assert_ne!(html_glyph.glyph_id, 0);
        let expected = text_engine.font_system.db().face(html_glyph.font_id).unwrap();

        let mut fonts = usvg::fontdb::Database::new();
        configure_svg_fonts(&mut fonts);
        let mut options = usvg::Options::default();
        options.fontdb = Arc::new(fonts);
        options.font_resolver = svg_font_resolver();
        let markup = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='240' height='80'>\
            <text y='45' font-family='sans-serif' font-size='30'>A {ch} Z</text></svg>"
        );
        let svg = usvg::Tree::from_str(&markup, &options).unwrap();
        let Some(usvg::Node::Text(text)) = svg.root().children().first() else { panic!("missing SVG text") };
        let glyph = text.layouted().iter().flat_map(|span| &span.positioned_glyphs)
            .find(|glyph| glyph.text.starts_with(ch)).unwrap();
        assert_ne!(glyph.id.0, 0);
        assert_eq!(svg.fontdb().face(glyph.font).unwrap().post_script_name, expected.post_script_name);
    }
}
