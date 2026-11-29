use super::{taffy_global_origin, HashMap, TaffyTree};
use crate::{LayoutStyle, Rect};
use obscura_dom::tree::NodeId;
use taffy::{Direction, Position, Style};

type BoxId = taffy::NodeId;

pub(super) struct InlineContainingBlock {
    first: BoxId,
    last: BoxId,
    anchor: Option<BoxId>,
    font_height: f32,
}

impl InlineContainingBlock {
    pub(super) fn record(
        fragments: &mut HashMap<NodeId, Self>, owner: NodeId, node: BoxId, font_height: impl FnOnce() -> f32,
    ) {
        fragments.entry(owner).and_modify(|item| item.last = node)
            .or_insert_with(|| Self { first: node, last: node, anchor: None, font_height: font_height() });
    }

    pub(super) fn target(&mut self, tree: &mut TaffyTree<usize>, style: &LayoutStyle) -> Option<BoxId> {
        if let Some(anchor) = self.anchor { return Some(anchor); }
        let anchor = tree.new_leaf(Style {
            display: taffy::Display::Block,
            position: Position::Absolute,
            direction: style.direction.unwrap_or(Direction::Ltr),
            inset: taffy::Rect { left: taffy::LengthPercentageAuto::length(0.), top: taffy::LengthPercentageAuto::length(0.),
                right: taffy::LengthPercentageAuto::auto(), bottom: taffy::LengthPercentageAuto::auto() },
            size: taffy::Size { width: taffy::Dimension::length(0.), height: taffy::Dimension::length(0.) },
            ..Style::default()
        }).ok()?;
        if tree.add_child(self.first, anchor).is_err() {
            let _ = tree.remove(anchor);
            return None;
        }
        self.anchor = Some(anchor);
        Some(anchor)
    }

    pub(super) fn resolve(
        &self, tree: &mut TaffyTree<usize>, style: &LayoutStyle, offsets: &mut HashMap<BoxId, (f32, f32)>,
    ) -> Option<()> {
        let anchor = self.anchor?;
        let fragment = |node| {
            let layout = tree.layout(node).ok()?;
            let (x, y) = taffy_global_origin(tree, node, offsets)?;
            let visual = visual_fragment(Rect { x, y, width: layout.size.width, height: layout.size.height }, style, self.font_height);
            Some((visual.x + layout.border.left, visual.y + style.border.top,
                visual.x + visual.width - layout.border.right, visual.y + visual.height - style.border.bottom))
        };
        let first = fragment(self.first)?;
        let last = fragment(self.last)?;
        let reverse = style.writing_mode.unwrap_or_default().reversed_axes(style.direction == Some(Direction::Rtl));
        let axis = |start: f32, end: f32, reverse: bool| if reverse {
            (end.min(start), (start - end).max(0.))
        } else { (start, (end - start).max(0.)) };
        let (x, width) = if reverse.0 { axis(first.2, last.0, true) } else { axis(first.0, last.2, false) };
        let (y, height) = if reverse.1 { axis(first.3, last.1, true) } else { axis(first.1, last.3, false) };
        let origin = taffy_global_origin(tree, self.first, offsets)?;
        let old = taffy_global_origin(tree, anchor, offsets)?;
        let parent = tree.layout(self.first).ok()?;
        let mut anchor_style = tree.style(anchor).ok()?.clone();
        anchor_style.inset.left = taffy::LengthPercentageAuto::length(x - origin.0 - parent.border.left);
        anchor_style.inset.top = taffy::LengthPercentageAuto::length(y - origin.1 - parent.border.top);
        anchor_style.size = taffy::Size { width: taffy::Dimension::length(width), height: taffy::Dimension::length(height) };
        tree.set_style(anchor, anchor_style).ok()?;
        offsets.insert(anchor, (x - old.0, y - old.1));
        Some(())
    }

    pub(super) fn has_anchor(&self) -> bool { self.anchor.is_some() }
}

pub(super) fn visual_fragment(flow: Rect, style: &LayoutStyle, font_height: f32) -> Rect {
    Rect { x: flow.x, y: flow.y + (flow.height - font_height) / 2. - style.padding.top - style.border.top,
        width: flow.width, height: font_height + style.padding.top + style.padding.bottom + style.border.top + style.border.bottom }
}
