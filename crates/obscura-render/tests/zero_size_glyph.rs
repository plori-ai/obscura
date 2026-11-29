#![cfg(feature = "paint")]

use cosmic_text::{fontdb, CacheKey, CacheKeyFlags, GlyphRasterizer};
use swash::{scale::ScaleContext, FontRef};

#[test]
fn zero_size_text_has_no_raster_image() {
    let data = include_bytes!("../../../vendor/cosmic-text/fonts/NotoSans-Regular.ttf");
    let font = FontRef::from_index(data, 0).unwrap();
    let glyph = font.charmap().map('A');
    let mut context = ScaleContext::new();
    let mut raster = GlyphRasterizer::default();
    for size in [16., 0.] {
        let (key, _, _) = CacheKey::new(fontdb::ID::dummy(), glyph, size, (0., 0.), CacheKeyFlags::empty());
        let mut scaler = context.builder(font).size(size).build();
        assert_eq!(raster.render(&mut scaler, key).is_some(), size > 0., "glyph at {size}px");
    }
}
