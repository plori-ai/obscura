#![cfg(feature = "paint")]

use obscura_dom::parse_html;
use obscura_render::paint_dom;

fn render(css: &str, hosts: usize) -> tiny_skia::Pixmap {
    let html = format!(
        "<style>body{{margin:0;background:#000;font:20px/1 sans-serif}}div{{position:absolute;top:0;width:100px;height:100px}}{css}</style>{}",
        (0..hosts).map(|index| format!("<div id=h{index} style=left:{}px></div>", index * 120)).collect::<String>()
    );
    paint_dom(&parse_html(&html), (120. * hosts as f32, 100.), None).unwrap()
}

fn rgb(image: &tiny_skia::Pixmap, x: u32, y: u32) -> [u8; 3] {
    let pixel = image.pixel(x, y).unwrap();
    [pixel.red(), pixel.green(), pixel.blue()]
}

#[test]
fn opacity_applies_to_every_box_generating_pseudo_element() {
    let image = render(
        "#h0::after{content:'';position:absolute;inset:0;opacity:.2;background:#fff}\
         #h1::before{content:'';display:block;height:100px;opacity:.2;background:#fff}\
         #h2::before{content:'';position:absolute;inset:0;opacity:.2;background:#fff;mix-blend-mode:screen}\
         #h3::before{content:'';display:block;height:100px;opacity:.2;background:#fff;transform:rotate(5deg)}\
         #h4::after{content:'';position:absolute;inset:0;opacity:.6;background:#fff;border:10px solid rgba(255,0,0,.5)}\
         #h5::after{content:'';position:absolute;inset:0;background:#fff}",
        6,
    );
    for (host, expected) in [(0, [51; 3]), (1, [51; 3]), (2, [51; 3]), (3, [51; 3]), (4, [153; 3]), (5, [255; 3])] {
        let actual = rgb(&image, host * 120 + 50, 50);
        assert!(actual.iter().zip(expected).all(|(a, e)| a.abs_diff(e) <= 1), "host {host}: {actual:?}");
    }
    assert!(rgb(&image, 4 * 120 + 5, 50).iter().zip([153, 77, 77]).all(|(a, e)| a.abs_diff(e) <= 1));
}
