//! Released group surfaces, kept for the next group layer of the same size.
//!
//! Every surface in the pool is all zero, like a new `Pixmap`. A group whose
//! ink is known paints only inside its ink window, so only that window is
//! cleared when the surface comes back and only that window is scanned for
//! the occupied rectangle. The oracle and debug builds check both claims on
//! the whole surface.

use std::collections::VecDeque;
use tiny_skia::Pixmap;

/// At most this many released surfaces are kept.
const MAX_SURFACES: usize = 4;
/// At most this many bytes of released surfaces are kept.
const MAX_BYTES: usize = 64 << 20;

/// The part of a surface a group may paint, in surface pixels, right and bottom exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) left: u32,
    pub(crate) top: u32,
    pub(crate) right: u32,
    pub(crate) bottom: u32,
}

impl Window {
    fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Default)]
pub(crate) struct GroupSurfaces {
    free: VecDeque<Pixmap>,
    bytes: usize,
}

impl GroupSurfaces {
    /// An all-zero surface of this size: a released one when the pool has it.
    pub(crate) fn take(&mut self, width: u32, height: u32) -> Option<Pixmap> {
        super::frame_stats::record_layers(|stats| stats.group_surfaces_taken += 1);
        if let Some(index) = self.free.iter().position(|p| p.width() == width && p.height() == height) {
            let surface = self.free.remove(index)?;
            self.bytes -= surface.data().len();
            super::frame_stats::record_layers(|stats| stats.group_surface_pool_hits += 1);
            return Some(surface);
        }
        Pixmap::new(width, height)
    }

    /// Clear the pixels a group may have painted (`window`, or the whole surface
    /// when it is `None`) and keep the surface, dropping the oldest when a bound
    /// is reached. With `verify`, the whole surface is checked to be zero first;
    /// a surface that is not is dropped and its first non-zero pixel returned.
    pub(crate) fn give(&mut self, mut surface: Pixmap, window: Option<Window>, verify: bool) -> Result<(), (u32, u32)> {
        clear(&mut surface, window);
        if verify {
            if let Some(pixel) = first_outside(&surface, None) { return Err(pixel); }
        }
        let bytes = surface.data().len();
        if bytes > MAX_BYTES { return Ok(()); }
        while self.free.len() >= MAX_SURFACES || self.bytes + bytes > MAX_BYTES {
            let Some(old) = self.free.pop_front() else { break };
            self.bytes -= old.data().len();
        }
        self.bytes += bytes;
        self.free.push_back(surface);
        let held = self.bytes as u64;
        super::frame_stats::record_layers(|stats| stats.group_surface_pool_peak_bytes = stats.group_surface_pool_peak_bytes.max(held));
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize { self.free.len() }
}

/// Zero `window`, or the whole surface.
pub(crate) fn clear(surface: &mut Pixmap, window: Option<Window>) {
    let Some(window) = window else {
        clear_whole(surface);
        return;
    };
    if window.right <= window.left { return; }
    let stride = surface.width() as usize * 4;
    let columns = window.left as usize * 4..window.right as usize * 4;
    for row in surface.data_mut().chunks_exact_mut(stride)
        .skip(window.top as usize).take(window.bottom.saturating_sub(window.top) as usize) {
        row[columns.clone()].fill(0);
    }
}

/// Zero a surface whose painted part is not known; kept out of line so profiles show it apart.
#[inline(never)]
fn clear_whole(surface: &mut Pixmap) {
    super::frame_stats::record_layers(|stats| stats.group_surfaces_cleared_whole += 1);
    surface.data_mut().fill(0);
}

/// The first non-zero pixel outside `window` in row order (anywhere when `None`).
pub(crate) fn first_outside(surface: &Pixmap, window: Option<Window>) -> Option<(u32, u32)> {
    let stride = surface.width() as usize * 4;
    for (y, row) in surface.data().chunks_exact(stride).enumerate() {
        for (x, pixel) in row.chunks_exact(4).enumerate() {
            if pixel != [0; 4] && !window.is_some_and(|w| w.contains(x as u32, y as u32)) {
                return Some((x as u32, y as u32));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pooled_surfaces_come_back_zero_and_paint_outside_the_window_is_caught() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move |n: u32| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) as u32) % n.max(1)
        };
        for outside in [false, true] {
            let mut pool = GroupSurfaces::default();
            let (mut written_outside, mut caught, mut reused) = (0, 0, 0);
            for _ in 0..200 {
                let (width, height) = ([16, 40, 67][next(3) as usize], [8, 24][next(2) as usize]);
                reused += usize::from(pool.free.iter().any(|p| p.width() == width && p.height() == height));
                let mut surface = pool.take(width, height).unwrap();
                assert_eq!(first_outside(&surface, None), None, "a surface from the pool is all zero");
                let (left, top) = (next(width), next(height));
                let window = Window { left, top, right: left + 1 + next(width - left), bottom: top + 1 + next(height - top) };
                let mut put = |surface: &mut Pixmap, x: u32, y: u32, value: u32| {
                    let v = 1 + value as u8;
                    surface.pixels_mut()[(y * width + x) as usize] = tiny_skia::PremultipliedColorU8::from_rgba(v, v, v, v).unwrap();
                };
                for _ in 0..1 + next(20) {
                    let (x, y) = (window.left + next(window.right - window.left), window.top + next(window.bottom - window.top));
                    put(&mut surface, x, y, next(255));
                }
                if outside {
                    let (x, y) = (next(width), next(height));
                    if !window.contains(x, y) {
                        put(&mut surface, x, y, next(255));
                        written_outside += 1;
                    }
                }
                let padding = next(4) as usize;
                let windowed = super::super::occupied_rect(&surface, padding, Some(window));
                let whole = super::super::occupied_rect(&surface, padding, None);
                match first_outside(&surface, Some(window)) {
                    Some(_) => {
                        caught += 1;
                        assert!(pool.give(surface, Some(window), true).is_err(), "the zero check on return also fails");
                    }
                    None => {
                        assert_eq!(windowed, whole, "a window scan equals the whole-surface scan");
                        assert_eq!(pool.give(surface, Some(window), true), Ok(()));
                    }
                }
                assert!(pool.len() <= MAX_SURFACES);
            }
            assert_eq!(caught, written_outside);
            assert!(reused > 0);
            if outside { assert!(caught > 0) } else { assert_eq!(caught, 0) }
        }
    }
}
