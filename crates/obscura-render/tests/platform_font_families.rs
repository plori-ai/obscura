#![cfg(all(feature = "paint", target_os = "linux"))]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};
use std::{path::Path, process::Command};

#[test]
fn initial_and_generic_families_follow_platform_selection() {
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fontconfig/fonts.conf");
    if std::env::var_os("FONTCONFIG_FILE").as_deref() != Some(config.as_os_str()) {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "initial_and_generic_families_follow_platform_selection", "--nocapture"])
            .env("FONTCONFIG_FILE", config)
            .env("PATH", "")
            .status().unwrap();
        assert!(status.success());
        return;
    }

    let families = ["", "initial", "serif", "sans-serif", "monospace", "system-ui",
        "Liberation Mono", "Liberation Serif", "DejaVu Sans", "Liberation Sans"];
    let mut html = String::from("<style>span{display:inline-block;font-size:16px}</style>");
    for (i, family) in families.iter().enumerate() {
        html.push_str(&format!("<p><span id='f{i}' style='font-family:{family}'>Wi film 01234567</span></p>"));
    }
    let tree = parse_html(&html);
    let layout = prepare_dom(&tree, (600., 600.), None, &mut RenderResourceCache::default()).unwrap();
    let size = |i| {
        let rect = layout.document_rect(tree.get_element_by_id(&format!("f{i}")).unwrap()).unwrap();
        (rect.width, rect.height)
    };
    for (i, expected) in [6, 6, 6, 7, 8, 9].into_iter().enumerate() {
        assert_eq!(size(i), size(expected), "font-family {:?}", families[i]);
    }
    assert_ne!(size(6), size(7));
}

#[test]
fn generic_families_do_not_depend_on_how_long_the_font_scan_takes() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    if std::env::var_os("OBSCURA_SLOW_FONT_SCAN").is_none() {
        let root = std::env::temp_dir().join(format!("obscura-slow-font-scan-{}", std::process::id()));
        let links = root.join("links");
        std::fs::create_dir_all(&links).unwrap();
        // Several thousand uncached faces make the first scan take far longer than any interactive delay.
        for i in 0..3000 {
            std::os::unix::fs::symlink(assets.join("noto-color-emoji.ttf"), links.join(format!("face-{i}.ttf"))).unwrap();
        }
        let config = root.join("fonts.conf");
        std::fs::write(&config, format!(
            "<?xml version=\"1.0\"?><fontconfig><dir>{}</dir><dir>{}</dir><cachedir>{}</cachedir>\
             <alias><family>Times New Roman</family><prefer><family>Liberation Mono</family></prefer></alias></fontconfig>",
            assets.display(), links.display(), root.join("cache").display())).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "generic_families_do_not_depend_on_how_long_the_font_scan_takes", "--nocapture"])
            .env("FONTCONFIG_FILE", &config)
            .env("OBSCURA_SLOW_FONT_SCAN", "1")
            .status().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(status.success());
        return;
    }

    let tree = parse_html("<style>span{display:inline-block;font-size:16px}</style>\
        <p><span id=generic style='font-family:serif'>Wi film 01234567</span></p>\
        <p><span id=selected style='font-family:Liberation Mono'>Wi film 01234567</span></p>\
        <p><span id=other style='font-family:Liberation Serif'>Wi film 01234567</span></p>");
    let layout = prepare_dom(&tree, (600., 300.), None, &mut RenderResourceCache::default()).unwrap();
    let width = |id| layout.document_rect(tree.get_element_by_id(id).unwrap()).unwrap().width;
    assert_eq!(width("generic"), width("selected"));
    assert_ne!(width("generic"), width("other"));
}

#[test]
fn math_functions_use_the_same_zero_advance_as_plain_font_relative_lengths() {
    let values = ["2ch", "min(2ch, 3ch)", "max(1ch, 2ch)", "abs(-2CH)"];
    let mut html = String::from("<style>body{margin:0;font:32px 'DejaVu Sans'}div{height:1px}</style>");
    for (i, value) in values.iter().enumerate() {
        html.push_str(&format!("<div id='a{i}' style='margin-left:{value};width:{value}'></div>"));
    }
    let tree = parse_html(&html);
    let layout = prepare_dom(&tree, (500., 200.), None, &mut RenderResourceCache::default()).unwrap();
    let rect = |i| layout.document_rect(tree.get_element_by_id(&format!("a{i}")).unwrap()).unwrap();
    let expected = rect(0);
    assert!(expected.width > 32.);
    for (i, value) in values.iter().enumerate().skip(1) {
        let actual = rect(i);
        assert_eq!((actual.x, actual.width), (expected.x, expected.width), "{value}");
    }
}

#[test]
fn font_relative_sizes_use_the_parent_face_for_glyph_units() {
    for face in ["monospace", "sans-serif"] {
        for size in [13, 21] {
            for value in ["3ch", "calc(1ch + 1em)", "max(2ch, 4px)"] {
                let tree = parse_html(&format!("<style>body{{font:{size}px/1 {face}}}#control{{width:{value}}}#sample{{font-size:{value};font-family:serif;width:1em}}</style><div id=control></div><div id=sample lang=en></div>"));
                let layout = obscura_render::layout_dom(&tree, (340.,120.));
                let width = |name| layout.rects[&tree.get_element_by_id(name).unwrap()].width;
                assert!((width("control") - width("sample")).abs() < 0.02, "{face} {size} {value}: {} {}", width("control"), width("sample"));
            }
        }
    }
}

#[test]
fn form_controls_use_the_system_control_shorthand_until_the_author_overrides_it() {
    for tag in ["button", "input", "select", "textarea"] {
        let tree = parse_html(&format!(
            "<style>section{{font:bold italic 29px/2 serif}}#system{{font:-webkit-small-control}}#inherited{{font:inherit}}</style><section><{tag} id=ua></{tag}><span id=system></span><{tag} id=inherited></{tag}></section>"
        ));
        let prepared = obscura_render::prepare_dom(&tree, (360., 120.), None, &mut Default::default()).unwrap();
        let computed = |id| prepared.computed_style(tree.get_element_by_id(id).unwrap()).unwrap();
        let ua = computed("ua");
        let system = computed("system");
        for property in ["font-size", "font-weight", "font-style", "line-height"] {
            assert_eq!(ua[property], system[property], "{tag} {property}");
        }
        assert_eq!(ua["font-family"], if tag == "textarea" { "monospace" } else { &system["font-family"] });
        assert_eq!(ua["font-weight"], "400");
        assert_eq!(ua["font-style"], "normal");
        assert!((ua["font-size"].trim_end_matches("px").parse::<f32>().unwrap() - (16. - 2. * 96. / 72.)).abs() < 0.001);
        let inherited = computed("inherited");
        assert_eq!(inherited["font-size"], "29px");
        assert_eq!(inherited["font-weight"], "700");
    }
}
