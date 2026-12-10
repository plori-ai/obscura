use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[test]
fn percentage_calc_insets_resolve_against_the_used_containing_block_size() {
    let tree = parse_html(r#"<style>body{margin:0;font-size:16px}.r{position:relative;height:40px}.a{position:absolute;width:10px;height:10px}</style>
<div style="display:grid;grid-template-columns:100px 1fr 1fr;width:500px"><div></div><div class=r id=g><div class=a id=ga style="left:calc(50% + 13px)"></div></div></div>
<div style="display:flex;width:500px"><div style="width:100px"></div><div class=r id=f style="flex:1"><div class=a id=fa style="left:calc(50% + 13px)"></div></div></div>
<div style="width:300px"><div class=r id=b><div class=a id=ba style="left:calc(50% + 13px)"></div></div></div>
<div style="width:300px"><div class=r id=p style="width:50%"><div class=a id=pa style="right:calc(25% + 1px)"></div></div></div>
<div style="width:300px"><div class=r id=v style="height:auto"><div style="height:80px"></div><div class=a id=va style="top:calc(50% + 5px)"></div><div class=a id=vb style="bottom:calc(25% - 3px)"></div></div></div>
<div style="width:300px"><div class=r id=n><div class=a id=na style="left:calc(50% - 300px)"></div></div></div>
<div style="width:300px;font-size:20px"><div class=r id=e><div class=a id=ea style="left:calc(10% + 2em)"></div></div></div>
<div style="width:300px"><div class=r id=x style="width:200px"><div class=a id=xa style="left:calc(50% + 7px)"></div></div></div>
<div class=a id=fixed style="position:fixed;left:calc(50% + 10px);top:calc(10% + 1px)"></div>
<div style="width:300px" id=p1><div id=r1 style="position:relative;top:calc(50% + 5px);left:calc(50% + 5px);width:10px;height:10px"></div><div style="height:50px"></div></div>
<div style="width:300px;height:200px" id=p2><div id=r2 style="position:relative;top:calc(50% + 5px);right:calc(10% - 40px);width:10px;height:10px"></div></div>"#);
    let layout = layout_dom(&tree, (800., 600.));
    let rect = |id: &str| layout.rects[&tree.get_element_by_id(id).unwrap()];
    for (block, item, expected) in [
        (Some("g"), "ga", (113., 0.)),
        (Some("f"), "fa", (213., 0.)),
        (Some("b"), "ba", (163., 0.)),
        (Some("p"), "pa", (101.5, 0.)),
        (Some("v"), "va", (0., 45.)),
        (Some("v"), "vb", (0., 53.)),
        (Some("n"), "na", (-150., 0.)),
        (Some("e"), "ea", (70., 0.)),
        (Some("x"), "xa", (107., 0.)),
        (None, "fixed", (410., 61.)),
        (Some("p1"), "r1", (155., 0.)),
        (Some("p2"), "r2", (10., 105.)),
    ] {
        let origin = block.map_or((0., 0.), |block| (rect(block).x, rect(block).y));
        let offset = (rect(item).x - origin.0, rect(item).y - origin.1);
        assert!((offset.0 - expected.0).abs() < 0.01 && (offset.1 - expected.1).abs() < 0.01, "{item}: {offset:?} != {expected:?}");
    }
}
