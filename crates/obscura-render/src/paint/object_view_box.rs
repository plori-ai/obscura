use crate::style::shape::{Outline, Shape};
use crate::{LayoutStyle, Rect};

pub(super) struct ViewBox {
    shape: Shape,
    font: f32,
    root: f32,
    viewport: (f32, f32),
    density: f32,
}

impl ViewBox {
    pub(super) fn from_style(
        style: &LayoutStyle,
        root: f32,
        viewport: (f32, f32),
        density: f32,
    ) -> Option<Self> {
        let value = style.image_longhands.as_ref()?.get("object-view-box")?;
        Some(Self {
            shape: Shape::specified(value)?,
            font: style.font_size.unwrap_or(16.),
            root,
            viewport,
            density,
        })
    }

    pub(super) fn bounds(&self, width: f32, height: f32) -> Option<Rect> {
        let Outline::Inset { kind, edges, .. } = &self.shape.outline else {
            return None;
        };
        super::shape::inset_bounds(kind, edges, width, height, &|s, basis| {
            crate::style::resolve_contextual_length(
                s,
                self.font,
                self.root,
                self.viewport.0 / 100.,
                self.viewport.1 / 100.,
                basis,
            )
        })
    }

    pub(super) fn destination(
        &self,
        rect: &Rect,
        intrinsic: (f32, f32),
        fit: crate::ObjectFit,
        position: crate::ObjectPosition,
    ) -> Option<(Rect, Rect)> {
        let (w, h) = (intrinsic.0 / self.density, intrinsic.1 / self.density);
        let view = self.bounds(w, h)?;
        if view.width <= 0. || view.height <= 0. {
            return Some((Rect::default(), Rect::default()));
        }
        let clip = super::object_fit_dest_positioned(rect, view.width, view.height, fit, position);
        let (sx, sy) = (clip.width / view.width, clip.height / view.height);
        Some((
            Rect {
                x: clip.x - view.x * sx,
                y: clip.y - view.y * sy,
                width: w * sx,
                height: h * sy,
            },
            clip,
        ))
    }
}
