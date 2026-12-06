fn locale_delimiters(language: &str) -> [char; 4] {
    let language = language.to_ascii_lowercase();
    let mut tag = language.as_str();
    loop {
        match tag {
            "fr" | "hy" | "oc" | "yav" => return ['«', '»', '«', '»'],
            "dua" | "ksf" | "nb" | "nn" | "no" | "rw" => return ['«', '»', '‘', '’'],
            "ast" | "blo" | "bm" | "br" | "ca" | "dyo" | "el" | "es-us" | "eu" | "ewo" | "ie" | "it" | "kab" | "kk" | "lij" | "mg" | "mua" | "nnh" | "pt-ao" | "pt-ch" | "pt-cv" | "pt-gq" | "pt-gw" | "pt-lu" | "pt-mo" | "pt-mz" | "pt-pt" | "pt-st" | "pt-tl" | "sc" | "sg" | "sq" | "ti" => return ['«', '»', '“', '”'],
            "fr-ca" => return ['«', '»', '”', '“'],
            "bas" | "be" | "cv" | "ky" | "os" | "ru" | "sah" | "uk" => return ['«', '»', '„', '“'],
            "shi" | "zgh" => return ['«', '»', '„', '”'],
            "am" | "az-cyrl" | "fa" | "fr-ch" | "gsw" | "jgo" | "kkj" | "mzn" | "rm" | "wae" => return ['«', '»', '‹', '›'],
            "tg" => return ['»', '«', '‘', '’'],
            "ug" => return ['»', '«', '›', '‹'],
            "nl" => return ['‘', '’', '‘', '’'],
            "fur" | "ia" | "ti-er" => return ['‘', '’', '“', '”'],
            "ff-adlm" | "uz-arab" | "uz-cyrl" | "yue-hans" => return ['“', '”', '‘', '’'],
            "uz" => return ['“', '”', '’', '‘'],
            "tk" => return ['“', '”', '“', '”'],
            "ar" | "syr" | "ur" => return ['”', '“', '’', '‘'],
            "fi" | "he" | "lag" | "rn" | "se" | "sn" | "sv" | "yi" => return ['”', '”', '’', '’'],
            "ka" => return ['„', '“', '«', '»'],
            "sr" => return ['„', '“', '‘', '‘'],
            "bs-cyrl" | "cs" | "de" | "dsb" | "et" | "hr" | "hsb" | "is" | "ksh" | "lb" | "luy" | "mk" | "nds" | "sk" | "sl" => return ['„', '“', '‚', '‘'],
            "bg" | "lt" | "prg" => return ['„', '“', '„', '“'],
            "nmg" | "pl" | "ro" => return ['„', '”', '«', '»'],
            "hu" | "szl" => return ['„', '”', '»', '«'],
            "bs" => return ['„', '”', '‘', '’'],
            "agq" | "ff" => return ['„', '”', '‚', '’'],
            "ja" | "yue" | "zh-hant" => return ['「', '」', '『', '』'],
            _ => match tag.rsplit_once('-') { Some((parent, _)) => tag = parent, None => return ['“', '”', '‘', '’'] },
        }
    }
}

use crate::LayoutStyle;
use obscura_dom::tree::{DomTree, NodeId};
use std::collections::HashMap;

fn pairs(text: &str) -> Option<Vec<(String, String)>> {
    let mut input = cssparser::ParserInput::new(text);
    let mut p = cssparser::Parser::new(&mut input);
    let mut pairs = Vec::new();
    while !p.is_exhausted() {
        let open = p.expect_string_cloned().ok()?.to_string();
        let close = p.expect_string_cloned().ok()?.to_string();
        pairs.push((open,close));
    }
    (!pairs.is_empty()).then_some(pairs)
}

pub(crate) fn specified(text: &str) -> Option<String> {
    let lower = text.trim().to_ascii_lowercase();
    if matches!(lower.as_str(), "none" | "auto") { return Some(lower); }
    let mut css = String::new();
    for (open,close) in pairs(text)? {
        for mark in [open,close] {
            if !css.is_empty() { css.push(' '); }
            cssparser::serialize_string(&mark,&mut css).ok()?;
        }
    }
    Some(css)
}

pub(crate) fn append(out: &mut String, tree: &DomTree, id: NodeId, styles: &HashMap<NodeId, LayoutStyle>,
    pseudo: &LayoutStyle, depth: usize, opening: bool) {
    let authored = |style: &LayoutStyle| style.longhands.as_ref()?.get("quotes").cloned();
    let mut quote = authored(pseudo);
    let mut language = None;
    let parent = crate::dom::rendered_parent(tree, id);
    let mut ancestor = Some(id);
    while let Some(node) = ancestor {
        if quote.as_deref().is_none_or(|q| matches!(q, "inherit" | "unset")) {
            quote = styles.get(&node).and_then(authored);
        }
        if language.is_none() && (node != id || parent.is_none()) {
            language = tree.with_node(node,|n| n.get_attribute("lang").or_else(|| n.get_attribute("xml:lang")).map(str::to_owned)).flatten();
        }
        if quote.as_deref().is_some_and(|value| value == "none" || value.starts_with('"'))
            || quote.is_some() && language.is_some() { break; }
        ancestor = crate::dom::rendered_parent(tree,node);
    }
    match quote.as_deref() {
        Some("none") => (),
        Some(text) if text.starts_with('"') => {
            if let Some(list) = pairs(text) {
                let (open,close) = &list[depth.min(list.len()-1)];
                out.push_str(if opening {open} else {close});
            }
        }
        _ => out.push(locale_delimiters(language.as_deref().unwrap_or(""))[2*usize::from(depth != 0)+usize::from(!opening)]),
    }
}
