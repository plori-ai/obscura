#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::{prepare_dom, RenderResourceCache};

#[test]
fn spanners_separate_column_sets_and_forced_breaks_start_new_columns() {
    let tree = parse_html("<style>body{margin:0}main{width:240px;columns:100px;column-gap:20px}
      i{display:block;height:10px}h2{margin:0;height:15px;column-span:all}</style>
      <main><i id=a></i><i id=b style='break-before:column'></i><h2 id=title></h2><i id=c></i></main>");
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree,(320.,180.),None,&mut cache).unwrap();
    let rect = |id| prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
    assert_eq!((rect("b").x,rect("b").y),(130.,0.));
    assert_eq!((rect("title").y,rect("title").width),(10.,240.));
    assert_eq!(rect("c").y,25.);
}

#[test]
fn positioned_child_keeps_its_containing_block_across_column_rows() {
    let tree = parse_html("<style>
      body { margin:0 }
      main { position:relative; width:120px; columns:2; column-gap:20px;
             height:40px; row-gap:10px; column-fill:auto; column-wrap:wrap }
      section { height:160px }
      aside { position:absolute; right:0; top:40px; width:15px; height:10px }
      </style><main><section id=flow></section><aside id=overlay></aside></main>");
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree, (320., 180.), None, &mut cache).unwrap();
    let rects = prepared.viewport_client_rects(tree.get_element_by_id("flow").unwrap(), (0., 0.)).unwrap();
    let pieces: Vec<_> = rects.iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
    assert_eq!(pieces, [(0., 0., 50., 40.), (70., 0., 50., 40.),
                        (0., 50., 50., 40.), (70., 50., 50., 40.)]);
    let overlay = prepared.document_rect(tree.get_element_by_id("overlay").unwrap()).unwrap();
    assert_eq!((overlay.x, overlay.y), (105., 40.));
}

#[test]
fn overflow_columns_keep_the_used_inline_size_and_balance_the_last_row() {
    let tree = parse_html("<style>
      body { margin:0 }
      main { columns:2; width:120px; column-gap:20px; height:50px }
      #linear { column-fill:auto; column-wrap:nowrap }
      #rows { column-wrap:wrap; row-gap:10px }
      section { height:180px }
      </style><main id=linear><section id=a></section></main>
      <main id=rows><section id=b></section></main>");
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree, (320., 180.), None, &mut cache).unwrap();
    let pieces = |id| prepared.viewport_client_rects(tree.get_element_by_id(id).unwrap(), (0., 0.))
        .unwrap().into_iter().map(|r| (r.x, r.y, r.width, r.height)).collect::<Vec<_>>();
    assert_eq!(pieces("a"), [(0., 0., 50., 50.), (70., 0., 50., 50.),
                             (140., 0., 50., 50.), (210., 0., 50., 30.)]);
    assert_eq!(pieces("b"), [(0., 50., 50., 50.), (70., 50., 50., 50.),
                             (0., 110., 50., 40.), (70., 110., 50., 40.)]);
}

#[test]
fn cloned_edges_reserve_space_for_the_child_in_every_column() {
    let tree = parse_html("<style>
      body { margin:0 }
      main { columns:2; width:100px; height:100px; column-fill:auto; column-gap:0 }
      article { padding:5px 0; border-block:10px solid green; box-decoration-break:clone }
      section { height:140px; background:green }
      </style><main><article id=outer><section id=inner></section></article></main>");
    let mut cache = RenderResourceCache::default();
    let prepared = prepare_dom(&tree, (320., 180.), None, &mut cache).unwrap();
    let pieces = |id| prepared.viewport_client_rects(tree.get_element_by_id(id).unwrap(), (0., 0.)).unwrap()
        .into_iter().map(|r| (r.x, r.y, r.width, r.height)).collect::<Vec<_>>();
    assert_eq!(pieces("outer"), [(0., 0., 50., 100.), (50., 0., 50., 100.)]);
    assert_eq!(pieces("inner"), [(0., 15., 50., 70.), (50., 15., 50., 70.)]);
}

#[test]
fn unused_columns_reserve_their_share_without_changing_the_used_column_width() {
    for (count, gap, width) in [(11, 7, 5), (137, 3, 2), (100_003, 0, 1)] {
        let total = count * width + (count - 1) * gap;
        for rtl in [false, true] {
            let direction = if rtl { "rtl" } else { "ltr" };
            let tree = parse_html(&format!("<style>body{{margin:0}}main{{width:{total}px;columns:{count};
                column-gap:{gap}px;direction:{direction}}}p{{margin:0;height:13px;break-inside:avoid}}
                </style><main id=columns><p></p><p id=next style='break-before:column'></p></main>"));
            let prepared = prepare_dom(&tree, (320., 180.), None, &mut RenderResourceCache::default()).unwrap();
            let id = tree.get_element_by_id("columns").unwrap();
            assert_eq!(prepared.computed_style(id).unwrap()["column-count"], count.to_string());
            let rect = prepared.document_rect(tree.get_element_by_id("next").unwrap()).unwrap();
            let x = if rtl { total - 2 * width - gap } else { width + gap };
            assert_eq!((rect.x, rect.width), (x as f32, width as f32), "{count} {direction}");
        }
    }
}

#[test]
fn layered_backgrounds_use_the_unbroken_positioning_area_for_slices() {
    for blend in ["normal", "multiply"] {
        for (decoration, expected) in [("slice", [(255, 0, 0), (0, 128, 0)]), ("clone", [(0, 128, 0); 2])] {
            let tree = parse_html(&format!("<style>body{{margin:0}}main{{width:106px;height:39px;
                columns:2;gap:8px;column-fill:auto}}p{{margin:0;height:78px;box-decoration-break:{decoration};
                background-color:white;background-image:linear-gradient(red 50%,green 50%),none;
                background-blend-mode:{blend}}}</style><main><p></p></main>"));
            let image = obscura_render::paint_dom(&tree, (160., 95.), None).unwrap();
            for (x, color) in [12, 69].into_iter().zip(expected) {
                let pixel = image.pixel(x, 30).unwrap();
                assert_eq!((pixel.red(), pixel.green(), pixel.blue()), color, "{decoration} {blend}");
            }
        }
    }
}

#[test]
fn forced_breaks_separate_runs_while_the_blocks_within_them_fragment() {
    for (count, block_height, pieces) in [(7, 19, 3), (29, 6, 6), (4, 11, 2)] {
        for rule in ["b+b{break-before:column}", "b:first-child{break-after:column}"] {
            let width = count * 8 - 2;
            let source = format!("<style>body{{margin:0}}main{{width:{width}px;columns:{count};gap:2px}}
                b{{display:block;height:{block_height}px}}{rule}</style><main><b id=a></b><b id=b></b></main>");
            let tree = parse_html(&source);
            let prepared = prepare_dom(&tree, (300., 180.), None, &mut RenderResourceCache::default()).unwrap();
            for (id, offset) in [("a", 0), ("b", pieces)] {
                let boxes = prepared.viewport_client_rects(tree.get_element_by_id(id).unwrap(), (0., 0.)).unwrap();
                assert_eq!(boxes.len(), pieces, "{count} {rule}");
                for (i, rect) in boxes.iter().enumerate() {
                    assert_eq!((rect.x, rect.width), (((offset + i) * 8) as f32, 6.));
                }
                assert_eq!(boxes.iter().map(|rect| rect.height).sum::<f32>(), block_height as f32);
            }
        }
    }
}

#[test]
fn absolutely_positioned_boxes_take_the_static_position_of_their_column() {
    for columns in [2, 3] {
        let tree = parse_html(&format!("<style>body{{margin:0}}main{{columns:{columns};width:209px;column-gap:13px;position:relative}}
            header{{column-span:all;height:14px}}section{{height:23px;break-after:column}}
            aside{{position:absolute;width:9px;height:13px}}footer{{height:11px}}</style>
            <main><header></header><section></section><aside id=box></aside><footer id=flow></footer></main>"));
        let prepared = prepare_dom(&tree,(320.,130.),None,&mut RenderResourceCache::default()).unwrap();
        let rect = |id| prepared.document_rect(tree.get_element_by_id(id).unwrap()).unwrap();
        let (anchor, next) = (rect("box"), rect("flow"));
        assert!(next.x > 0. && next.y == 14., "{columns} columns: {next:?}");
        assert_eq!((anchor.x, anchor.y), (next.x, next.y), "{columns} columns");
    }
}
