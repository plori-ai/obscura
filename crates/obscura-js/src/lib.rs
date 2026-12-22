#[cfg(all(feature = "browser", feature = "isolated"))]
compile_error!("isolated cannot be combined with the browser or stealth features");
#[cfg(not(any(feature = "browser", feature = "isolated")))]
compile_error!("select browser or isolated");

mod animation_properties;
#[cfg(feature = "browser")]
mod audio;
#[cfg(all(feature = "browser", feature = "render"))]
pub use audio::VideoAudio;
pub mod cdp_watchdog;
pub mod frame;
#[cfg(feature = "browser")]
mod import_map;
#[cfg(feature = "browser")]
pub mod indexed_db;
pub mod markdown;
#[cfg(feature = "browser")]
pub mod module_loader;
pub mod ops;
pub mod runtime;
pub mod v8_flags;
mod write_stream;
#[cfg(feature = "render")]
mod view_transition;
#[cfg(all(feature = "browser", feature = "render"))]
mod webgl;

#[cfg(test)]
#[cfg(feature = "browser")]
mod indexed_db_tests;
#[cfg(all(test, feature = "render"))]
mod namespaced_attribute_tests;
#[cfg(all(test, feature = "render"))]
mod inner_text_tests;
#[cfg(test)]
mod webcrypto_tests;

pub use markdown::HTML_TO_MARKDOWN_JS;
pub use v8_flags::set_v8_flags;

/// The version of the V8 engine the runtime embeds.
pub fn v8_version() -> &'static str {
    deno_core::v8::V8::get_version()
}

// Screenshot rasterization (PNG bytes and straight RGBA buffers) from the
// render layer. Available when the render feature (which enables
// obscura-render/paint) is compiled in.
#[cfg(feature = "render")]
pub use obscura_render::{
    damage, frame_stats, recording, Pixmap, VideoLayers, configure_font_directories,
    paint_dom_scrolled_at_animation_time_with_surface_color_and_resources, pixmap_into_rgba,
    screenshot_png, screenshot_png_scrolled,
    screenshot_png_scrolled_at_animation_time,
    screenshot_png_scrolled_at_animation_time_with_surface_color,
    screenshot_png_scrolled_at_animation_time_with_surface_color_and_resources,
    validate_capture_region, AnimationSample, AnimationSampleMode, AnimationSampleTime,
    CaptureError, CaptureRegion, Rect, CssMediaType, ImageRequestProfile, RenderResourceCache,
    MAX_CAPTURE_DIMENSION, MAX_CAPTURE_PIXELS,
};

#[cfg(feature = "render")]
pub use obscura_render::dom::document_may_use_font_families;
