use super::*;
use crate::style::border_shape::{relevant_side, BorderShape};
use tiny_skia::{Mask, Path, Stroke};

mod corner;

type Edge = (Path, FillRule);

#[derive(Debug, PartialEq)]
pub(crate) struct OverflowShape {
    edge: Option<Edge>,
    inset: Option<Path>,
}

impl OverflowShape {
    pub(crate) fn resolve(
        style: &crate::LayoutStyle,
        rect: &crate::Rect,
        rem: f32,
        viewport: (f32, f32),
    ) -> Option<Self> {
        let local = crate::Rect {
            x: -style.border.left,
            y: -style.border.top,
            ..*rect
        };
        let contours = Contours::for_box(style, &local, rem, viewport)?;
        let (edge, offset) = contours.inner();
        let inset = edge.and_then(|(path, _)| stroke_edge(path, offset, 1.));
        Some(Self {
            edge: edge.cloned(),
            inset,
        })
    }

    pub(crate) fn fill(&self, mask: &mut Mask, x: f32, y: f32) {
        let transform = Transform::from_translate(x, y);
        if let Some((path, rule)) = &self.edge {
            mask.fill_path(path, *rule, true, transform);
            if let Some(stroke) = &self.inset {
                mask.invert();
                mask.fill_path(stroke, FillRule::Winding, true, transform);
                mask.invert();
            }
        }
    }
}

fn contour_stroke(path: &Path, width: f32) -> Stroke {
    let polygon = path.segments().all(|segment| {
        matches!(
            segment,
            tiny_skia::PathSegment::MoveTo(_)
                | tiny_skia::PathSegment::LineTo(_)
                | tiny_skia::PathSegment::Close
        )
    });
    Stroke {
        width,
        // Blink uses a large finite miter limit for straight joins so its square remains representable.
        miter_limit: if polygon { 1e10 } else { Stroke::default().miter_limit },
        ..Default::default()
    }
}

fn stroke_edge(path: &Path, offset: f32, scale: f32) -> Option<Path> {
    if offset == 0. {
        return None;
    }
    path.stroke(&contour_stroke(path, 2. * offset.abs()), scale)
}

pub(super) struct Contours {
    center: Option<Edge>,
    inner: Option<Edge>,
    paired: bool,
    rounded: [Option<shape::Rounded>; 2],
    corners: Option<corner::Corners>,
    width: f32,
    color: [u8; 4],
}

pub(super) fn paint_border(
    shape: Option<&Contours>,
    target: &mut Pixmap,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    clip: Option<&Mask>,
    scale: f32,
) {
    if let Some(shape) = shape {
        for shadow in style.box_shadows().rev().filter(|s| s.inset) {
            shape.shadow(target, shadow, None, clip, scale);
        }
        shape.paint_border(target, style, clip, scale);
    } else {
        paint_css_border(target, rect, style, clip, scale);
    }
}

pub(super) fn paint_outline(
    shape: Option<&Contours>,
    target: &mut Pixmap,
    rect: &crate::Rect,
    style: &crate::LayoutStyle,
    clip: Option<&Mask>,
    scale: f32,
) {
    if let Some(shape) = shape {
        shape.outline(target, style, clip, scale);
    } else {
        paint_css_outline(target, rect, None, style, clip, scale);
    }
}

fn box_corners(style: &crate::LayoutStyle, rect: &crate::Rect) -> Option<corner::Corners> {
    let exponents = *style.corner_shapes.as_deref()?;
    let radii = style.used_border_radii(rect.width, rect.height).resolve(rect.width, rect.height);
    if radii.is_zero() {
        return None;
    }
    Some(corner::Corners {
        rect: *rect,
        radii,
        exponents,
        border: crate::Sides {
            top: style.border.top,
            right: style.border.right,
            bottom: style.border.bottom,
            left: style.border.left,
        },
        padding: crate::Sides {
            top: style.padding.top,
            right: style.padding.right,
            bottom: style.padding.bottom,
            left: style.padding.left,
        },
    })
}

pub(super) fn corner_path(style: &crate::LayoutStyle, rect: &crate::Rect, inset: crate::Sides<f32>) -> Option<Path> {
    box_corners(style, rect)?.path(inset)
}

impl Contours {
    pub(super) fn resolve(
        shape: &BorderShape,
        style: &crate::LayoutStyle,
        rect: &crate::Rect,
        rem: f32,
        viewport: (f32, f32),
    ) -> Self {
        let resolve = |edge: &crate::style::shape::Shape| {
            shape::geometry(edge, style, style, rect, rem, viewport)
                .map(|(path, rule, rounded)| (Some((path, rule)), rounded))
                .unwrap_or_default()
        };
        let (center, outer_rounded) = resolve(&shape.outer);
        let (inner, inner_rounded) = shape.inner.as_ref().map(resolve).unwrap_or((None, outer_rounded));
        let (width, color) = relevant_side(style);
        Self {
            center,
            inner,
            paired: shape.inner.is_some(),
            rounded: [outer_rounded, inner_rounded],
            corners: None,
            width,
            color,
        }
    }

    pub(super) fn for_box(
        style: &crate::LayoutStyle,
        rect: &crate::Rect,
        rem: f32,
        viewport: (f32, f32),
    ) -> Option<Self> {
        if let Some(shape) = style.border_shape.as_deref() {
            return Some(Self::resolve(shape, style, rect, rem, viewport));
        }
        let corners = box_corners(style, rect)?;
        let (width, color) = relevant_side(style);
        let center = corners
            .path(crate::Sides::all(0.))
            .map(|p| (p, FillRule::Winding));
        let bordered = corners.border.as_array().iter().any(|&width| width > 0.);
        let inner = bordered
            .then(|| corners.path(corners.border))
            .flatten()
            .map(|p| (p, FillRule::Winding));
        Some(Self {
            center,
            inner,
            paired: bordered,
            rounded: [None; 2],
            corners: Some(corners),
            width,
            color,
        })
    }

    fn outer(&self) -> (Option<&Edge>, f32) {
        (
            self.center.as_ref(),
            if self.paired || self.corners.is_some() {
                0.0
            } else {
                self.width * 0.5
            },
        )
    }

    fn inner(&self) -> (Option<&Edge>, f32) {
        if self.paired {
            (self.inner.as_ref(), 0.0)
        } else {
            (
                self.center.as_ref(),
                if self.corners.is_some() {
                    0.
                } else {
                    -self.width * 0.5
                },
            )
        }
    }

    fn rounded_box(&self, inner: bool) -> Option<shape::Rounded> {
        let rounded = self.rounded[usize::from(inner)]?;
        let (_, offset) = if inner { self.inner() } else { self.outer() };
        Some(rounded.outset(offset))
    }

    pub(super) fn background_path(
        &self,
        clip: crate::BackgroundClip,
        border_area: bool,
        style: &crate::LayoutStyle,
        scale: f32,
    ) -> Option<Path> {
        if border_area {
            let bounds = CoverageEdge::new(self.outer(), scale).bounds()?;
            return Some(PathBuilder::from_rect(bounds));
        }
        if let Some(corners) = &self.corners {
            return match clip {
                crate::BackgroundClip::ContentBox => {
                    let a = corners.border;
                    let b = corners.padding;
                    corners.path(crate::Sides {
                        top: a.top + b.top,
                        right: a.right + b.right,
                        bottom: a.bottom + b.bottom,
                        left: a.left + b.left,
                    })
                }
                crate::BackgroundClip::PaddingBox => Some(self.inner().0?.0.clone()),
                crate::BackgroundClip::BorderBox
                    if style.border_image_css.as_deref().is_none_or(|v| v.trim().eq_ignore_ascii_case("none"))
                        && corners.border.as_array().iter().all(|width| width * scale >= 2.)
                        && style.border_model.styles.as_array().iter().all(|s| *s == crate::BorderStyle::Solid)
                        && style.border_model.colors.as_array().iter().all(|color| {
                            color.or(style.border_color).or(style.color).unwrap_or(crate::color::BLACK).to_rgba8()[3] == 255
                        }) => corners.path(corners.border.map(|width| width * 0.5)),
                _ => Some(self.outer().0?.0.clone()),
            };
        }
        let edge = if self.paired {
            self.inner.as_ref()
        } else {
            self.center.as_ref()
        };
        Some(edge?.0.clone())
    }

    pub(super) fn border_mask(
        &self,
        surface: &Pixmap,
        ancestor: Option<&Mask>,
        scale: f32,
    ) -> Option<Mask> {
        let transform = raster_transform(scale);
        let mut mask = edge_coverage(
            self.outer(),
            surface.width(),
            surface.height(),
            transform,
            scale,
        )?;
        if self.inner().0.is_some() {
            let hole = edge_coverage(
                self.inner(),
                surface.width(),
                surface.height(),
                transform,
                scale,
            )?;
            for (a, b) in mask.data_mut().iter_mut().zip(hole.data()) {
                *a = a.saturating_sub(*b);
            }
        }
        if let Some(clip) = ancestor {
            for (a, b) in mask.data_mut().iter_mut().zip(clip.data()) {
                *a = ((u16::from(*a) * u16::from(*b) + 127) / 255) as u8;
            }
        }
        Some(mask)
    }

    fn paint_border(
        &self,
        pixmap: &mut Pixmap,
        style: &crate::LayoutStyle,
        clip: Option<&Mask>,
        scale: f32,
    ) {
        if self.corners.is_some() && !self.paired {
            return;
        }
        if self.paired {
            let colors = if self.corners.is_some() {
                style.border_model.colors.map(|color| {
                    color
                        .or(style.border_color)
                        .or(style.color)
                        .unwrap_or(crate::color::BLACK)
                        .to_rgba8()
                })
            } else {
                crate::Sides::all(self.color)
            };
            self.ring(pixmap, self.outer(), self.inner(), colors, clip, scale);
        } else if self.width > 0. && self.color[3] != 0 {
            if let Some(rounded) = self.rounded_box(false).filter(shape::Rounded::circular_corners) {
                paint_uniform_border(pixmap, &rounded.rect, self.width, crate::BorderStyle::Solid,
                    self.color, rounded.radii, clip, scale);
                return;
            }
            if let Some((path, _)) = &self.center {
                let [r, g, b, a] = self.color;
                let mut paint = Paint::default();
                paint.anti_alias = true;
                paint.set_color(Color::from_rgba8(r, g, b, a));
                pixmap.stroke_path(
                    path,
                    &paint,
                    &contour_stroke(path, self.width),
                    raster_transform(scale),
                    clip,
                );
            }
        }
    }

    pub(super) fn outline(
        &self,
        pixmap: &mut Pixmap,
        style: &crate::LayoutStyle,
        clip: Option<&Mask>,
        scale: f32,
    ) {
        let width = style.outline.used_width();
        if width <= 0. {
            return;
        }
        if let Some(rounded) = self.rounded_box(false) {
            paint_css_outline(pixmap, &rounded.rect, Some(rounded.radii), style, clip, scale);
            return;
        }
        let (edge, base) = self.outer();
        let start = base + style.outline.offset;
        let color = style
            .outline
            .color
            .or(style.color)
            .unwrap_or(crate::color::BLACK)
            .to_rgba8();
        style.outline.paint_bands(|lo, hi| {
            let (lo, hi) = (start + lo, start + hi);
            if let Some(corners) = &self.corners {
                let edge = |distance: f32| {
                    corners.path(crate::Sides::all(-distance)).map(|p| (p, FillRule::Winding))
                };
                let (outer, inner) = (edge(hi), edge(lo));
                self.ring(pixmap, (outer.as_ref(), 0.), (inner.as_ref(), 0.), crate::Sides::all(color), clip, scale);
            } else {
                self.ring(pixmap, (edge, hi), (edge, lo), crate::Sides::all(color), clip, scale);
            }
        });
    }

    pub(super) fn backdrop_mask(
        &self,
        width: u32,
        height: u32,
        origin: (f32, f32),
        scale: f32,
    ) -> Option<Mask> {
        edge_coverage(
            self.outer(),
            width,
            height,
            Transform::from_row(scale, 0., 0., scale, origin.0, origin.1),
            scale,
        )
    }

    pub(super) fn content_mask(
        &self,
        surface: &Pixmap,
        parent: Option<&Mask>,
        scale: f32,
    ) -> Option<Mask> {
        let mut mask = edge_coverage(
            self.inner(),
            surface.width(),
            surface.height(),
            raster_transform(scale),
            scale,
        )?;
        if let Some(parent) = parent {
            for (a, b) in mask.data_mut().iter_mut().zip(parent.data()) {
                *a = ((u16::from(*a) * u16::from(*b) + 127) / 255) as u8;
            }
        }
        Some(mask)
    }

    pub(super) fn shadow(
        &self,
        pixmap: &mut Pixmap,
        shadow: &crate::BoxShadow,
        layers: Option<&mut layers::RasterLayers>,
        clip: Option<&Mask>,
        scale: f32,
    ) {
        let color = shadow.color.to_rgba8();
        if color[3] == 0 {
            return;
        }
        if let Some(rounded) = self.rounded_box(shadow.inset) {
            let rect = rounded.rect;
            let rect = crate::Rect {
                x: rect.x * scale,
                y: rect.y * scale,
                width: rect.width * scale,
                height: rect.height * scale,
            };
            if rect.width <= 0. || rect.height <= 0. {
                return;
            }
            let shadow = crate::BoxShadow {
                offset_x: shadow.offset_x * scale,
                offset_y: shadow.offset_y * scale,
                blur: shadow.blur * scale,
                spread: shadow.spread * scale,
                ..*shadow
            };
            let radii = rounded.radii.scaled(scale);
            raster_box_shadow(layers, pixmap, &shadow, &rect, radii, clip);
            return;
        }
        let (edge, distance) = if shadow.inset {
            self.inner()
        } else {
            self.outer()
        };
        let spread = if shadow.inset {
            -shadow.spread
        } else {
            shadow.spread
        };
        let corner_shadow = self.corners.as_ref().filter(|_| spread != 0.).map(|c| {
            c.path(c.inset(shadow.inset, -spread))
                .map(|p| (p, FillRule::Winding))
        });
        let spread_edge = match &corner_shadow {
            Some(edge) => (edge.as_ref(), 0.),
            None => (edge, distance + spread),
        };
        let owner_edge = CoverageEdge::new((edge, distance), scale);
        let expanded = (spread != 0.).then(|| CoverageEdge::new(spread_edge, scale));
        let shadow_edge = expanded.as_ref().unwrap_or(&owner_edge);
        let Some(bounds) = owner_edge.bounds() else { return };
        let shadow_bounds = shadow_edge.bounds().unwrap_or(bounds);
        let sigma = shadow.blur.max(0.) * 0.5 * scale;
        let offset = (shadow.offset_x * scale, shadow.offset_y * scale);
        let blur_reach = (sigma * 3.).ceil() + 2.;
        let left = (bounds.left() * scale).min(shadow_bounds.left() * scale + offset.0 - blur_reach).floor().max(0.) as i32;
        let top = (bounds.top() * scale).min(shadow_bounds.top() * scale + offset.1 - blur_reach).floor().max(0.) as i32;
        let right = (bounds.right() * scale).max(shadow_bounds.right() * scale + offset.0 + blur_reach).ceil().min(pixmap.width() as f32) as i32;
        let bottom = (bounds.bottom() * scale).max(shadow_bounds.bottom() * scale + offset.1 + blur_reach).ceil().min(pixmap.height() as f32) as i32;
        let Some(crop) = tiny_skia::IntRect::from_ltrb(left, top, right, bottom) else { return };
        let transform = |dx, dy| Transform::from_row(scale, 0., 0., scale, dx - left as f32, dy - top as f32);
        let (w, h) = (crop.width(), crop.height());
        let Some(mut shape) =
            shadow_edge.mask(w, h, transform(offset.0, offset.1))
        else {
            return;
        };
        let Some(mut owner) = owner_edge.mask(w, h, transform(0., 0.))
        else {
            return;
        };
        gaussian_blur_alpha(shape.data_mut(), w as usize, h as usize, sigma);
        if shadow.inset {
            shape.invert();
        } else {
            owner.invert();
        }
        let Some(mut tile) = Pixmap::new(w, h) else {
            return;
        };
        for ((pixel, a), b) in tile
            .pixels_mut()
            .iter_mut()
            .zip(shape.data())
            .zip(owner.data())
        {
            let alpha =
                ((u32::from(color[3]) * u32::from(*a) * u32::from(*b) + 32512) / 65025) as u8;
            *pixel =
                tiny_skia::ColorU8::from_rgba(color[0], color[1], color[2], alpha).premultiply();
        }
        pixmap.draw_pixmap(
            left,
            top,
            tile.as_ref(),
            &Default::default(),
            Transform::identity(),
            clip,
        );
    }

    fn ring(
        &self,
        pixmap: &mut Pixmap,
        outer: (Option<&Edge>, f32),
        inner: (Option<&Edge>, f32),
        colors: crate::Sides<[u8; 4]>,
        clip: Option<&Mask>,
        scale: f32,
    ) {
        if colors.as_array().iter().all(|c| c[3] == 0) {
            return;
        }
        let edge = CoverageEdge::new(outer, scale);
        let Some(bounds) = edge.bounds() else { return };
        let x = (bounds.left() * scale).floor().max(0.) as i32;
        let y = (bounds.top() * scale).floor().max(0.) as i32;
        let right = (bounds.right() * scale).ceil().min(pixmap.width() as f32) as i32;
        let bottom = (bounds.bottom() * scale).ceil().min(pixmap.height() as f32) as i32;
        let Some(crop) = tiny_skia::IntRect::from_ltrb(x, y, right, bottom) else { return };
        let transform = Transform::from_row(scale, 0., 0., scale, -(x as f32), -(y as f32));
        let Some(mut mask) = edge.mask(crop.width(), crop.height(), transform) else { return };
        if let Some(hole) = inner.0.and_then(|_| edge_coverage(inner, crop.width(), crop.height(), transform, scale)) {
            for (a, b) in mask.data_mut().iter_mut().zip(hole.data()) {
                *a = a.saturating_sub(*b);
            }
        }
        let Some(mut tile) = Pixmap::new(crop.width(), crop.height()) else {
            return;
        };
        let [first, right, bottom, left] = colors.as_array();
        if let Some(corners) = self
            .corners
            .as_ref()
            .filter(|_| right != first || bottom != first || left != first)
        {
            let colors = colors
                .as_array()
                .map(|[r, g, b, a]| tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply());
            let rect = corners.rect;
            let widths = corners.border.as_array();
            let stride = tile.width() as usize;
            for (i, pixel) in tile.pixels_mut().iter_mut().enumerate() {
                let u = (x as f32 + (i % stride) as f32 + 0.5) / scale - rect.x;
                let v = (y as f32 + (i / stride) as f32 + 0.5) / scale - rect.y;
                let distances = [v, rect.width - u, rect.height - v, u];
                let mut closest = f32::INFINITY;
                for side in 0..4 {
                    let distance = distances[side] / widths[side];
                    if widths[side] > 0. && distance < closest {
                        closest = distance;
                        *pixel = colors[side];
                    }
                }
            }
        } else {
            tile.fill(Color::from_rgba8(first[0], first[1], first[2], first[3]));
        }
        tile.apply_mask(&mask);
        pixmap.draw_pixmap(
            x,
            y,
            tile.as_ref(),
            &Default::default(),
            Transform::identity(),
            clip,
        );
    }
}

struct CoverageEdge<'a> {
    edge: Option<&'a Edge>,
    distance: f32,
    stroke: Option<Path>,
}

impl<'a> CoverageEdge<'a> {
    fn new((edge, distance): (Option<&'a Edge>, f32), scale: f32) -> Self {
        let stroke = edge.and_then(|(path, _)| stroke_edge(path, distance, scale));
        Self { edge, distance, stroke }
    }

    fn bounds(&self) -> Option<tiny_skia::Rect> {
        let bounds = self.edge?.0.bounds();
        if self.distance > 0. {
            if let Some(stroke) = &self.stroke {
                return bounds.join(&stroke.bounds());
            }
        }
        Some(bounds)
    }

    fn mask(&self, width: u32, height: u32, transform: Transform) -> Option<Mask> {
        let mut mask = Mask::new(width, height)?;
        if let Some((path, rule)) = self.edge {
            mask.fill_path(path, *rule, true, transform);
            if let Some(stroke) = &self.stroke {
                if self.distance < 0. { mask.invert(); }
                mask.fill_path(stroke, FillRule::Winding, true, transform);
                if self.distance < 0. { mask.invert(); }
            }
        }
        Some(mask)
    }
}

fn edge_coverage(
    edge: (Option<&Edge>, f32),
    width: u32,
    height: u32,
    transform: Transform,
    scale: f32,
) -> Option<Mask> {
    CoverageEdge::new(edge, scale).mask(width, height, transform)
}
