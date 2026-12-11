use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn a_line_holding_only_a_replaced_inline_keeps_the_strut_below_the_baseline() {
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABQAAAAUCAIAAAAC64paAAAAG0lEQVR4nGP4z8BANiJf56jmUc2jmkc1U0UzADHNjoAymaoJAAAAAElFTkSuQmCC";
    let tree = parse_html(&format!(r#"<!doctype html><style>body{{margin:0;font:13px/normal "DejaVu Sans"}}.f{{display:flex;align-items:center;width:400px}}</style>
<div id=a><svg width=20 height=20></svg></div>
<div id=b><img width=20 height=20 src="{png}"></div>
<div class=f><span id=c><svg width=20 height=20></svg></span></div>
<div class=f><span id=d><img width=20 height=20 src="{png}"></span></div>
<div style="display:grid"><span id=k><svg width=20 height=20></svg></span></div>
<div id=m><img width=20 height=20 src="{png}" style="margin-bottom:5px"></div>
<div id=n><svg width=20 height=20 style="margin-bottom:5px"></svg></div>
<div id=o><iframe style="width:20px;height:20px;border:0"></iframe></div>
<div class=f><span id=i><svg width=20 height=20 style="display:block"></svg></span></div>
<div class=f><span id=j><svg width=20 height=20 style="vertical-align:middle"></svg></span></div>"#));
    let layout = layout_dom(&tree, (800., 600.));
    for (id, expected) in [("a", 23.), ("b", 23.), ("c", 23.), ("d", 23.), ("k", 23.), ("m", 28.), ("n", 28.), ("o", 23.), ("i", 20.), ("j", 20.)] {
        let height = layout.rects[&tree.get_element_by_id(id).unwrap()].height;
        assert!((height - expected).abs() < 0.5, "{id}: {height} != {expected}");
    }
}
