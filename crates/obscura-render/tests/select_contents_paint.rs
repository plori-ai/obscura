#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn pixels(body: &str) -> Vec<[u8; 4]> {
    let html = format!("<style>body{{margin:0;font:16px sans-serif}}select{{width:150px}}hr{{border:4px solid red}}\
        option,optgroup{{color:black}}</style>{body}");
    let tree = parse_html(&html);
    let image = paint_dom(&tree, (200., 40.), None).unwrap();
    image.pixels().iter().map(|p| [p.red(), p.green(), p.blue(), p.alpha()]).collect()
}

#[test]
fn select_children_paint_only_as_the_selected_label() {
    for appearance in ["auto", "base-select"] {
        for kind in ["", " multiple", " size=3"] {
            let select = |inner: &str| format!("<select style='appearance:{appearance}'{kind}>{inner}</select>");
            let plain = pixels(&select("<option>One</option><option selected>Two</option><option>Three</option>"));
            for inner in [
                "<optgroup label=Group><option>One</option><option selected>Two</option></optgroup><option>Three</option>",
                "<hr><option>One</option><hr><option selected>Two</option><option>Three</option><hr>",
                "<optgroup label=Outer><optgroup label=Inner><option>One</option><option selected>Two</option></optgroup></optgroup><hr><option>Three</option>",
                "<option>One</option><div>stray</div><option selected>Two</option><option>Three</option>",
            ] {
                assert!(pixels(&select(inner)) == plain, "{appearance}{kind}: {inner}");
            }
        }
    }
}
