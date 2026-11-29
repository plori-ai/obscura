use tiny_skia::{IntRect, Pixmap};

pub use tiny_skia::IntRect as DamageRect;

pub fn changed_rows(previous: Option<&Pixmap>, current: &Pixmap) -> Vec<DamageRect> {
    changed_rows_within(previous, current, None)
}

#[derive(Default)]
pub struct FrameBuffers {
    spare: Option<Pixmap>,
    previous: Option<Pixmap>,
    patch_damage: Option<Vec<IntRect>>,
    replayed: Option<Vec<IntRect>>,
}

impl FrameBuffers {
    pub fn offer_previous(&mut self, frame: std::sync::Arc<Pixmap>) -> Option<std::sync::Arc<Pixmap>> {
        self.recycle_previous();
        match std::sync::Arc::try_unwrap(frame) {
            Ok(pixels) => { self.previous = Some(pixels); None }
            Err(frame) => Some(frame),
        }
    }

    pub fn recycle_previous(&mut self) {
        if let Some(pixels) = self.previous.take() { self.recycle(pixels); }
    }

    pub(crate) fn take_previous(&mut self) -> Option<Pixmap> { self.previous.take() }

    pub(crate) fn set_previous(&mut self, pixels: Option<Pixmap>) { self.previous = pixels; }

    pub(crate) fn patch_previous(&mut self, mut previous: Pixmap, current: Pixmap, regions: &[IntRect]) -> Pixmap {
        let width = previous.width();
        let height = previous.height();
        let stride = width as usize;
        let mut changed = vec![false; height.div_ceil(2) as usize];
        let source = current.pixels();
        let target = previous.pixels_mut();
        for region in regions {
            let left = region.left() as usize;
            let len = region.width() as usize;
            for y in region.top() as usize..region.bottom() as usize {
                let start = y * stride + left;
                let src = &source[start..start + len];
                let dst = &mut target[start..start + len];
                if dst != src {
                    changed[y / 2] = true;
                    dst.copy_from_slice(src);
                }
            }
        }
        self.patch_damage = Some(row_pair_damage(width, height, changed));
        self.recycle(current);
        previous
    }

    pub fn recycle(&mut self, pixmap: Pixmap) {
        self.spare = Some(pixmap);
    }

    pub(crate) fn take_spare(&mut self) -> Option<Pixmap> {
        self.spare.take()
    }

    pub(crate) fn set_replayed(&mut self, rects: Option<Vec<IntRect>>) {
        self.replayed = rects;
        self.patch_damage = None;
    }

    pub fn forget_replay(&mut self) {
        self.set_replayed(None);
    }

    /// Rows outside the last replayed rectangles are copies of `previous`.
    pub fn changed_rows(&self, previous: Option<&Pixmap>, current: &Pixmap) -> Vec<DamageRect> {
        self.patch_damage.clone().unwrap_or_else(||
            changed_rows_within(previous.or(self.previous.as_ref()), current, self.replayed.as_deref()))
    }
}

fn changed_rows_within(previous: Option<&Pixmap>, current: &Pixmap, replayed: Option<&[IntRect]>) -> Vec<DamageRect> {
    let (width, height) = (current.width(), current.height());
    let Some(previous) = previous.filter(|p| p.width() == width && p.height() == height) else {
        return vec![IntRect::from_xywh(0, 0, width, height).unwrap()];
    };
    let pairs = height.div_ceil(2) as usize;
    let compared = replayed.map(|rects| {
        let mut rows = vec![false; pairs];
        for rect in rects {
            let top = rect.top().clamp(0, height as i32) as usize / 2;
            let bottom = (rect.bottom().clamp(0, height as i32) as usize).div_ceil(2);
            rows[top..bottom.max(top)].fill(true);
        }
        rows
    });
    let stride = width as usize * 4;
    let old = previous.data().chunks(stride * 2);
    let new = current.data().chunks(stride * 2);
    row_pair_damage(width, height, old.zip(new).enumerate().map(|(i, (a, b))|
        compared.as_ref().is_none_or(|rows| rows[i]) && a != b))
}

fn row_pair_damage(width: u32, height: u32, pairs: impl IntoIterator<Item = bool>) -> Vec<DamageRect> {
    let mut regions = Vec::new();
    let mut start = None;
    for (i, changed) in pairs.into_iter().enumerate() {
        let top = (2 * i) as i32;
        if changed {
            start.get_or_insert(top);
        } else if let Some(y) = start.take() {
            regions.push(IntRect::from_ltrb(0, y, width as i32, top).unwrap());
        }
    }
    if let Some(y) = start {
        regions.push(IntRect::from_ltrb(0, y, width as i32, height as i32).unwrap());
    }
    regions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_rows_cover_old_and_new_ink_and_pair_the_last_odd_row() {
        let mut a = Pixmap::new(7, 9).unwrap();
        let mut b = a.clone();
        a.data_mut()[7 * 4 + 3] = 255;
        b.data_mut()[8 * 7 * 4 + 3] = 255;
        assert_eq!(
            changed_rows(Some(&a), &b),
            [
                DamageRect::from_xywh(0, 0, 7, 2).unwrap(),
                DamageRect::from_xywh(0, 8, 7, 1).unwrap(),
            ]
        );
        assert!(changed_rows(Some(&b), &b).is_empty());
        assert_eq!(
            changed_rows(None, &b),
            [DamageRect::from_xywh(0, 0, 7, 9).unwrap()]
        );
    }

    #[test]
    fn replayed_rows_give_the_same_damage_as_a_full_comparison() {
        for (width, height) in [(7u32, 9u32), (16, 16), (5, 1), (3, 12)] {
            let before = Pixmap::new(width, height).unwrap();
            for rows in [vec![(0, 1)], vec![(1, 3), (6, 7)], vec![(height as i32 - 1, height as i32)], vec![(2, height as i32 + 4)]] {
                let mut after = before.clone();
                let mut rects = Vec::new();
                for (top, bottom) in rows {
                    let bottom = bottom.min(height as i32);
                    if top >= bottom { continue }
                    for y in top..bottom {
                        after.data_mut()[(y as usize * width as usize + width as usize - 1) * 4 + 3] = 200;
                    }
                    rects.push(DamageRect::from_ltrb(width as i32 - 1, top, width as i32, bottom).unwrap());
                }
                let mut buffers = FrameBuffers::default();
                buffers.set_replayed(Some(rects));
                assert_eq!(buffers.changed_rows(Some(&before), &after), changed_rows(Some(&before), &after));
                buffers.forget_replay();
                assert_eq!(buffers.changed_rows(Some(&before), &after), changed_rows(Some(&before), &after));
            }
        }
        let before = Pixmap::new(4, 8).unwrap();
        let mut after = before.clone();
        after.data_mut()[3] = 1;
        after.data_mut()[6 * 16 + 3] = 1;
        let mut buffers = FrameBuffers::default();
        buffers.set_replayed(Some(vec![DamageRect::from_ltrb(0, 5, 4, 7).unwrap()]));
        assert_eq!(buffers.changed_rows(Some(&before), &after), [DamageRect::from_ltrb(0, 6, 4, 8).unwrap()]);
    }
}

use crate::{CaptureRegion, DomLayout, Rect};
use obscura_dom::{DomTree, NodeId};
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Placement {
    opacity: f32,
    rect: Rect,
    world: crate::Matrix4,
    leaf: bool,
    reads_backdrop: bool,
    text_bounds: Option<Rect>,
}

#[derive(Default)]
pub(crate) struct Placements(Option<HashMap<NodeId, Placement>>);

impl Placements {
    pub(crate) fn reads_backdrop(&self) -> bool {
        self.0.as_ref().is_some_and(|items| items.values().any(|p| p.reads_backdrop))
    }

    pub(crate) fn projected_extent(&self) -> Option<(i32, i32)> {
        let placements = self.0.as_ref()?;
        placements.values().filter(|p| !p.world.is_translation()).map(|p| (
            ((p.rect.x + p.rect.width).ceil() as i32).saturating_add(2),
            ((p.rect.y + p.rect.height).ceil() as i32).saturating_add(2),
        )).reduce(|(x, y), (w, h)| (x.max(w), y.max(h)))
    }

    pub(crate) fn update(
        &mut self,
        tree: &DomTree,
        layout: &mut DomLayout,
        region: CaptureRegion,
        ink: &mut HashMap<NodeId, DamageRect>,
        changed: &[NodeId],
    ) -> Option<Vec<DamageRect>> {
        let old = self.0.take();
        if region.scale != 1.
            || region.x != 0.
            || region.y != 0.
            || layout.rects.len() > 4096
            || !layout.generated_boxes.is_empty()
        {
            return None;
        }
        let mut current = HashMap::new();
        for (&id, rect) in &layout.rects {
            let Some(style) = layout.styles.get(&id) else {
                continue;
            };
            if style.display == crate::Display::None {
                continue;
            }
            let node = tree.borrow_node(id)?;
            let Some(tag) = node.as_element() else {
                continue;
            };
            let world = layout.transforms.get(&id).copied().unwrap_or_default();
            let leaf = node.first_child.is_none() && !style.ignores_used_box_sizes()
                && !matches!(tag.local.as_ref(), "html" | "body");
            let invisible = style.opacity == Some(0.);
            if invisible && !leaf { continue; }
            let projected = !world.planar_affine().is_some_and(|m| m.is_identity() || m.is_translation());
            let (x, y) = layout.translates.get(&id).copied().unwrap_or_default();
            if style.perspective.is_some()
                || style.used_preserve_3d()
                || style.backface_hidden
                || !matches!(
                    tag.local.as_ref(),
                    "html"
                        | "body"
                        | "main"
                        | "section"
                        | "div"
                        | "span"
                        | "article"
                        | "aside"
                        | "p"
                        | "b"
                )
                || style.box_shadow.is_some()
                || style.text_shadow.is_some()
                || style.filter_blur.is_some()
                || style.filter_color_ops.is_some()
                || style.has_css_mask_or_clip()
                || style.background_images.is_some()
                || style.background_image.is_some()
                || style.content_image.is_some()
                || style.background_gradient.is_some()
                || !style.background_gradient_layers.is_empty()
                || style.background_radial_gradient.is_some()
                || style.background_conic_gradient.is_some()
                || style.border_shape.is_some()
                || style.border_image.is_some()
                || style.before_content.is_some()
                || style.after_content.is_some()
                || style.before_pseudo.is_some()
                || style.after_pseudo.is_some()
                || style.outline.used_width() > 0.
                || style.border != crate::Edges::default()
                || projected && (!leaf || (x, y) != (0., 0.) || style.backdrop_filter.is_some() || style.mix_blend_mode.is_some())
            {
                if invisible { continue; }
                return None;
            }
            let bounds = if projected {
                world.visible_bounds(Rect {
                    x: rect.x - 2., y: rect.y - 2., width: rect.width + 4., height: rect.height + 4.,
                })
            } else {
                Rect { x: rect.x + x, y: rect.y + y, ..*rect }
            };
            if projected && (bounds.x < 0. || bounds.y < 0.
                || bounds.x + bounds.width + 2. > region.width || bounds.y + bounds.height + 2. > region.height)
            {
                if invisible { continue; }
                return None;
            }
            let before = old.as_ref().and_then(|items| items.get(&id));
            let text_bounds = match before {
                _ if !changed.is_empty() => None,
                Some(before) if before.rect == bounds && before.world == world => before.text_bounds,
                Some(_) => layout.ifc_items.get(&id).and_then(|&index| {
                    if projected || style.display_contents || matches!(tag.local.as_ref(), "html" | "body")
                        || style.first_line_style.is_some() || style.first_letter_style.is_some()
                        || !crate::dom::rendered_children(tree, id).iter().all(|child|
                            tree.with_node(*child, |node| node.is_text()) == Some(true)) {
                        return None;
                    }
                    layout.text_engine.box_and_glyph_bounds(index, (x, y), bounds)
                }),
                _ => None,
            };
            current.insert(
                id,
                Placement {
                    opacity: style.opacity.unwrap_or(1.),
                    reads_backdrop: !invisible && (style.backdrop_filter.is_some() || style.mix_blend_mode.is_some()),
                    world,
                    rect: bounds,
                    text_bounds,
                    leaf,
                },
            );
        }
        self.0 = Some(current);
        let current = self.0.as_ref()?;
        let old = old?;
        if old.len() != current.len() { return None; }
        let mut regions = Vec::new();
        let mut moved_or_repainted = false;
        let mut opacity_changes = Vec::new();
        for (id, now) in current {
            let before = old.get(id)?;
            if now.opacity == 0. && before.opacity == 0. { continue; }
            let invalidated = changed.contains(id);
            let moved = now.rect != before.rect || now.world != before.world;
            if !invalidated && !moved && now.opacity == before.opacity && now.leaf == before.leaf
                && now.reads_backdrop == before.reads_backdrop { continue; }
            moved_or_repainted |= invalidated || moved;
            if now.opacity != before.opacity { opacity_changes.push(*id); }
            if now.world != before.world && now.rect == before.rect && !(before.leaf && now.leaf) { return None; }
            if before.leaf && now.leaf {
                for placement in [before, now].into_iter().filter(|p| p.opacity != 0.) {
                    if let Some(rect) = screen_rect(placement.rect, region) { add_region(&mut regions, rect); }
                }
            } else if !invalidated && before.rect == now.rect && before.opacity < 1. && now.opacity < 1.
                && ink.contains_key(id) {
                add_region(&mut regions, ink[id]);
            } else if let Some(new_ink) = now.text_bounds {
                match before.text_bounds {
                    Some(old_ink) => {
                        if let Some(rect) = screen_rect(old_ink, region) { add_region(&mut regions, rect); }
                    }
                    None => add_region(&mut regions, *ink.get(id)?),
                }
                if let Some(rect) = screen_rect(new_ink, region) { add_region(&mut regions, rect); }
            } else {
                return None;
            }
            if regions.len() > 16 { return None; }
        }
        if regions.is_empty() { return None; }
        let mut readers: Vec<_> = current.values().chain(old.values()).filter(|p| p.reads_backdrop)
            .filter_map(|p| screen_rect(p.rect, region)).collect();
        while let Some(i) = readers.iter().position(|r| regions.iter().any(|dirty| dirty.intersect(r).is_some())) {
            add_region(&mut regions, readers.swap_remove(i));
        }
        if moved_or_repainted {
            ink.clear();
        } else {
            for id in opacity_changes {
                let mut ancestor = crate::dom::rendered_parent(tree, id);
                while let Some(parent) = ancestor {
                    ink.remove(&parent);
                    ancestor = crate::dom::rendered_parent(tree, parent);
                }
            }
        }
        Some(regions)
    }
}

fn screen_rect(rect: Rect, region: CaptureRegion) -> Option<DamageRect> {
    DamageRect::from_ltrb(
        (rect.x.floor() as i32).saturating_sub(2).max(0),
        (rect.y.floor() as i32).saturating_sub(2).max(0),
        ((rect.x + rect.width).ceil() as i32).saturating_add(2).min(region.width as i32),
        ((rect.y + rect.height).ceil() as i32).saturating_add(2).min(region.height as i32),
    )
}

fn add_region(regions: &mut Vec<DamageRect>, mut rect: DamageRect) {
    let mut i = 0;
    while i < regions.len() {
        let other = regions[i];
        if rect.intersect(&other).is_some() {
            rect = DamageRect::from_ltrb(rect.left().min(other.left()), rect.top().min(other.top()),
                rect.right().max(other.right()), rect.bottom().max(other.bottom())).unwrap();
            regions.swap_remove(i);
            i = 0;
        } else {
            i += 1;
        }
    }
    regions.push(rect);
}
