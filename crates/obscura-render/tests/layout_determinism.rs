use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;
use std::process::Command;

const CHILD: &str = "OBSCURA_LAYOUT_DETERMINISM_CHILD";

fn page() -> String {
    let areas = ["auto", "auto / auto / 1 / 1", "auto / auto / 1 / 2", "auto / auto / 3 / 2", "auto / auto / auto / 2"];
    let contents = ["X<br>XX", "X<br>", "<b style='border:1px solid'>X<br>XX</b>", "X <i>Y</i><br>Z"];
    let mut html = String::from("<style>body{margin:0;font:20px/25px monospace}\
        main{display:grid;position:relative;grid-template:100px 150px / 200px 220px;padding:5px 7px;margin:4px}\
        .a{position:absolute;width:10px;height:10px}</style>");
    for index in 0..100 {
        let area = areas[index % areas.len()];
        let content = contents[(index / areas.len()) % contents.len()];
        let tag = if index % 2 == 0 { "span" } else { "div" };
        let direction = if index % 3 == 0 { "rtl" } else { "ltr" };
        html.push_str(&format!("<main style='direction:{direction}'>"));
        for item in ["1/1", "2/2"] {
            html.push_str(&format!("<section style='grid-area:{item}'>{content}<{tag} class=a style='top:auto;left:25px;grid-area:{area}'></{tag}></section>"));
        }
        html.push_str("</main>");
    }
    html
}

fn geometry() -> String {
    let tree = parse_html(&page());
    let layout = layout_dom(&tree, (800., 600.));
    let mut boxes: Vec<String> = layout.rects.iter()
        .map(|(id, r)| format!("{id:?}:{},{},{},{}", r.x, r.y, r.width, r.height))
        .collect();
    boxes.sort();
    boxes.join(";")
}

#[test]
fn layout_is_identical_on_repeated_runs_in_one_process() {
    let first = geometry();
    if std::env::var_os(CHILD).is_some() {
        println!("\ngeometry={first}");
        return;
    }
    for run in 1..8 {
        assert!(geometry() == first, "run {run} produced different geometry");
    }
}

#[test]
fn layout_is_identical_across_fresh_processes() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let outputs: Vec<String> = (0..4).map(|_| {
        let output = Command::new(&exe)
            .args(["layout_is_identical_on_repeated_runs_in_one_process", "--exact", "--nocapture", "--test-threads", "1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().lines()
            .find_map(|line| line.strip_prefix("geometry=").map(str::to_owned))
            .expect("child printed its geometry")
    }).collect();
    assert!(outputs.iter().all(|output| output == &outputs[0]), "fresh processes produced different geometry");
}
