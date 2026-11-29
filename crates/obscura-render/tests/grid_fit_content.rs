use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn aligned_and_positioned_grid_items_use_the_available_inline_size_between_intrinsic_limits() {
    for mode in ["horizontal-tb", "vertical-rl", "vertical-lr"] {
        for position in ["static", "absolute"] {
            for width in [73, 97, 131] {
                let html = format!(r#"<style>
                    main {{ display:grid;position:relative;writing-mode:{mode};place-items:start;
                        grid-template:120px / {width}px;inline-size:{width}px;block-size:120px }}
                    article {{ grid-area:1/1;position:{position};font:15px/1 monospace }}
                </style><main><article id="item">ink run walk sit walk stop walk</article></main>"#);
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (411., 273.));
                let item = layout.rects[&tree.get_element_by_id("item").unwrap()];
                let inline = if mode == "horizontal-tb" { item.width } else { item.height };
                assert_eq!(inline, width as f32, "{position} grid item in {mode} with {width}px available");
            }
        }
    }
}
