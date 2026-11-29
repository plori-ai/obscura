use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// `stretch` and `fit-content` in min-width and max-width resolve against a grid
// item's area minus its margins, like the preferred sizes (CSS Sizing 4 sections
// 4.2 and 4.4, CSS Grid 2 section 6.2), whatever the item's self-alignment.
#[test]
fn stretch_and_fit_content_limits_of_grid_items_use_the_grid_area() {
    for (placement, area) in [("1", 71.), ("2", 109.), ("1 / 3", 180.)] {
        let available = area - 8.;
        // Two 40px atomic inlines with 2px padding on each side: min-content 44px, max-content 84px.
        let fit = 84f32.min(available).max(44.);
        for (limit, width, expected) in [("min-width:stretch", "10px", available), ("max-width:stretch", "300px", available),
            ("min-width:fit-content", "10px", fit), ("max-width:fit-content", "300px", fit)] {
            for alignment in ["start", "center", "stretch"] {
                let html = format!("<style>body{{margin:0}}main{{display:grid;grid-template-columns:71px 109px;width:180px}}\
                    article{{grid-column:{placement};{limit};width:{width};justify-self:{alignment};margin:0 5px 0 3px;\
                    padding:0 2px;height:10px}}i{{display:inline-block;width:40px;height:4px}}</style>\
                    <main><article id=a><i></i><i></i></article></main>");
                let tree = parse_html(&html);
                let layout = layout_dom(&tree, (400., 300.));
                let width = layout.rects[&tree.get_element_by_id("a").unwrap()].width;
                assert_eq!(width, expected, "{placement} {limit} {alignment}");
            }
        }
    }
}
