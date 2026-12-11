// Copyright 2017 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

/*!
[resvg](https://github.com/linebender/resvg) is an SVG rendering library.
*/

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::field_reassign_with_default)]
#![allow(clippy::identity_op)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::uninlined_format_args)]
#![allow(clippy::upper_case_acronyms)]
#![allow(clippy::wrong_self_convention)]

pub use tiny_skia;
pub use usvg;

mod clip;
mod filter;
mod geom;
mod image;
mod mask;
mod path;
mod render;

/// Renders a tree onto the pixmap.
///
/// `transform` will be used as a root transform.
/// Can be used to position SVG inside the `pixmap`.
///
/// The produced content is in the sRGB color space.
pub fn render(
    tree: &usvg::Tree,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) {
    let target_size = tiny_skia::IntSize::from_wh(pixmap.width(), pixmap.height()).unwrap();
    let max_bbox = tiny_skia::IntRect::from_xywh(
        -(target_size.width() as i32) * 2,
        -(target_size.height() as i32) * 2,
        target_size.width() * 5,
        target_size.height() * 5,
    )
    .unwrap();

    let ctx = render::Context { max_bbox };
    scoped_fonts(Some(tree.fontdb().clone()), || render::render_nodes(tree.root(), &ctx, transform, pixmap));
}

/// Renders a node onto the pixmap.
///
/// `transform` will be used as a root transform.
/// Can be used to position SVG inside the `pixmap`.
///
/// The expected pixmap size can be retrieved from `usvg::Node::abs_layer_bounding_box()`.
///
/// Returns `None` when `node` has a zero size.
///
/// The produced content is in the sRGB color space.
pub fn render_node(
    node: &usvg::Node,
    mut transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) -> Option<()> {
    let bbox = node.abs_layer_bounding_box()?;

    let target_size = tiny_skia::IntSize::from_wh(pixmap.width(), pixmap.height()).unwrap();
    let max_bbox = tiny_skia::IntRect::from_xywh(
        -(target_size.width() as i32) * 2,
        -(target_size.height() as i32) * 2,
        target_size.width() * 5,
        target_size.height() * 5,
    )
    .unwrap();

    transform = transform.pre_translate(-bbox.x(), -bbox.y());

    let ctx = render::Context { max_bbox };
    render::render_node(node, &ctx, transform, pixmap);

    Some(())
}

type FillPainter = fn(
    &mut tiny_skia::PixmapMut,
    &tiny_skia::Path,
    &tiny_skia::Paint,
    tiny_skia::FillRule,
    tiny_skia::Transform,
) -> bool;
type StrokePainter = fn(
    &mut tiny_skia::PixmapMut,
    &tiny_skia::Path,
    &tiny_skia::Paint,
    &tiny_skia::Stroke,
    tiny_skia::Transform,
) -> bool;
type PathPainter = (FillPainter, StrokePainter);

std::thread_local! {
    static PATH_PAINTER: core::cell::Cell<Option<PathPainter>> = const { core::cell::Cell::new(None) };
}

/// Path draws on the calling thread go to `fill` and `stroke` until `draw` returns or unwinds; a `false` result keeps the built-in rasterizer for that draw. Text keeps the built-in rasterizer.
pub fn with_path_painter<T>(fill: FillPainter, stroke: StrokePainter, draw: impl FnOnce() -> T) -> T {
    scoped_path_painter(Some((fill, stroke)), draw)
}

pub(crate) fn without_path_painter<T>(draw: impl FnOnce() -> T) -> T {
    scoped_path_painter(None, draw)
}

fn scoped_path_painter<T>(painter: Option<PathPainter>, draw: impl FnOnce() -> T) -> T {
    struct Restore(Option<PathPainter>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PATH_PAINTER.set(self.0);
        }
    }
    let _restore = Restore(PATH_PAINTER.replace(painter));
    draw()
}

pub(crate) fn path_painter() -> Option<PathPainter> {
    PATH_PAINTER.get()
}

type TextPainter = fn(
    &mut tiny_skia::PixmapMut,
    &usvg::Text,
    &usvg::fontdb::Database,
    tiny_skia::Transform,
    &mut dyn FnMut(&mut tiny_skia::PixmapMut, &usvg::Path),
) -> bool;

static TEXT_PAINTER: std::sync::OnceLock<TextPainter> = std::sync::OnceLock::new();

std::thread_local! {
    static FONTS: core::cell::RefCell<Option<std::sync::Arc<usvg::fontdb::Database>>> = const { core::cell::RefCell::new(None) };
}

/// Text nodes drawn by [`render`] go to `paint` first, with the tree's font database and a path drawer for decorations; a `false` result draws the flattened outlines.
pub fn set_text_painter(paint: TextPainter) {
    let _ = TEXT_PAINTER.set(paint);
}

fn scoped_fonts<T>(fonts: Option<std::sync::Arc<usvg::fontdb::Database>>, draw: impl FnOnce() -> T) -> T {
    struct Restore(Option<std::sync::Arc<usvg::fontdb::Database>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FONTS.set(self.0.take());
        }
    }
    let _restore = Restore(FONTS.replace(fonts));
    draw()
}

pub(crate) fn paint_text(
    text: &usvg::Text,
    ctx: &render::Context,
    transform: tiny_skia::Transform,
    pixmap: &mut tiny_skia::PixmapMut,
) -> bool {
    let Some(paint) = TEXT_PAINTER.get() else { return false };
    let mut draw_path = |pixmap: &mut tiny_skia::PixmapMut, path: &usvg::Path| {
        path::render(path, tiny_skia::BlendMode::SourceOver, ctx, transform, pixmap);
    };
    let Some(fonts) = FONTS.with_borrow(Option::clone) else { return false };
    paint(pixmap, text, &fonts, transform, &mut draw_path)
}

pub(crate) trait OptionLog {
    fn log_none<F: FnOnce()>(self, f: F) -> Self;
}

impl<T> OptionLog for Option<T> {
    #[inline]
    fn log_none<F: FnOnce()>(self, f: F) -> Self {
        self.or_else(|| {
            f();
            None
        })
    }
}
