use obscura_render::color::CssColor;

#[test]
fn typed_math_functions_accept_channels_and_check_the_result_dimension() {
    let parse = |value| CssColor::parse(value, false, CssColor::Rgba([0; 4]));
    assert_eq!(parse("rgb(from rgb(3 4 0) hypot(r, g) mod(g, 3) b)").map(CssColor::to_rgba8), Some([5, 1, 0, 255]));
    assert_eq!(parse("rgb(calc(1in / 1px) 0 0)").map(CssColor::to_rgba8), Some([96, 0, 0, 255]));
    assert!(parse("rgb(calc(1deg / 1px) 0 0)").is_none());
}

#[test]
fn specified_color_products_serialize_literal_factors_before_functions() {
    let source = "color(display-p3 0 0 0 / calc(20% + sign(1em - 3px) * 40%))";
    assert_eq!(obscura_render::style::specified_text_paint_value("color", source).as_deref(),
        Some("color(display-p3 0 0 0 / calc(20% + (40% * sign(1em - 3px))))"));
}

#[test]
fn raw_percentages_keep_their_type_and_evaluate_on_a_positive_basis() {
    let value = "clamp(20%, 70%, 40%)";
    assert_eq!(obscura_render::style::specified_text_paint_value("opacity", value).as_deref(), Some(value));
    let tree = obscura_dom::parse_html(&format!("<i id='ink' style='opacity:{value}'></i>"));
    let layout = obscura_render::layout_dom(&tree, (300., 160.));
    assert_eq!(layout.styles[&tree.get_element_by_id("ink").unwrap()].opacity, Some(0.4));
    let parse = |value| CssColor::parse(value, false, CssColor::Rgba([0; 4]));
    assert_eq!(parse("rgb(max(20%, 40%) 0 0 / min(0%, 80%))").map(CssColor::to_rgba8), Some([102, 0, 0, 0]));
    assert!(parse("rgb(calc(1px / 10%) 0 0)").is_none());
}

#[test]
fn unresolved_channels_preserve_percentage_functions_until_a_basis_is_known() {
    let specified = obscura_render::style::specified_text_paint_value;
    for expression in ["abs(-13%)", "clamp(9%, 31%, 73%)"] {
        let source = format!("color(rec2020 0.2 0.4 0.8 / {expression})");
        assert_eq!(specified("color", &source).as_ref(), Some(&source));
    }
}

#[test]
fn font_width_calculations_serialize_their_simplified_percentage() {
    let specified = obscura_render::style::specified_text_paint_value;
    for name in ["font-stretch", "font-width"] {
        assert_eq!(specified(name, "calc(2.75 * 27%)").as_deref(), Some("calc(74.25%)"));
    }
}

#[test]
fn foreground_and_background_resolve_channel_lengths_at_their_cascade_stages() {
    let tree = obscura_dom::parse_html(include_str!("../../../render-repros/font-relative-ink.html"));
    let layout = obscura_render::layout_dom(&tree, (240., 160.));
    for (id, red) in [("first", 33), ("second", 87)] {
        let style = &layout.styles[&tree.get_element_by_id(id).unwrap()];
        assert_eq!(style.background_color.map(CssColor::to_rgba8), Some([red, 10, 20, 255]));
        assert_eq!(style.color.map(CssColor::to_rgba8), Some([69, 10, 20, 255]));
    }
}

#[test]
fn channel_lengths_use_the_font_metrics_of_the_property() {
    for (unit, parent, local) in [("lh", "0.41", "0.37"), ("rlh", "0.41", "0.41"), ("em", "0.17", "0.23")] {
        for property in ["color", "background-color", "caret-color", "column-rule-color"] {
            let value = if property == "color" { parent } else { local };
            let html = format!("<!doctype html><style>html{{font:17px/41px serif}}p{{font:23px/37px monospace}}#ink{{{property}:color(srgb calc(1{unit} / 100px) .2 .3)}}#fixed{{{property}:color(srgb {value} .2 .3)}}</style><p id=ink>ink</p><p id=fixed>fixed</p>");
            let tree = obscura_dom::parse_html(&html);
            let page = obscura_render::prepare_dom(&tree, (300., 180.), None, &mut obscura_render::RenderResourceCache::default()).unwrap();
            let ink = |name| page.computed_style(tree.get_element_by_id(name).unwrap()).unwrap()[property].clone();
            assert_eq!(ink("ink"), ink("fixed"), "{unit} {property}");
        }
    }
}
