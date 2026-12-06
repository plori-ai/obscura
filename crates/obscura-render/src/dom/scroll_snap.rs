use super::{DomLayout, NodeId, Rect, ScrollContainer, ScrollId, ScrollTree};
use crate::{LayoutStyle, WritingMode, style::{longhands, scroll_snap}};
use std::collections::HashMap;

#[derive(Debug, Clone)]
struct Area {
    start: [f32; 2],
    end: [f32; 2],
    aligned: [Option<f32>; 2],
}

#[derive(Debug, Clone)]
pub(super) struct Port {
    origin: [f32; 2],
    size: [f32; 2],
    axes: [bool; 2],
    reverse: [bool; 2],
    vertical: bool,
    mandatory: bool,
    areas: Vec<Area>,
}

fn flow(style: &LayoutStyle) -> (bool, [bool; 2]) {
    let mode = style.writing_mode.unwrap_or_default();
    let (x, y) = mode.reversed_axes(style.direction == Some(taffy::Direction::Rtl));
    (mode != WritingMode::HorizontalTb, [x, y])
}

impl Port {
    fn new(style: &LayoutStyle, container: &ScrollContainer, mut origin: [f32; 2], root_font: f32, viewport: (f32, f32)) -> Option<Self> {
        let rule = style.longhands.as_ref()?.get("scroll-snap-type")?;
        let (axis, strictness) = rule.split_once(' ').unwrap_or((rule, ""));
        let (vertical, reverse) = flow(style);
        let axes = match axis {
            "x" => [true, false], "y" => [false, true], "both" => [true, true],
            "inline" => [!vertical, vertical], "block" => [vertical, !vertical], _ => return None,
        };
        let size = [container.client_size.0, container.client_size.1];
        let [top, right, bottom, left] = scroll_snap::used_edges(style, scroll_snap::PADDINGS, size, root_font, viewport);
        origin[0] += left;
        origin[1] += top;
        let size = [(size[0] - left - right).max(0.), (size[1] - top - bottom).max(0.)];
        Some(Self { origin, size, axes, vertical, reverse, mandatory: strictness == "mandatory", areas: Vec::new() })
    }

    fn add(&mut self, rect: Rect, style: &LayoutStyle, viewport: (f32, f32), root_font: f32) {
        let alignment = longhands::raw(style, "scroll-snap-align");
        if alignment == "none" { return; }
        let (block, inline) = alignment.split_once(' ').unwrap_or((alignment, alignment));
        let margins = scroll_snap::used_edges(style, scroll_snap::MARGINS, [rect.width, rect.height], root_font, viewport);
        let start = [rect.x - margins[3] - self.origin[0], rect.y - margins[0] - self.origin[1]];
        let end = [rect.x + rect.width + margins[1] - self.origin[0], rect.y + rect.height + margins[2] - self.origin[1]];
        let aligned = std::array::from_fn(|axis| {
            if !self.axes[axis] { return None; }
            let (vertical, reverse) = if end[axis] - start[axis] > self.size[axis] { flow(style) } else { (self.vertical, self.reverse) };
            let align = if axis == usize::from(vertical) { inline } else { block };
            let near = start[axis];
            let far = end[axis] - self.size[axis];
            match align {
                "start" => Some(if reverse[axis] { far } else { near }),
                "end" => Some(if reverse[axis] { near } else { far }),
                "center" => Some((near + far) * 0.5),
                _ => None,
            }
        });
        self.areas.push(Area { start, end, aligned });
    }

    fn destination(&self, requested: (f32, f32), max: (f32, f32)) -> (f32, f32) {
        let point = [requested.0, requested.1];
        let limits = [max.0, max.1];
        let mut chosen = point;
        for axis in 0..2 {
            let other = 1 - axis;
            // Blink's proximity range is one third of the snapport on the snapped axis.
            let mut best = if self.mandatory { f32::INFINITY } else { self.size[axis] / 3. };
            for area in &self.areas {
                let Some(aligned) = area.aligned[axis] else { continue };
                if area.end[other] < point[other] || area.start[other] > point[other] + self.size[other] { continue; }
                let proposed = if area.start[axis] <= point[axis] && point[axis] + self.size[axis] <= area.end[axis] {
                    point[axis]
                } else { aligned };
                let target = crate::clamp_scroll_axis(proposed, limits[axis]);
                let distance = (target - point[axis]).abs();
                if distance < best { best = distance; chosen[axis] = target; }
            }
        }
        (chosen[0], chosen[1])
    }
}

pub(super) fn collect(
    laid: &DomLayout, root: Option<NodeId>, nodes: &[NodeId], owners: &[Option<ScrollId>],
    containers: &[ScrollContainer], viewport: (f32, f32),
) -> HashMap<ScrollId, Port> {
    let mut ports = HashMap::new();
    let root_font = root.and_then(|id| laid.styles.get(&id)?.font_size).unwrap_or(16.);
    for (i, container) in containers.iter().enumerate() {
        let Some(style) = container.node.or(root).and_then(|id| laid.styles.get(&id)) else { continue };
        let origin = container.node.and_then(|id| laid.rects.get(&id)).map_or([0., 0.], |rect| [
            rect.x + style.border.left + container.physical_origin.0,
            rect.y + style.border.top + container.physical_origin.1,
        ]);
        if let Some(port) = Port::new(style, container, origin, root_font, viewport) { ports.insert(ScrollId(i as u32), port); }
    }
    if ports.is_empty() { return ports; }
    for &id in nodes {
        let Some(port) = owners[id.index()].and_then(|owner| ports.get_mut(&owner)) else { continue };
        let Some(style) = laid.styles.get(&id) else { continue };
        if style.display_contents || Some(id) == root { continue; }
        if let Some(&rect) = laid.rects.get(&id) {
            let visual = laid.transforms.get(&id).map_or(rect, |t| t.map_rect(rect));
            port.add(visual, style, viewport, root_font);
        }
    }
    ports
}

impl ScrollTree {
    pub(crate) fn destination(&self, id: ScrollId, requested: (f32, f32)) -> (f32, f32) {
        let max = self.containers[id.index()].max_offset;
        let clamped = (crate::clamp_scroll_axis(requested.0, max.0), crate::clamp_scroll_axis(requested.1, max.1));
        self.snap_ports.get(&id).map_or(clamped, |port| port.destination(clamped, max))
    }
}
