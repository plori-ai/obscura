use std::cmp::Ordering;
use super::{DomTree, NodeId, ResolvedScrollState};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Plane { Element(NodeId), Generated(usize) }

pub(super) fn with_generated(nodes: &[NodeId], tree: &DomTree, layout: &crate::DomLayout) -> Vec<(NodeId, Option<usize>)> {
    let boxes = &layout.generated_transforms.by_host;
    if boxes.is_empty() { return Vec::new(); }
    let mut ends = std::collections::HashMap::<NodeId, usize>::new();
    let mut after = std::collections::HashMap::<usize, Vec<(NodeId,Option<usize>)>>::new();
    for (position,&id) in nodes.iter().enumerate().rev() {
        let end = ends.get(&id).copied().unwrap_or(position);
        if let Some(parent) = crate::dom::rendered_parent(tree,id) {
            ends.entry(parent).and_modify(|last| *last = (*last).max(end)).or_insert(end);
        }
        if let Some(index) = boxes.get(&id).and_then(|pair| pair[1]) {
            after.entry(end).or_default().push((id,Some(index)));
        }
    }
    let mut subjects = Vec::with_capacity(nodes.len() + layout.generated_transforms.by_index.len());
    for (position,&id) in nodes.iter().enumerate() {
        subjects.push((id,None));
        if let Some(index) = boxes.get(&id).and_then(|pair| pair[0]) { subjects.push((id,Some(index))); }
        if let Some(entries) = after.remove(&position) { subjects.extend(entries); }
    }
    subjects
}

pub(super) struct Hit {
    pub node: NodeId,
    pub contexts: Vec<(i32, usize)>,
    pub positioned: Option<usize>,
    pub depth: usize,
    pub order: usize,
    pub planes: Vec<(NodeId, Plane)>,
    pub generated: bool,
}

pub(super) fn planes(nodes: impl Iterator<Item=NodeId>, layout: &crate::DomLayout) -> Vec<(NodeId, Plane)> {
    let mut planes = Vec::new();
    let mut parent_preserves = false;
    for node in nodes {
        let Some(style) = layout.styles.get(&node) else { continue };
        if style.display_contents { continue; }
        let preserves = style.used_preserve_3d();
        if parent_preserves && layout.local_transforms.get(&node).is_some_and(|m| m.moves_out_of_plane()) {
            if let Some((_, plane)) = planes.last_mut() { *plane = Plane::Element(node); }
        } else if preserves && !parent_preserves {
            planes.push((node, Plane::Element(node)));
        }
        parent_preserves = preserves;
    }
    planes
}

impl Hit {
    pub(super) fn compare(&self, other: &Self, tree: &DomTree, layout: &crate::DomLayout,
        scroll: &ResolvedScrollState, x: f32, y: f32) -> Ordering {
        for (&(scene, plane), &(other_scene, other_plane)) in self.planes.iter().zip(&other.planes) {
            if scene != other_scene { break; }
            if plane != other_plane {
                let depth = |plane| {
                    let (id, matrix) = match plane {
                        Plane::Element(id) => (id,layout.transforms.get(&id).copied().unwrap_or_default()),
                        Plane::Generated(index) => (layout.generated_boxes[index].host,layout.generated_transforms.by_index[&index].world),
                    };
                    let [a,b,c] = matrix.depth_equation();
                    let (dx,dy) = scroll.movement_for(id);
                    a*(x-dx) + b*(y-dy) + c
                };
                let order = depth(plane).partial_cmp(&depth(other_plane)).unwrap_or(Ordering::Equal);
                if order != Ordering::Equal { return order; }
                break;
            }
        }
        for (left, right) in self.contexts.iter().zip(&other.contexts) {
            let order = left.cmp(right);
            if order != Ordering::Equal { return order; }
        }
        let common = self.contexts.len().min(other.contexts.len());
        let relative = |z: i32, index: usize, positioned: Option<usize>| {
            if z != 0 { return z.cmp(&0); }
            positioned.map_or(Ordering::Greater, |other| index.cmp(&other))
        };
        if let Some(&(z, index)) = self.contexts.get(common) {
            return relative(z, index, other.positioned);
        }
        if let Some(&(z, index)) = other.contexts.get(common) {
            return relative(z, index, self.positioned).reverse();
        }
        if !other.generated && super::hit_ancestors(tree, self.node).contains(&other.node) { return Ordering::Greater; }
        if !self.generated && super::hit_ancestors(tree, other.node).contains(&self.node) { return Ordering::Less; }
        (self.positioned, self.depth, self.order).cmp(&(other.positioned, other.depth, other.order))
    }
}
