//! Observation applies only to the thread executing the draw.

use crate::{FillRule, Mask, Paint, Path, Pixmap, PixmapPaint, PixmapRef, Rect, Stroke, Transform};
use core::cell::Cell;

/// Arguments are borrowed before the pixmap is modified.
#[derive(Debug, Clone, Copy)]
pub enum Draw<'a> {
    Rect(Rect, &'a Paint<'a>, Transform, Option<&'a Mask>),
    Path(&'a Path, &'a Paint<'a>, FillRule, Transform, Option<&'a Mask>),
    Stroke(&'a Path, &'a Paint<'a>, &'a Stroke, Transform, Option<&'a Mask>),
    Image(i32, i32, PixmapRef<'a>, &'a PixmapPaint, Transform, Option<&'a Mask>),
    Mask(&'a Mask),
}

type Observer = fn(&Pixmap, Draw<'_>) -> bool;

std::thread_local! {
    static OBSERVER: Cell<Option<Observer>> = const { Cell::new(None) };
}

/// Returning `true` from the observer skips the raster write. The prior observer is restored on return or unwind.
pub fn with_observer<T>(observer: Observer, draw: impl FnOnce() -> T) -> T {
    with_optional_observer(Some(observer), draw)
}

pub fn without_observer<T>(draw: impl FnOnce() -> T) -> T {
    with_optional_observer(None, draw)
}

fn with_optional_observer<T>(observer: Option<Observer>, draw: impl FnOnce() -> T) -> T {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) { OBSERVER.set(self.0); }
    }
    let _restore = Restore(OBSERVER.replace(observer));
    draw()
}

pub(crate) fn active() -> bool {
    OBSERVER.get().is_some()
}

#[inline]
pub(crate) fn emit<'a>(target: &Pixmap, arguments: impl FnOnce() -> Draw<'a>) -> bool {
    OBSERVER.get().is_some_and(|observer| observer(target, arguments()))
}
