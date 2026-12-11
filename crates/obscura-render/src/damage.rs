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
    pub(crate) native_previous: Option<Pixmap>,
    pub(crate) native_spare: Option<Pixmap>,
    resampler: Option<crate::capture_resample::Lanczos3>,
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
        let mut changed = vec![false; height.div_ceil(2) as usize];
        Self::patch_regions(&mut previous, &current, regions, |y, _| changed[y / 2] = true);
        self.patch_damage = Some(row_pair_damage(width, height, changed));
        self.recycle(current);
        previous
    }

    fn patch_regions(previous: &mut Pixmap, current: &Pixmap, regions: &[IntRect], mut changed: impl FnMut(usize, &IntRect)) {
        let stride = previous.width() as usize;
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
                    changed(y, region);
                    dst.copy_from_slice(src);
                }
            }
        }
    }

    pub(crate) fn has_output(&self, borrowed: Option<&Pixmap>, size: (u32, u32)) -> bool {
        borrowed.or(self.previous.as_ref()).is_some_and(|frame| (frame.width(), frame.height()) == size)
    }

    pub(crate) fn patch_native(&mut self, mut previous: Pixmap, replay: Pixmap, regions: &[IntRect]) -> Vec<IntRect> {
        let mut dirty: Vec<IntRect> = Vec::new();
        Self::patch_regions(&mut previous, &replay, regions, |y, region| {
            let y = y as i32;
            if let Some(last) = dirty.last_mut().filter(|last|
                last.left() == region.left() && last.right() == region.right() && last.bottom() == y)
            {
                *last = IntRect::from_ltrb(last.left(), last.top(), last.right(), y + 1).unwrap();
            } else {
                dirty.push(IntRect::from_ltrb(region.left(), y, region.right(), y + 1).unwrap());
            }
        });
        self.native_previous = Some(previous);
        self.native_spare = Some(replay);
        dirty
    }

    pub(crate) fn resample_output(
        &mut self, borrowed: Option<&Pixmap>, output_size: (u32, u32), regions: Option<&[IntRect]>,
    ) -> Option<(Pixmap, u64)> {
        let dimensions_match = |p: &Pixmap| (p.width(), p.height()) == output_size;
        let previous = self.previous.take().filter(|p| borrowed.is_none() && dimensions_match(p));
        let owned = previous.is_some();
        let spare = self.take_spare().filter(dimensions_match);
        let mut output = previous.or(spare).or_else(|| Pixmap::new(output_size.0, output_size.1))?;
        if regions.is_some() && !owned {
            output.data_mut().copy_from_slice(borrowed.unwrap().data());
        }
        let source = self.native_previous.as_ref().unwrap();
        let native_size = (source.width(), source.height());
        if self.resampler.as_ref().is_none_or(|r| !r.matches(native_size, output_size)) {
            self.resampler = Some(crate::capture_resample::Lanczos3::new(native_size, output_size));
        }
        let mut changed = vec![false; output.height().div_ceil(2) as usize];
        let sampler = self.resampler.as_mut().unwrap();
        let pixels = if let Some(regions) = regions {
            sampler.patch(source.data(), output.data_mut(), regions, &mut changed)
        } else {
            sampler.resize_all(source.data(), output.data_mut(), &mut changed);
            u64::from(output_size.0) * u64::from(output_size.1)
        };
        if owned || regions.is_some() {
            self.patch_damage = Some(row_pair_damage(output.width(), output.height(), changed));
        }
        Some((output, pixels))
    }

    pub(crate) fn clear_native(&mut self) {
        self.native_previous = None;
        self.native_spare = None;
        self.resampler = None;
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
        self.clear_native();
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
    fn changed_bitmap_rows_bound_each_changed_pixel_and_update_the_copy() {
        for width in [1usize, 15, 16, 17, 33, 270] {
            let before: Vec<u8> = (0..width * 4 * 6).map(|i| (i * 7 % 251) as u8).collect();
            for changes in [vec![], vec![(0, 0)], vec![(width - 1, 2)], vec![(width / 2, 1), (0, 1)], vec![(width - 1, 4), (0, 5)]] {
                let mut after = before.clone();
                for &(x, y) in &changes { after[(y * width + x) * 4 + 1] = before[(y * width + x) * 4 + 1] ^ 0x40; }
                let mut kept = before.clone();
                let runs = changed_bitmap_rows(&mut kept, &after, width, usize::MAX);
                assert_eq!(kept, after);
                let mut expected: Vec<[usize; 4]> = Vec::new();
                for y in 0..6 {
                    let xs: Vec<usize> = changes.iter().filter(|c| c.1 == y).map(|c| c.0).collect();
                    let Some((&left, &right)) = xs.iter().min().zip(xs.iter().max()) else { continue };
                    match expected.last_mut() {
                        Some(run) if run[3] == y => *run = [run[0].min(left), run[1], run[2].max(right + 1), y + 1],
                        _ => expected.push([left, y, right + 1, y + 1]),
                    }
                }
                assert_eq!(runs, Some(expected), "width {width} changes {changes:?}");
            }
        }
    }

    #[test]
    fn changed_bitmap_rows_stop_once_the_changed_runs_pass_the_limit() {
        let width = 20;
        let before = vec![0u8; width * 4 * 8];
        let mut after = before.clone();
        for (x, y) in [(3, 2), (12, 3), (5, 6)] { after[(y * width + x) * 4] = 9; }
        let mut kept = before.clone();
        assert_eq!(changed_bitmap_rows(&mut kept, &after, width, 21), Some(vec![[3, 2, 13, 4], [5, 6, 6, 7]]));
        assert_eq!(kept, after);
        let mut kept = before.clone();
        assert_eq!(changed_bitmap_rows(&mut kept, &after, width, 20), None);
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
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy)]
struct Placement {
    opacity: f32,
    rect: Rect,
    world: crate::Matrix4,
    local: crate::Matrix4,
    local_rect: Rect,
    svg_device_transform: Option<[u32; 4]>,
    own_layer: bool,
    leaf: bool,
    reads_backdrop: bool,
    volatile: bool,
    transformed_layer: Option<NodeId>,
    canvas_background: bool,
    blend_backdrop: bool,
    backdrop_ancestor: bool,
    inline: bool,
    content: u64,
    text: Option<Result<Rect, &'static str>>,
    subtree: Result<Rect, &'static str>,
    /// Every pixel the subtree paints: each element's ink expanded by its own accumulated
    /// reach. Before the bottom-up pass visits the element it holds its children's union.
    output: Option<Result<Rect, &'static str>>,
    reach: f32,
    parent: Option<NodeId>,
    svg_owner: Option<NodeId>,
}

impl Placement {
    fn same_paint_inputs(&self, old: &Self) -> bool {
        !self.volatile && self.same_inputs_besides_content(old)
    }

    fn same_inputs_besides_content(&self, old: &Self) -> bool {
        self.content == old.content && self.opacity == old.opacity
            && self.svg_device_transform == old.svg_device_transform
            && self.leaf == old.leaf && self.reads_backdrop == old.reads_backdrop
            && self.canvas_background == old.canvas_background && self.blend_backdrop == old.blend_backdrop
            && self.backdrop_ancestor == old.backdrop_ancestor && self.parent == old.parent && self.svg_owner == old.svg_owner
    }
}

struct RetainedCanvas {
    size: (u32, u32),
    pixels: Vec<u8>,
    style: crate::LayoutStyle,
    skip: u32,
    back_off: u32,
}

enum CanvasChange {
    Same,
    Rows(Vec<Rect>),
}

#[derive(Default)]
pub(crate) struct Placements {
    previous: Option<HashMap<NodeId, Placement>>,
    canvases: HashMap<NodeId, RetainedCanvas>,
    pub(crate) permanently_volatile_subtrees: HashSet<NodeId>,
    pub(crate) unchanged_groups: HashSet<NodeId>,
    changed_ancestor: HashSet<NodeId>,
    pub(crate) changed_roots: HashSet<NodeId>,
    pub(crate) compared: bool,
    hidden: HashSet<NodeId>,
    out_of_flow: HashSet<NodeId>,
}

pub(crate) const MAX_PLACED_BOXES: usize = 4096;

const SVG_OVERFLOW_INK: &str = "visible SVG overflow ink unavailable before paint";
const SVG_FILTER_REFERENCE_INK: &str = "filter that references an SVG filter element";

impl Placements {
    pub(crate) fn remains_hidden(&self, id: NodeId, layout: &DomLayout) -> bool {
        self.hidden.contains(&id) && layout.styles.get(&id).is_some_and(|s| s.display == crate::Display::None)
    }

    /// Subtree ink in document coordinates, each element's ink expanded by its
    /// accumulated reach. Layout translations are already included in the placements.
    /// `None` when the ink is not bounded.
    pub(crate) fn ink(&self, id: NodeId) -> Option<Rect> {
        let placement = self.previous.as_ref()?.get(&id)?;
        match placement.output {
            Some(output) => output.ok(),
            // Elements inside an inline SVG are not visited by the bottom-up pass.
            None => placement.subtree.ok().map(|ink| outset(ink, placement.reach)),
        }
    }

    pub(crate) fn retention_refusal(&self, id: NodeId) -> Option<&'static str> {
        if !self.compared { Some("list incomplete") }
        else if self.permanently_volatile_subtrees.contains(&id) { Some("volatile subtree") }
        else if self.changed_ancestor.contains(&id) { Some("ancestor changed") }
        else if !self.unchanged_groups.contains(&id) { Some("subtree changed") }
        else { None }
    }

    pub(crate) fn update(
        &mut self,
        tree: &DomTree,
        layout: &mut DomLayout,
        region: CaptureRegion,
        raster_size: [u32; 2],
        ink: &mut HashMap<NodeId, DamageRect>,
        changed: &[NodeId],
        complete_change: Option<crate::frame_change::FrameChange>,
        composite_only: &HashSet<NodeId>,
        order: &crate::paint::PaintOrder,
        image_versions: &HashMap<NodeId, crate::paint::ImageSourceKey>,
        svg_ink: &HashMap<NodeId, Rect>,
        canvas_surfaces: &dyn crate::paint::CanvasSurfaceSource,
        predict_damage: bool,
    ) -> Result<Vec<DamageRect>, &'static str> {
        let old = self.previous.take();
        let retained_canvases = std::mem::take(&mut self.canvases);
        let hidden_before = std::mem::take(&mut self.hidden);
        let out_of_flow_before = std::mem::take(&mut self.out_of_flow);
        self.unchanged_groups.clear();
        self.changed_ancestor.clear();
        self.changed_roots.clear();
        self.compared = false;
        // The admission pass includes unplaced descendants, which the placement comparison cannot visit.
        let rendered = crate::dom::rendered_descendants(tree, tree.document());
        self.permanently_volatile_subtrees.clear();
        let mut image_groups = HashMap::new();
        let mut retained_images = HashSet::new();
        for &image in image_versions.keys() {
            for node in std::iter::successors(Some(image), |id| crate::dom::rendered_parent(tree, *id)) {
                if *image_groups.entry(node).or_insert_with(|| crate::paint::RasterSourceClass::retains_group(tree, layout, node)) {
                    retained_images.insert(image);
                }
            }
        }
        for &id in &rendered {
            if tree.with_node(id, |n| n.as_element().is_some_and(|tag|
                permanently_volatile_element(tag.ns.as_ref(), tag.local.as_ref(), retained_images.contains(&id)))).unwrap_or(false) {
                for ancestor in std::iter::successors(Some(id), |id| crate::dom::rendered_parent(tree, *id)) {
                    if !self.permanently_volatile_subtrees.insert(ancestor) { break; }
                }
            }
        }
        self.permanently_volatile_subtrees.extend(image_groups.into_iter().filter_map(|(node, retained)| (!retained).then_some(node)));
        if region.scale > 1. || region.x != 0. || region.y != 0. {
            return Err("scaled or offset capture");
        }
        if layout.rects.len() > MAX_PLACED_BOXES {
            return Err("more than 4096 boxes");
        }
        let device_rect = |bounds| screen_rect(bounds, region.scale, raster_size);
        let viewport = (region.width, region.height);
        let canvas = crate::paint::canvas_background_source(tree, layout);
        let root = canvas.map(|canvas| canvas.root);
        let root_font_size = root
            .and_then(|root| layout.styles.get(&root)).and_then(|style| style.font_size).unwrap_or(16.0);
        let mut current = HashMap::new();
        let svg_owners: HashMap<_, _> = order.inline_svgs.iter().flat_map(|&root| {
            tree.descendants(root).into_iter().filter(|node| layout.rects.contains_key(node)).map(move |node| (node, root))
        }).collect();
        let ids: Vec<(NodeId, Rect)> = layout.rects.iter().map(|(&id, &rect)| (id, rect)).collect();
        for (id, rect) in ids {
            let rect = &rect;
            let Some(style) = layout.styles.get(&id) else { continue };
            if style.display == crate::Display::None { continue; }
            let sized = !style.ignores_used_box_sizes();
            let node = tree.borrow_node(id).ok_or("box without a node")?;
            let Some(tag) = node.as_element() else { continue };
            let world = layout.transforms.get(&id).copied().unwrap_or_default();
            let leaf = node.first_child.is_none() && sized && !matches!(tag.local.as_ref(), "html" | "body");
            let transformed = layout.local_transforms.get(&id).is_some_and(|m| !m.is_translation() || *m != m.flattened())
                || order.scene_planes.contains(&id);
            let translate = layout.translates.get(&id).copied().unwrap_or_default();
            let bounds = Rect { x: rect.x + translate.0, y: rect.y + translate.1, ..*rect };
            let image_version = image_versions.get(&id);
            let volatile = volatile_element(tree, id, tag.ns.as_ref(), tag.local.as_ref(), retained_images.contains(&id));
            let svg = tag.local.as_ref() == "svg";
            let svg_owner = svg_owners.get(&id).copied();
            let text = svg_owner.is_none().then(|| text_ink(tree, layout, id, translate, bounds, !svg)).flatten();
            let style = &layout.styles[&id];
            let content = {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                crate::paint::gradient_dither_input(style, translate).hash(&mut hasher);
                image_version.hash(&mut hasher);
                for text in [&style.before_content, &style.after_content] { text.hash(&mut hasher); }
                for pseudo in [style.before_pseudo.as_deref(), style.after_pseudo.as_deref()] {
                    pseudo.map(|pseudo| (&pseudo.before_content, &pseudo.after_content)).hash(&mut hasher);
                }
                hasher.finish()
            };
            let canvas_background = canvas.is_some_and(|canvas| canvas.source == id) && crate::paint::has_background(style);
            let known_svg_ink = svg_ink.get(&id).copied();
            let own = if svg_owner.is_some() {
                Ok(bounds)
            } else if svg && known_svg_ink.is_none() && crate::paint::inline_svg_visible_overflow(style) != (false, false) {
                Err(SVG_OVERFLOW_INK)
            } else {
                own_ink(tree, layout, id, canvas_background, style, bounds, translate, region, viewport, root_font_size)
                    .map(|own| known_svg_ink.map_or(own, |ink| own.union(&ink)))
                    .and_then(|own| match text { Some(Err(reason)) => Err(reason), Some(Ok(text)) => Ok(own.union(&text)), None => Ok(own) })
            };
            current.insert(id, Placement {
                opacity: style.opacity.unwrap_or(1.),
                rect: bounds,
                local: layout.local_transforms.get(&id).map_or(crate::Matrix4::IDENTITY, |matrix| matrix.around(-rect.x, -rect.y, 0.)),
                local_rect: *rect,
                // Outlined SVG text reads the linear device transform even inside a moving group.
                svg_device_transform: if svg && tag.ns.as_ref() == "http://www.w3.org/2000/svg" {
                    crate::paint::svg_text_device_key(layout, id, style.image_device_scale.0)
                } else { None },
                own_layer: transformed,
                world,
                leaf,
                reads_backdrop: svg_owner.is_none() && style.opacity != Some(0.)
                    && (style.backdrop_filter.is_some() || style.mix_blend_mode.is_some()),
                volatile,
                transformed_layer: transformed.then_some(id),
                canvas_background,
                blend_backdrop: order.blend_backdrops.contains(&id) || (Some(id) == root && order.blend_backdrops.contains(&tree.document())),
                backdrop_ancestor: order.backdrop_ancestors.contains(&id),
                inline: (style.display == crate::Display::Inline || style.is_inline_block) && style.float.is_none()
                    && style.position != Some(taffy::Position::Absolute) && !style.position_fixed,
                content,
                text,
                subtree: own,
                output: None,
                reach: filter_reach(style, root_font_size, viewport),
                parent: crate::dom::rendered_parent(tree, id),
                svg_owner,
            });
        }
        let mut placed = Vec::with_capacity(current.len());
        for id in rendered {
            let Some(placement) = current.get(&id) else { continue };
            let parent = std::iter::successors(placement.parent, |p| crate::dom::rendered_parent(tree, *p))
                .find(|p| current.contains_key(p));
            let ancestor = parent.map(|p| current[&p]);
            let placement = current.get_mut(&id).unwrap();
            placement.parent = parent;
            if let Some(rect) = parent.and_then(|p| layout.rects.get(&p)) {
                placement.local_rect.x -= rect.x;
                placement.local_rect.y -= rect.y;
            }
            if let Some(parent) = ancestor {
                if parent.subtree == Err(SVG_FILTER_REFERENCE_INK) {
                    placement.subtree = Err(SVG_FILTER_REFERENCE_INK);
                }
                placement.reach += parent.reach;
                placement.transformed_layer = parent.transformed_layer.or(placement.transformed_layer);
            }
            placed.push(id);
        }
        let union = |a: Result<Rect, &'static str>, b: Result<Rect, &'static str>| match (a, b) {
            (Ok(a), Ok(b)) => Ok(a.union(&b)),
            (_, Err(SVG_FILTER_REFERENCE_INK)) => Err(SVG_FILTER_REFERENCE_INK),
            (Err(reason), _) | (_, Err(reason)) => Err(reason),
        };
        for &id in placed.iter().rev() {
            // An inline element's glyphs and their shadows are laid out in its owner's text,
            // as in the damage pass below.
            let owner_text = inline_owner_text(&current, id);
            let placement = current.get_mut(&id).unwrap();
            if placement.svg_owner.is_some() { continue; }
            let mapped_layer = placement.transformed_layer == Some(id)
                && !matches!(placement.subtree, Err(SVG_OVERFLOW_INK | SVG_FILTER_REFERENCE_INK));
            if mapped_layer {
                placement.subtree = crate::paint::transformed_layer_ink(tree, layout, order, id, root_font_size, viewport);
            }
            // A descendant's filter spreads its own ink past this element's subtree ink:
            // expand each element's ink by its own accumulated reach before the union.
            // A transformed layer's ink already maps its descendants with their filter margins.
            let reach = placement.reach;
            let own = placement.subtree.map(|ink| outset(ink, reach));
            let own = owner_text.map_or(own, |text| union(own, text.map(|text| outset(text, reach))));
            let output = match placement.output.filter(|_| !mapped_layer) {
                Some(children) => union(own, children),
                None => own,
            };
            placement.output = Some(output);
            let (subtree, parent) = (placement.subtree, placement.parent);
            let Some(parent) = parent.and_then(|parent| current.get_mut(&parent)) else { continue };
            parent.subtree = union(parent.subtree, subtree);
            parent.output = Some(parent.output.map_or(output, |children| union(children, output)));
        }
        self.previous = Some(current);
        for (&id, style) in &layout.styles {
            if style.display == crate::Display::None { self.hidden.insert(id); }
            if style.position == Some(taffy::Position::Absolute) || style.position_fixed { self.out_of_flow.insert(id); }
        }
        let current = self.previous.as_ref().unwrap();
        let old = old.as_ref();
        let listed: HashSet<_> = changed.iter().copied().collect();
        let canvas_changes = compare_canvases(retained_canvases, &mut self.canvases, tree, layout, canvas_surfaces, current, old,
            (root_font_size, viewport, raster_size[0] as f32 * raster_size[1] as f32 / (3. * region.scale * region.scale)));
        let mut indirect = HashSet::new();
        let mut mapped = true;
        for &node in changed {
            let owner = std::iter::successors(Some(node), |id| crate::dom::rendered_parent(tree, *id))
                .find(|id| current.contains_key(id) || old.is_some_and(|old| old.contains_key(id)));
            if let Some(id) = owner {
                if node != id { indirect.insert(id); }
            } else {
                mapped = false;
            }
        }
        let mut different = Vec::new();
        if let Some(old) = old {
            let mut ids: Vec<_> = current.keys().chain(old.keys()).copied().collect();
            ids.sort_unstable_by_key(|id| id.index());
            ids.dedup();
            let mut subtree_changed = HashSet::new();
            let mut inside_moving_root = HashSet::new();
            for &id in &placed {
                if let Some(parent) = current[&id].parent {
                    let moved = composite_only.contains(&parent) && old.get(&parent).is_some_and(|before|
                        before.local != current[&parent].local || before.local_rect != current[&parent].local_rect);
                    if moved || inside_moving_root.contains(&parent) { inside_moving_root.insert(id); }
                }
            }
            let changed_roots = &mut self.changed_roots;
            for id in ids {
                let (before, now) = (old.get(&id), current.get(&id));
                let pair = before.zip(now);
                let inputs_equal = match canvas_changes.get(&id) {
                    Some(change) => matches!(change, CanvasChange::Same),
                    None => !listed.contains(&id) && pair.is_some_and(|(b, n)| n.same_paint_inputs(b)),
                };
                let differs = !inputs_equal || !pair.is_some_and(|(b, n)| n.rect == b.rect && n.world == b.world
                    && n.transformed_layer == b.transformed_layer);
                // Damage and the changed-ancestor test use world space, including inherited motion.
                if predict_damage && differs { different.push(id); }
                if differs || indirect.contains(&id) { changed_roots.insert(id); }
                // Compare each edge of the subtree in its parent's coordinates. Equal local
                // rectangles and matrices along the path preserve the geometry in the group's
                // raster. A listed change, a changed parent or different paint inputs still
                // invalidate the source, even when its root moves in the very same frame.
                let changed_in_subtree = if inside_moving_root.contains(&id) {
                    !inputs_equal || !pair.is_some_and(|(b, n)| n.local_rect == b.local_rect
                        && n.local == b.local && n.own_layer == b.own_layer)
                } else { differs };
                if !changed_in_subtree && !indirect.contains(&id) { continue; }
                let composite = composite_only.contains(&id) && !indirect.contains(&id) && before.zip(now).is_some_and(|(b, n)|
                    !n.volatile && n.content == b.content && n.svg_device_transform == b.svg_device_transform && n.rect.width == b.rect.width && n.rect.height == b.rect.height
                    && n.leaf == b.leaf && n.canvas_background == b.canvas_background && n.parent == b.parent && n.svg_owner == b.svg_owner);
                if !composite { subtree_changed.insert(id); }
                for map in [old, current] {
                    let mut parent = map.get(&id).and_then(|p| p.parent);
                    while let Some(id) = parent {
                        subtree_changed.insert(id);
                        parent = map.get(&id).and_then(|p| p.parent);
                    }
                }
            }
            self.compared = mapped;
            if mapped {
                for id in placed {
                    if current[&id].parent.is_some_and(|p| changed_roots.contains(&p) || self.changed_ancestor.contains(&p)) {
                        self.changed_ancestor.insert(id);
                    } else if !subtree_changed.contains(&id) {
                        self.unchanged_groups.insert(id);
                    }
                }
            }
        }

        if !predict_damage { return Ok(Vec::new()); }
        // Failure to bound damage below still permits a full paint using the groups proved unchanged above.
        let old = old.ok_or("no previous placements")?;
        let mut regions = Vec::new();
        let output_rect = |placement: &Placement, area: Result<Rect, &'static str>| -> Result<Option<DamageRect>, &'static str> {
            let area = area?;
            let reach = placement.reach;
            let area = Rect { x: area.x - reach, y: area.y - reach, width: area.width + 2. * reach, height: area.height + 2. * reach };
            if ![area.x, area.y, area.x + area.width, area.y + area.height].into_iter().all(f32::is_finite) {
                return Err("non-finite damage bounds");
            }
            Ok(device_rect(area))
        };
        let damage = |map: &HashMap<NodeId, Placement>, placement: &Placement, area, regions: &mut Vec<DamageRect>| {
            let (placement, area) = placement.transformed_layer.map_or((placement, area), |root| (&map[&root], map[&root].subtree));
            if let Some(rect) = output_rect(placement, area)? { add_region(regions, rect); }
            if regions.len() > 16 { return Err("more than 16 damage regions"); }
            Ok(())
        };
        let layout_changed = complete_change == Some(crate::frame_change::FrameChange::Layout);
        let unrendered = |node: NodeId, owner: NodeId, hidden: &HashSet<NodeId>| {
            std::iter::successors(Some(node), |id| crate::dom::rendered_parent(tree, *id))
                .take_while(|id| *id != owner).any(|id| hidden.contains(&id))
        };
        for &node in changed {
            for (map, hidden) in [(old, &hidden_before), (current, &self.hidden)] {
                if map.contains_key(&node) { continue; }
                let owner = std::iter::successors(Some(node), |id| crate::dom::rendered_parent(tree, *id))
                    .take_while(|id| !hidden.contains(id)).find_map(|id| map.get(&id));
                if let Some(placement) = owner.filter(|p| p.opacity != 0.) {
                    if let Some(text) = placement.text {
                        damage(map, placement, text, &mut regions)?;
                    }
                    let mut bounded = placement.text.is_some();
                    let mut children = crate::dom::rendered_children(tree, node);
                    for _ in 0..tree.len() {
                        let Some(child) = children.pop() else { break };
                        if hidden.contains(&child) { continue; }
                        if let Some(placed) = map.get(&child) {
                            bounded = true;
                            if placed.opacity != 0. {
                                damage(map, placed, placed.subtree, &mut regions)?;
                            }
                        } else {
                            children.extend(crate::dom::rendered_children(tree, child));
                        }
                    }
                    if !children.is_empty() { return Err("invalid rendered ancestry"); }
                    if !bounded { damage(map, placement, placement.subtree, &mut regions)?; }
                }
            }
        }
        let owner_text = |map: &HashMap<NodeId, Placement>, first: &Placement| {
            let mut placement = first;
            while placement.inline {
                let parent = placement.parent?;
                placement = map.get(&parent)?;
                if let Some(text) = placement.text { return Some((parent, text)); }
            }
            None
        };
        let flow_text = |map: &HashMap<NodeId, Placement>, hidden: &HashSet<NodeId>, first: &Placement, regions: &mut Vec<DamageRect>| {
            let mut container = first;
            let mut id = None;
            loop {
                let Some(parent) = container.parent else { return Ok(()) };
                let Some(next) = map.get(&parent) else { return Ok(()) };
                (container, id) = (next, Some(parent));
                if !container.inline { break; }
            }
            let Some(id) = id else { return Ok(()) };
            if let Some(text) = container.text { damage(map, container, text, regions)?; }
            let mut unbounded = false;
            let mut pending = crate::dom::rendered_children(tree, id);
            for _ in 0..tree.len() {
                let Some(node) = pending.pop() else { return if unbounded { damage(map, container, container.subtree, regions) } else { Ok(()) } };
                if hidden.contains(&node) { continue; }
                match map.get(&node) {
                    Some(placed) if placed.inline => {
                        if let (true, Some(text)) = (placed.opacity != 0., placed.text) { damage(map, placed, text, regions)?; }
                    }
                    Some(_) => continue,
                    None => unbounded |= tree.with_node(node, |node| node.as_element().is_none()).unwrap_or(false),
                }
                pending.extend(crate::dom::rendered_children(tree, node));
            }
            damage(map, container, container.subtree, regions)
        };
        for &id in &different {
            let (before, now) = (old.get(&id), current.get(&id));
            if let (Some(CanvasChange::Rows(rows)), Some(now)) = (canvas_changes.get(&id), now) {
                for &row in rows { damage(current, now, Ok(row), &mut regions)?; }
                continue;
            }
            let paints = before.into_iter().chain(now).any(|p| p.opacity != 0.);
            let in_flow = before.is_some_and(|p| p.svg_owner.is_none() && !out_of_flow_before.contains(&id))
                || now.is_some_and(|p| p.svg_owner.is_none() && !self.out_of_flow.contains(&id));
            let moves_text = in_flow && ((layout_changed && listed.contains(&id)) || before.zip(now).is_none_or(|(before, now)|
                before.rect != now.rect || before.inline != now.inline || before.parent != now.parent));
            if !paints && !moves_text { continue; }
            for (map, placement, other) in [(old, before, now), (current, now, before)] {
                let owner = match placement {
                    Some(placement) => map.get(&placement.svg_owner.unwrap_or(id)),
                    None => other,
                };
                let Some(owner) = owner else { continue };
                if paints && placement.is_some() { damage(map, owner, owner.subtree, &mut regions)?; }
                let hidden = if std::ptr::eq(map, old) { &hidden_before } else { &self.hidden };
                if moves_text {
                    flow_text(map, hidden, owner, &mut regions)?;
                } else if let Some((container, text)) = owner_text(map, owner) {
                    damage(map, &map[&container], text, &mut regions)?;
                }
            }
        }
        if regions.is_empty() {
            debug_assert!(different.iter().all(|&id| !shows_ink(old, id, &device_rect) && !shows_ink(current, id, &device_rect)),
                "a differing element with ink on the surface must leave damage");
            // Nothing paints for a change under a boxless subtree in both frames, or of an inkless element that moves no other box.
            let layout_unchanged = complete_change.is_some_and(|change| change != crate::frame_change::FrameChange::Layout);
            let without_ink = complete_change.is_some() && self.compared && !changed.is_empty() && changed.iter()
                .filter(|node| !matches!(canvas_changes.get(node), Some(CanvasChange::Same))).all(|&node| {
                let owner = std::iter::successors(Some(node), |id| crate::dom::rendered_parent(tree, *id))
                    .find(|id| current.contains_key(id) || old.contains_key(id));
                owner.is_some_and(|owner| (unrendered(node, owner, &hidden_before) && unrendered(node, owner, &self.hidden))
                    || ((layout_unchanged || (out_of_flow_before.contains(&owner) && self.out_of_flow.contains(&owner)))
                        && !shows_ink(old, owner, &device_rect) && !shows_ink(current, owner, &device_rect)))
            });
            return if without_ink { Ok(regions) } else { Err("no damage found") };
        }
        // Replaying a reader's output requires repainting its backdrop input.
        let mut readers: Vec<_> = [current, old].into_iter().flat_map(|map| map.values().filter(|p| p.reads_backdrop)
            .map(move |p| p.transformed_layer.map_or(p, |root| &map[&root])))
            .map(|p| (device_rect(p.transformed_layer.and_then(|_| p.subtree.ok()).unwrap_or(p.rect)),
                output_rect(p, p.subtree))).collect();
        loop {
            if let Some(i) = readers.iter().position(|(source, output)| {
                output.is_err() || source.iter().chain(output.iter().flatten())
                    .any(|needed| regions.iter().any(|dirty| dirty.intersect(needed).is_some()))
            }) {
                let (source, output) = readers.swap_remove(i);
                if let Some(source) = source { add_region(&mut regions, source); }
                if let Some(output) = output? { add_region(&mut regions, output); }
            } else {
                break;
            }
            if regions.len() > 16 { return Err("more than 16 damage regions"); }
        }
        ink.clear();
        Ok(regions)
    }
}

fn compare_canvases(
    mut retained: HashMap<NodeId, RetainedCanvas>, canvases: &mut HashMap<NodeId, RetainedCanvas>, tree: &DomTree, layout: &DomLayout,
    source: &dyn crate::paint::CanvasSurfaceSource, current: &HashMap<NodeId, Placement>,
    old: Option<&HashMap<NodeId, Placement>>, (root_font_size, viewport, replay_limit): (f32, (f32, f32), f32),
) -> HashMap<NodeId, CanvasChange> {
    let mut changes = HashMap::new();
    for (&id, now) in current {
        let canvas = now.svg_owner.is_none() && tree.with_node(id, |n| n.as_element().is_some_and(|tag|
            tag.local.as_ref() == "canvas" && tag.ns.as_ref() == "http://www.w3.org/1999/xhtml")).unwrap_or(false);
        if !canvas { continue; }
        let (Some(surface), Some(style)) = (source.surface(id), layout.styles.get(&id)) else { continue };
        let (size, bytes) = (surface.size(), surface.bytes());
        let before = old.and_then(|old| old.get(&id));
        let comparable = retained.get(&id).filter(|kept| kept.size == size && kept.style == *style).is_some()
            && before.is_some_and(|b| now.same_inputs_besides_content(b) && now.rect == b.rect && now.world == b.world
                && now.transformed_layer == b.transformed_layer);
        match retained.remove(&id) {
            Some(mut kept) if kept.skip > 1 => {
                kept.skip -= 1;
                canvases.insert(id, kept);
            }
            Some(mut kept) if comparable && kept.skip == 0 => {
                let (dest, clip) = crate::paint::canvas_bitmap_rects(style, now.rect, size, root_font_size, viewport);
                let (sx, sy) = (dest.width / size.0 as f32, dest.height / size.1 as f32);
                let Some(rows) = changed_bitmap_rows(&mut kept.pixels, bytes, size.0 as usize, (replay_limit / (sx * sy)) as usize) else {
                    kept.back_off = (kept.back_off * 2).clamp(1, MAX_CANVAS_BACK_OFF);
                    kept.skip = kept.back_off + 1;
                    canvases.insert(id, kept);
                    continue;
                };
                kept.back_off = 0;
                // Filtering reads up to two source pixels past a changed one.
                let shown: Vec<Rect> = rows.into_iter().filter(|_| now.opacity != 0.).filter_map(|[left, top, right, bottom]| Rect {
                    x: dest.x + (left as f32 - 2.) * sx,
                    y: dest.y + (top as f32 - 2.) * sy,
                    width: (right - left) as f32 * sx + 4. * sx,
                    height: (bottom - top) as f32 * sy + 4. * sy,
                }.intersect(&clip)).collect();
                let change = if shown.is_empty() { CanvasChange::Same } else { CanvasChange::Rows(shown) };
                changes.insert(id, change);
                canvases.insert(id, kept);
            }
            kept => {
                let (mut pixels, back_off) = kept.map_or((Vec::new(), 0), |kept| (kept.pixels, kept.back_off));
                pixels.clear();
                pixels.extend_from_slice(bytes);
                canvases.insert(id, RetainedCanvas { size, pixels, style: style.clone(), skip: 0, back_off });
            }
        }
    }
    changes
}

// A comparison that finds more than the replay limit backs off for 1, 2, 4 ... frames, since such a frame repaints in full.
const MAX_CANVAS_BACK_OFF: u32 = 16;

fn changed_bitmap_rows(kept: &mut [u8], next: &[u8], width: usize, limit: usize) -> Option<Vec<[usize; 4]>> {
    const MAX_RUNS: usize = 8;
    let stride = width * 4;
    let mut runs: Vec<[usize; 4]> = Vec::new();
    if stride == 0 { return Some(runs); }
    let height = kept.len() / stride;
    let area = |r: &[usize; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    let mut closed = 0;
    for y in 0..height {
        let (old, new) = (&mut kept[y * stride..(y + 1) * stride], &next[y * stride..(y + 1) * stride]);
        if old == new { continue; }
        let (Some(first), Some(end)) = (first_difference(old, new), difference_end(old, new)) else { continue };
        let (left, right) = (first / 4, end.div_ceil(4));
        old[left * 4..right * 4].copy_from_slice(&new[left * 4..right * 4]);
        match runs.last_mut() {
            Some(run) if run[3] == y => *run = [run[0].min(left), run[1], run[2].max(right), y + 1],
            last => {
                closed += last.map_or(0, |run| area(run));
                runs.push([left, y, right, y + 1]);
            }
        }
        if closed + runs.last().map_or(0, area) > limit { return None; }
    }
    if runs.len() > MAX_RUNS {
        let all = runs.iter().fold(runs[0], |a, r| [a[0].min(r[0]), a[1].min(r[1]), a[2].max(r[2]), a[3].max(r[3])]);
        runs = vec![all];
    }
    Some(runs)
}

const COMPARE_BLOCK: usize = 64;

fn blocks_differ(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) != 0
}

fn first_difference(a: &[u8], b: &[u8]) -> Option<usize> {
    let blocks = a.len() / COMPARE_BLOCK;
    let start = (0..blocks).map(|i| i * COMPARE_BLOCK)
        .find(|&at| blocks_differ(&a[at..at + COMPARE_BLOCK], &b[at..at + COMPARE_BLOCK])).unwrap_or(blocks * COMPARE_BLOCK);
    a[start..].iter().zip(&b[start..]).position(|(x, y)| x != y).map(|i| start + i)
}

fn difference_end(a: &[u8], b: &[u8]) -> Option<usize> {
    let blocks = a.len() / COMPARE_BLOCK;
    let end = (0..blocks).map(|i| a.len() - i * COMPARE_BLOCK)
        .find(|&end| blocks_differ(&a[end - COMPARE_BLOCK..end], &b[end - COMPARE_BLOCK..end])).unwrap_or(a.len() - blocks * COMPARE_BLOCK);
    a[..end].iter().zip(&b[..end]).rposition(|(x, y)| x != y).map(|i| i + 1)
}

// Content whose picture can change without a mutation the style probe sees; an SVG does so only through animation elements.
pub(crate) fn volatile_element(tree: &DomTree, id: NodeId, namespace: &str, local: &str, static_image: bool) -> bool {
    if matches!(local, "svg" | "math") || namespace != "http://www.w3.org/1999/xhtml" {
        let mut pending = vec![id];
        while let Some(node) = pending.pop() {
            if tree.with_node(node, crate::svg_animation::is_animation_element).unwrap_or(false) { return true; }
            pending.extend(tree.children(node));
        }
        return false;
    }
    permanently_volatile_element(namespace, local, static_image)
}

fn permanently_volatile_element(namespace: &str, local: &str, static_image: bool) -> bool {
    namespace == "http://www.w3.org/1999/xhtml" && ((local == "img" && !static_image) || matches!(local, "canvas" | "video" | "audio" | "iframe" | "object" | "embed"
        | "input" | "select" | "textarea" | "meter" | "progress"))
}

fn filter_reach(style: &crate::LayoutStyle, root_font_size: f32, viewport: (f32, f32)) -> f32 {
    let blur = crate::paint::filter_blur_radius(style, root_font_size, viewport);
    let (margin, _) = crate::paint::filter_margin(blur, style.filter_color_ops.as_deref(), |d|
        crate::paint::filter_length(d, style.font_size.unwrap_or(16.0), root_font_size, viewport));
    if margin > 0. { 2. + margin } else { 0. }
}

pub(crate) fn text_ink(
    tree: &DomTree, layout: &mut DomLayout, id: NodeId, translate: (f32, f32), bounds: Rect, paints_children: bool,
) -> Option<Result<Rect, &'static str>> {
    let mut items: Vec<usize> = layout.ifc_items.get(&id).filter(|_| paints_children).copied().into_iter().collect();
    items.extend(layout.run_ifc_items.get(&id).into_iter().flatten().copied());
    // The words of the element's ::before/::after content: shaped per word under the host
    // element, or kept as the generated box's own item range when the pseudo is masked or clipped.
    items.extend(layout.word_ifc_items.get(&id).into_iter().flatten().copied());
    for generated in layout.generated_boxes.iter().filter(|generated| generated.host == id) {
        items.extend(generated.text_start..generated.text_end);
    }
    let mut runs = Vec::new();
    if paints_children {
        for child in crate::dom::rendered_children(tree, id) {
            items.extend(layout.word_ifc_items.get(&child).into_iter().flatten().copied());
            runs.extend(layout.text_runs.get(&child).into_iter().flatten().map(|(rect, _)| *rect));
        }
    }
    if items.is_empty() && runs.is_empty() { return None; }
    let font = layout.styles.get(&id).and_then(|style| style.font_size).unwrap_or(16.0);
    let guard = font.mul_add(4.0, 4.0);
    let mut area: Option<Rect> = None;
    for rect in runs {
        let rect = Rect { x: rect.x + translate.0 - guard, y: rect.y + translate.1 - guard, width: rect.width + 2. * guard, height: rect.height + 2. * guard };
        area = Some(area.map_or(rect, |a| a.union(&rect)));
    }
    for item in items {
        let exact = layout.text_engine.box_and_glyph_bounds(item, translate, bounds);
        let Some(rect) = exact.or_else(|| layout.text_engine.text_ink(item, translate)) else {
            return Some(Err("text the damage model cannot bound"));
        };
        area = Some(area.map_or(rect, |a| a.union(&rect)));
    }
    area.map(Ok)
}

#[allow(clippy::too_many_arguments)]
fn own_ink(tree: &DomTree, layout: &DomLayout, id: NodeId, canvas_background: bool, style: &crate::LayoutStyle, bounds: Rect,
    translate: (f32, f32), region: CaptureRegion, viewport: (f32, f32), root_font_size: f32,
) -> Result<Rect, &'static str> {
    if style.filter_color_ops.as_deref().is_some_and(|ops| ops.iter().any(|op| matches!(op, crate::FilterOperation::Url(_)))) {
        return Err(SVG_FILTER_REFERENCE_INK);
    }
    if style.border_image.is_some() || style.border_shape.is_some() { return Err("border image or shape"); }
    let mut ink = crate::paint::non_text_ink_bounds(&bounds, style);
    // The root or body background is painted over the whole canvas, positioned against the root box.
    if canvas_background {
        ink = ink.union(&Rect { x: 0., y: 0., width: region.width, height: region.height });
    }
    for (index, generated) in layout.generated_boxes.iter().enumerate().filter(|(_, generated)| generated.host == id) {
        if layout.generated_transforms.by_index.get(&index).is_some_and(|t| !t.local.planar_affine().is_some_and(|m| m.is_identity())) {
            return Err("transformed generated box");
        }
        let rect = Rect { x: generated.rect.x + translate.0, y: generated.rect.y + translate.1, ..generated.rect };
        let pseudo = match generated.kind {
            crate::dom::GeneratedBoxKind::Before => style.before_pseudo.as_deref(),
            crate::dom::GeneratedBoxKind::After => style.after_pseudo.as_deref(),
        };
        ink = ink.union(&pseudo.map_or(rect, |pseudo| crate::paint::non_text_ink_bounds(&rect, pseudo)));
    }
    for pseudo in [style.before_pseudo.as_deref(), style.after_pseudo.as_deref()].into_iter().flatten()
        .filter(|pseudo| pseudo.position == Some(taffy::Position::Absolute)) {
        let containing_block = crate::paint::positioned_pseudo_containing_block(tree, layout, id,
            |node| layout.translates.get(&node).copied().unwrap_or_default(), bounds);
        let text = pseudo.before_content.as_deref().is_some_and(|content| !content.is_empty());
        match crate::paint::positioned_pseudo_box(pseudo, &containing_block, &bounds, viewport, root_font_size, None) {
            Some(rect) => {
                // Its text is shaped only when it is painted, so no exact glyph measurement exists:
                // the painter's text margin, extended by the text's shadows as element text is.
                let (guard, [left, up, right, down]) = if text {
                    (pseudo.font_size.unwrap_or(16.0).mul_add(4.0, 4.0), text_shadow_extents(pseudo))
                } else { (0., [0.; 4]) };
                let rect = crate::paint::non_text_ink_bounds(&rect, pseudo);
                ink = ink.union(&Rect { x: rect.x - guard + left, y: rect.y - guard + up,
                    width: rect.width + 2. * guard + right - left, height: rect.height + 2. * guard + down - up });
            }
            None if text => return Err("positioned pseudo-element sized by its text"),
            None => {}
        }
    }
    let reach = filter_reach(style, root_font_size, viewport);
    Ok(Rect { x: ink.x - reach, y: ink.y - reach, width: ink.width + 2. * reach, height: ink.height + 2. * reach })
}

// Whether the element can paint onto the captured surface in this frame.
fn shows_ink(map: &HashMap<NodeId, Placement>, id: NodeId, device_rect: &impl Fn(Rect) -> Option<DamageRect>) -> bool {
    let Some(placement) = map.get(&id) else { return false };
    let Some(owner) = placement.svg_owner.map_or(Some(placement), |owner| map.get(&owner)) else { return false };
    let layer = owner.transformed_layer.map_or(owner, |root| &map[&root]);
    placement.opacity != 0. && layer.subtree.map_or(true, |area| device_rect(outset(area, layer.reach)).is_some())
}

/// How far a style's text shadows reach past its glyphs, as [left, up, right, down]
/// offsets (left and up at most zero), with the blur reach element text uses.
fn text_shadow_extents(style: &crate::LayoutStyle) -> [f32; 4] {
    let px = |dimension: crate::Dimension| match dimension { crate::Dimension::Px(v) if v.is_finite() => v, _ => 0. };
    let mut extents = [0f32; 4];
    for shadow in style.text_shadow.iter().flat_map(|shadows| shadows.iter()) {
        let blur = px(shadow.blur).max(0.) * 1.5;
        let (x, y) = (px(shadow.offset_x), px(shadow.offset_y));
        extents = [extents[0].min(x - blur), extents[1].min(y - blur), extents[2].max(x + blur), extents[3].max(y + blur)];
    }
    extents
}

/// The text of the nearest ancestor reached through inline boxes that has text: the
/// glyphs an inline element paints are measured there. `None` when `id` is not inline.
fn inline_owner_text(map: &HashMap<NodeId, Placement>, mut id: NodeId) -> Option<Result<Rect, &'static str>> {
    while let Some(parent) = map.get(&id).filter(|p| p.inline).and_then(|p| p.parent) {
        if let Some(owner) = map.get(&parent).filter(|p| p.text.is_some()) {
            return Some(if owner.transformed_layer.is_some() { Err("inline text inside a transformed layer") } else { owner.text.unwrap() });
        }
        id = parent;
    }
    None
}

fn outset(rect: Rect, by: f32) -> Rect {
    Rect { x: rect.x - by, y: rect.y - by, width: rect.width + 2. * by, height: rect.height + 2. * by }
}

fn screen_rect(rect: Rect, scale: f32, [width, height]: [u32; 2]) -> Option<DamageRect> {
    DamageRect::from_ltrb(
        ((rect.x * scale).floor() as i32).saturating_sub(2).max(0),
        ((rect.y * scale).floor() as i32).saturating_sub(2).max(0),
        (((rect.x + rect.width) * scale).ceil() as i32).saturating_add(2).min(width as i32),
        (((rect.y + rect.height) * scale).ceil() as i32).saturating_add(2).min(height as i32),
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
