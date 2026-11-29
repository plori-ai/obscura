use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

// Named grid lines and areas resolve as CSS Grid 2 section 8.3.1 defines: a bare
// name matches the `-start` or `-end` line of a named area first, a counted name
// counts only lines of that name, and when too few such lines exist every
// implicit line is taken to carry the name, so a missing name places the item on
// implicit lines instead of auto-placing it. Positions are those Chrome reports
// for the same grid.
#[test]
fn named_lines_and_areas_fall_back_to_implicit_lines() {
    let columns = [
        ("p", 0., 30.), ("z", 127., 7.), ("q / u", 30., 90.), ("z / q", 70., 57.), ("a", 0., 30.),
        ("2 a", 70., 50.), ("-1 a", 70., 50.), ("span a / c", 70., 50.), ("b / span 2 a", 30., 97.),
        ("a / 3 a", 0., 127.), ("c", 120., 7.), ("z-start", 127., 7.), ("p-start / q-end", 0., 70.),
        ("3 z", 141., 7.), ("span z / 2", 0., 37.), ("p / z", 0., 127.), ("auto / z", 120., 7.),
        ("1 / span z", 0., 127.), ("q-start", 30., 40.), ("-2 z", 0., 7.),
    ];
    let rows = [("auto", 0., 20.), ("s", 20., 20.), ("z", 49., 9.), ("2 z", 58., 9.)];
    for (column, x, width) in columns {
        for (row, y, height) in rows {
            let html = format!("<style>body{{margin:0}}main{{display:grid;width:max-content;\
                grid-template-columns:[a] 30px [b] 40px [a] 50px [c];grid-template-rows:20px 20px;\
                grid-auto-columns:7px;grid-auto-rows:9px;grid-template-areas:'p q r' 's t u'}}\
                i{{grid-column:{column};grid-row:{row}}}</style><main id=g><i id=i></i></main>");
            let tree = parse_html(&html);
            let layout = layout_dom(&tree, (500., 300.));
            let rect = |id| layout.rects[&tree.get_element_by_id(id).unwrap()];
            let (grid, item) = (rect("g"), rect("i"));
            assert_eq!((item.x - grid.x, item.y - grid.y, item.width, item.height), (x, y, width, height), "{column} / {row}");
        }
    }
}

