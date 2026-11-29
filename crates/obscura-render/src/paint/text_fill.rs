use super::{border_shape, image_layers, TextFillSurface};
use crate::inline::TextFillOwner;
use crate::{BackgroundClip, LayoutStyle, Rect};
use std::collections::HashMap;
use tiny_skia::{IntRect, Pixmap, PremultipliedColorU8};

type Layers = HashMap<TextFillOwner, (TextFillSurface, TextFill)>;

#[derive(Default)]
pub(crate) struct TextFills {
    pub(super) live: Layers,
    previous: HashMap<TextFillOwner, TextFill>,
    scratch: Option<TextFill>,
}

impl TextFills {
    pub(super) fn begin_paint(&mut self) {
        self.previous.clear();
        self.previous.extend(self.live.drain().map(|(owner, (_, fill))| (owner, fill)));
        if let Some(fill) = self.scratch.take() {
            self.previous.insert(TextFillOwner::Own, fill);
        }
    }

    pub(super) fn take(&mut self, owner: TextFillOwner) -> TextFill {
        self.live.remove(&owner).map(|(_, fill)| fill)
            .or_else(|| self.previous.remove(&owner))
            .or_else(|| self.scratch.take()).unwrap_or_default()
    }

    pub(super) fn recycle(&mut self, layer: TextFill) {
        self.scratch = Some(layer);
    }
}

#[derive(Default)]
pub(crate) struct TextFill {
    area: Option<IntRect>,
    pixels: Vec<PremultipliedColorU8>,
}

impl TextFill {
    pub(super) fn begin(&mut self, target: &mut Pixmap, rect: Rect, scale: f32, style: &LayoutStyle) {
        let bounds = |scale: f32| {
            let left = (rect.x * scale).floor() as i32;
            let top = (rect.y * scale).floor() as i32;
            let right = ((rect.x + rect.width) * scale).ceil() as i32;
            let bottom = ((rect.y + rect.height) * scale).ceil() as i32;
            (left, top, right, bottom)
        };
        let (mut l, mut t, mut r, mut b) = bounds(scale);
        if scale != 1. && (style.background_conic_gradient.is_some() || style.background_image.is_some()
            || style.background_gradient_layers.iter().any(|g| matches!(g, crate::BackgroundGradientLayer::Conic { .. }))) {
            let (x, y, right, bottom) = bounds(1.);
            l = l.min(x); t = t.min(y); r = r.max(right); b = b.max(bottom);
        }
        self.area = IntRect::from_ltrb(l.saturating_sub(1).max(0), t.saturating_sub(1).max(0),
            r.saturating_add(1).min(target.width() as i32), b.saturating_add(1).min(target.height() as i32));
        let len = self.area.map_or(0, |area| area.width() as usize * area.height() as usize);
        self.pixels.resize(len, PremultipliedColorU8::TRANSPARENT);
        self.rows(target, |saved, row| {
            saved.copy_from_slice(row);
            row.fill(PremultipliedColorU8::TRANSPARENT);
        });
    }

    pub(super) fn finish(&mut self, target: &mut Pixmap) {
        self.rows(target, |saved, painted| saved.swap_with_slice(painted));
    }

    fn rows(&mut self, target: &mut Pixmap, mut f: impl FnMut(&mut [PremultipliedColorU8], &mut [PremultipliedColorU8])) {
        let Some(area) = self.area else { return };
        let stride = target.width() as usize;
        let width = area.width() as usize;
        let start = area.top() as usize * stride;
        for (saved, row) in self.pixels.chunks_exact_mut(width).zip(target.pixels_mut()[start..].chunks_exact_mut(stride)) {
            let left = area.left() as usize;
            f(saved, &mut row[left..left + width]);
        }
    }

    pub(crate) fn pixel(&self, x: u32, y: u32) -> Option<PremultipliedColorU8> {
        let area = self.area?;
        let x = x.checked_sub(area.left() as u32)?;
        let y = y.checked_sub(area.top() as u32)?;
        if x >= area.width() || y >= area.height() { return None; }
        Some(self.pixels[y as usize * area.width() as usize + x as usize])
    }

    #[cfg(test)]
    pub(super) fn pixels(&self) -> &[PremultipliedColorU8] { &self.pixels }
}

pub(super) fn bounds(rect: Rect, style: &LayoutStyle, rem: f32, viewport: (f32, f32), scale: f32) -> Rect {
    let mut ink = rect;
    for name in ["padding-box", "content-box"] {
        ink = ink.union(&image_layers::bounds(name, &rect, style));
    }
    if let Some(shape) = border_shape::Contours::for_box(style, &rect, rem, viewport) {
        for (kind, border_area) in [(BackgroundClip::BorderBox, true), (BackgroundClip::BorderBox, false),
            (BackgroundClip::PaddingBox, false), (BackgroundClip::ContentBox, false)] {
            if let Some(path) = shape.background_path(kind, border_area, style, scale) {
                let p = path.bounds();
                ink = ink.union(&Rect { x: p.x(), y: p.y(), width: p.width(), height: p.height() });
            }
        }
    }
    ink
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{Color, FillRule, Mask, Paint, PathBuilder, Transform};

    #[test]
    fn isolated_fill_samples_match_a_transparent_target_and_leave_the_backdrop_intact() {
        let mut target = Pixmap::new(43, 37).unwrap();
        for (i, pixel) in target.pixels_mut().iter_mut().enumerate() {
            *pixel = PremultipliedColorU8::from_rgba((i % 83) as u8, 7, 46, 191).unwrap();
        }
        let original = target.clone();
        let mut isolated = TextFill::default();
        let style = LayoutStyle::default();
        for (x, y, width, scale) in [(3.25, 7.75, 15., 1.), (-4.5, 6.75, 23., 1.5),
            (22., -1.5, 8.5, 0.75), (79., 2., 10., 2.)] {
            let rect = Rect { x, y, width, height: 11.3 };
            let mut reference = Pixmap::new(target.width(), target.height()).unwrap();
            let path = PathBuilder::from_circle(x + width / 2., y + 5.5, 4.75).unwrap();
            let mut mask = Mask::new(target.width(), target.height()).unwrap();
            for (i, value) in mask.data_mut().iter_mut().enumerate() { *value = (i % 251) as u8; }
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(223, 51, 27, 137));
            let draw = |pixmap: &mut Pixmap| pixmap.fill_path(&path, &paint, FillRule::Winding,
                Transform::from_scale(scale, scale), Some(&mask));
            isolated.begin(&mut target, rect, scale, &style);
            draw(&mut target);
            isolated.finish(&mut target);
            draw(&mut reference);
            assert_eq!(target, original);
            for y in 0..reference.height() {
                for x in 0..reference.width() {
                    assert_eq!(isolated.pixel(x, y).unwrap_or(PremultipliedColorU8::TRANSPARENT), reference.pixel(x, y).unwrap());
                }
            }
        }
    }
}
