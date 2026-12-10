use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn grid_container_min_and_max_sizes_bound_the_border_box_once() {
    let cases = [
        ("min-height:100px", "grid-template-rows:1fr", (800., 100.), (800., 144.)),
        ("min-width:200px;width:max-content", "grid-template-columns:1fr", (200., 54.), (246., 54.)),
        ("min-height:100px", "", (800., 100.), (800., 144.)),
        ("min-width:200px;width:max-content", "", (200., 54.), (246., 54.)),
        ("max-height:60px;height:300px", "grid-template-rows:1fr", (800., 60.), (800., 104.)),
        ("min-height:127px", "grid-template-columns:34px minmax(0,1fr) 49px;align-items:start", (800., 127.), (800., 171.)),
    ];
    for (size, tracks, border_box, content_box) in cases {
        for (sizing, expected) in [("border-box", border_box), ("content-box", content_box)] {
            let tree = parse_html(&format!(r#"<style>body{{margin:0}}
                #g{{display:grid;border:solid;border-width:5px 10px 15px 20px;padding:17px 13px 7px 3px;box-sizing:{sizing};{size};{tracks}}}
                #g>div{{height:10px}}</style><div id=g><div></div></div>"#));
            let rect = layout_dom(&tree, (800., 600.)).rects[&tree.get_element_by_id("g").unwrap()];
            assert_eq!((rect.width, rect.height), expected, "{sizing} {size} {tracks}");
        }
    }
}

#[test]
fn absolutely_positioned_grid_container_min_width_includes_its_padding_once() {
    for (style, expected) in [
        ("box-sizing:border-box", 17.),
        ("box-sizing:content-box", 25.),
        ("box-sizing:border-box;min-width:40px;border:2px solid", 40.),
    ] {
        let tree = parse_html(&format!(r#"<style>#g{{position:absolute;display:grid;min-width:17px;height:17px;padding:0 4px;{style}}}</style>
            <div id=g><div style="width:6px"></div></div>"#));
        let rect = layout_dom(&tree, (400., 200.)).rects[&tree.get_element_by_id("g").unwrap()];
        assert_eq!(rect.width, expected, "{style}");
    }
}
