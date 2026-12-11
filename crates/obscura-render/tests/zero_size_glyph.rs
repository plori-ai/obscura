#![cfg(feature = "paint")]

use cosmic_text::{fontdb, CacheKey, CacheKeyFlags, Font, GlyphRasterizer};
use swash::scale::ScaleContext;

#[test]
fn zero_size_text_has_no_raster_image() {
    let data = include_bytes!("../../../vendor/cosmic-text/fonts/NotoSans-Regular.ttf");
    let mut db = fontdb::Database::new();
    db.load_font_data(data.to_vec());
    let id = db.faces().next().unwrap().id;
    let font = Font::new(&db, id).unwrap();
    let glyph = font.as_swash().charmap().map('A');
    let mut context = ScaleContext::new();
    let mut raster = GlyphRasterizer::default();
    for size in [16., 0.] {
        let (key, _, _) = CacheKey::new(id, glyph, size, (0., 0.), CacheKeyFlags::empty());
        let mut scaler = context.builder(font.as_swash()).size(size).build();
        assert_eq!(raster.render(&font, &mut scaler, &[], key).is_some(), size > 0., "glyph at {size}px");
    }
}
