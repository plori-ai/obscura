use obscura_dom::tree_sink::parse_html;
use obscura_render::layout_dom;

#[cfg(target_os = "linux")]
fn peak_resident_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status.lines().find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap().split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
fn distant_grid_lines_and_spans_only_use_memory_for_the_placed_item() {
    let css = "<style>body{margin:0}main{display:grid;grid-auto-rows:1px;grid-auto-columns:1px;
        align-content:start;justify-content:start}#item{grid-column:9999 / span 9999;grid-row:9999}</style>";
    let empty = parse_html(&format!("{css}<main></main>"));
    let _ = layout_dom(&empty, (800., 600.));
    #[cfg(target_os = "linux")]
    let baseline = peak_resident_kib();
    let tree = parse_html(&format!("{css}<main><div id=item></div></main>"));
    let layout = layout_dom(&tree, (800., 600.));
    #[cfg(target_os = "linux")]
    {
        let increase = peak_resident_kib().saturating_sub(baseline);
        assert!(increase < 50 * 1024, "grid increased peak RSS by {increase} KiB");
    }
    let rect = layout.rects[&tree.get_element_by_id("item").unwrap()];
    assert_eq!((rect.x, rect.y, rect.width, rect.height), (9_998., 9_998., 9_999., 1.));
}

#[test]
fn distant_implicit_tracks_preserve_gaps_patterns_and_absolute_line_edges() {
    let tree = parse_html("<style>body{margin:0}main{display:grid;position:relative;grid-auto-columns:2px 3px;
        grid-auto-rows:5px;gap:1px;justify-content:start}#end{grid-column:1031 / span 4}
        #marker{position:absolute;grid-column:100 / 105;left:0;right:0}</style>
        <main><div id=end></div><div id=marker></div></main>");
    let layout = layout_dom(&tree, (800., 600.));
    let end = layout.rects[&tree.get_element_by_id("end").unwrap()];
    let marker = layout.rects[&tree.get_element_by_id("marker").unwrap()];
    assert_eq!((end.x, end.width), (3605., 13.));
    assert_eq!((marker.x, marker.width), (346., 17.));
}

#[test]
fn clamped_grid_areas_keep_one_track_on_the_far_edge() {
    let tree = parse_html("<style>body{margin:0}main{display:grid;grid-auto-columns:1px;justify-content:start}
        #item{grid-column:2147483647 / span 10}</style><main><div id=item></div></main>");
    let layout = layout_dom(&tree, (800., 600.));
    let rect = layout.rects[&tree.get_element_by_id("item").unwrap()];
    assert_eq!((rect.x, rect.width), (9_999_999., 1.));
}
