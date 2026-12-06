//! Block layout of a block container in a vertical writing mode whose in-flow children are all block-level.
//!
//! CSS Writing Modes 4 section 2: in `vertical-rl` and `vertical-lr` the block axis is horizontal, so block-level
//! children stack from right to left (`vertical-rl`) or from left to right (`vertical-lr`), and each child's inline
//! size is its physical height. Adjoining block-axis margins of siblings collapse (CSS 2.1 section 8.3.1).
use super::{generate_item_list, perform_absolute_layout_on_absolute_children};
use crate::geometry::{Line, Point, Rect, Size};
use crate::style::{AlignItemsKeyword, AvailableSpace, BoxGenerationMode, BoxSizing, CoreStyle, Direction, Position};
use crate::style_helpers::TaffyMaxContent;
use crate::tree::{Layout, LayoutInput, LayoutOutput, RunMode, SizingMode};
use crate::tree::{LayoutBlockContainer, LayoutPartialTreeExt, NodeId};
use crate::util::{MaybeMath, MaybeResolve, ResolveOrZero};

/// `direction` is the block direction: `Rtl` stacks children from the right edge.
pub(super) fn compute_vertical_block_layout(
    tree: &mut impl LayoutBlockContainer,
    node_id: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    let LayoutInput { known_dimensions, parent_size, available_space, run_mode, sizing_mode, .. } = inputs;
    let style = tree.get_block_container_style(node_id);
    let direction = style.direction();
    let bottom_to_top = style.vertical_axis_reversed();
    let padding = style.padding().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let border = style.border().resolve_or_zero(parent_size.width, |val, basis| tree.calc(val, basis));
    let inset = padding + border;
    let inset_sum = inset.sum_axes();
    let box_sizing_adjustment = if style.box_sizing() == BoxSizing::ContentBox { inset_sum } else { Size::ZERO };
    let [size, min_size, max_size] = super::super::resolve_preferred_sizes(
        &style, parent_size, box_sizing_adjustment, box_sizing_adjustment, |val, basis| tree.calc(val, basis),
    );
    drop(style);
    let styled = if sizing_mode == SizingMode::InherentSize { size.maybe_clamp(min_size, max_size) } else { Size::NONE };
    let known = known_dimensions.or(styled);
    let inner_known = known.maybe_sub(inset_sum);
    let mut items = generate_item_list(tree, node_id, inner_known);
    // An auto inline size is fit-content: the children's largest max-content inline size within the available space.
    let inner_height = inner_known.height.or_else(|| {
        let natural = items.iter().filter(|item| item.position != Position::Absolute).map(|item| {
            let margin = item.margin.map(|margin| margin.maybe_resolve(None, |val, basis| tree.calc(val, basis)).unwrap_or(0.0));
            tree.measure_child_size(
                item.node_id, item.size, inner_known, Size::MAX_CONTENT,
                SizingMode::InherentSize, crate::AbsoluteAxis::Vertical, Line::FALSE,
            ) + margin.top + margin.bottom
        }).fold(0.0f32, f32::max);
        let available = available_space.height.into_option().map(|height| height - inset_sum.height);
        Some(available.map_or(natural, |available| natural.min(available)))
    });

    let mut cursor = 0.0f32;
    let mut pending_end_margin: Option<f32> = None;
    let mut max_inline = 0.0f32;
    let mut placed: Vec<(usize, f32, f32, Size<f32>, Rect<f32>)> = Vec::new();
    for (index, item) in items.iter_mut().enumerate() {
        let margin = item.margin.map(|margin| {
            margin.maybe_resolve(inner_height, |val, basis| tree.calc(val, basis)).unwrap_or(0.0)
        });
        let (start_margin, end_margin) =
            if direction == Direction::Rtl { (margin.right, margin.left) } else { (margin.left, margin.right) };
        let collapsed = match pending_end_margin {
            Some(previous) => collapse(previous, start_margin),
            None => start_margin,
        };
        if item.position == Position::Absolute {
            item.static_position = Point { x: cursor + pending_end_margin.unwrap_or(0.0), y: 0.0 };
            continue;
        }
        let stretched = inner_height.map(|height| (height - margin.top - margin.bottom).max(0.0));
        let self_aligned = !matches!(item.justify_self, AlignItemsKeyword::Normal | AlignItemsKeyword::Stretch);
        let height = item.size.height.or(if item.orthogonal || self_aligned { None } else { stretched });
        let child_known = Size { width: item.size.width, height }.maybe_clamp(item.min_size, item.max_size);
        // An orthogonal child's inline size fits the container's block size, or the space offered to the container
        // when that is indefinite (CSS Writing Modes 4 section 7.3).
        let block_space = inner_known.width.map(AvailableSpace::Definite)
            .unwrap_or(available_space.width.maybe_sub(inset_sum.width));
        let mut child_known = child_known;
        if let (true, None, AvailableSpace::Definite(space)) = (item.orthogonal, child_known.width, block_space) {
            let mut measure = |width| tree.measure_child_size(
                item.node_id, child_known, inner_known, Size { width, height: AvailableSpace::MaxContent },
                SizingMode::InherentSize, crate::AbsoluteAxis::Horizontal, Line::FALSE,
            );
            let maximum = measure(AvailableSpace::MaxContent);
            let fit = if maximum <= space { maximum } else { measure(AvailableSpace::MinContent).max(space) };
            child_known.width = Some(fit).maybe_clamp(item.min_size.width, item.max_size.width);
        }
        let output = tree.perform_child_layout(
            item.node_id,
            child_known,
            inner_known,
            Size {
                width: if item.orthogonal { block_space } else { AvailableSpace::MaxContent },
                height: stretched.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite),
            },
            SizingMode::InherentSize,
            Line::FALSE,
        );
        let child_size = output.size;
        cursor += collapsed;
        placed.push((index, cursor, margin.top, child_size, margin));
        cursor += child_size.width;
        pending_end_margin = Some(end_margin);
        max_inline = max_inline.max(child_size.height + margin.top + margin.bottom);
    }
    let content_block = cursor + pending_end_margin.unwrap_or(0.0);

    let outer = Size {
        width: known.width.unwrap_or((content_block + inset_sum.width).maybe_clamp(min_size.width, max_size.width)),
        height: known.height.unwrap_or((max_inline + inset_sum.height).maybe_clamp(min_size.height, max_size.height)),
    }
    .f32_max(inset_sum);
    if run_mode == RunMode::ComputeSize {
        return LayoutOutput::from_outer_size(outer);
    }

    let inner_right = outer.width - inset.right;
    let inner_bottom = outer.height - inset.bottom;
    for (index, offset, margin_top, child_size, margin) in placed {
        let item = &items[index];
        let x = if direction == Direction::Rtl { inner_right - offset - child_size.width } else { inset.left + offset };
        let y = if bottom_to_top { inner_bottom - margin.bottom - child_size.height } else { inset.top + margin_top };
        // justify-self along the inline axis (CSS Box Alignment 3 section 6.1); `safe` keeps an overflowing box at the start.
        let auto_margins = item.margin.top.is_auto() || item.margin.bottom.is_auto();
        let free = inner_height.map_or(0.0, |height| height - margin.top - margin.bottom - child_size.height);
        let free = if item.justify_safe { free.max(0.0) } else { free };
        let shift_inline = if auto_margins { 0.0 } else {
            match item.justify_self {
                AlignItemsKeyword::End | AlignItemsKeyword::FlexEnd | AlignItemsKeyword::LastBaseline => free,
                AlignItemsKeyword::Center => free / 2.0,
                _ => 0.0,
            }
        };
        let y = if bottom_to_top { y - shift_inline } else { y + shift_inline };
        let relative = item.inset.zip_size(inner_known, |inset, basis| inset.maybe_resolve(basis, |val, basis| tree.calc(val, basis)));
        let shift = Point {
            x: relative.left.or(relative.right.map(|right| -right)).unwrap_or(0.0),
            y: relative.top.or(relative.bottom.map(|bottom| -bottom)).unwrap_or(0.0),
        };
        tree.set_unrounded_layout(
            item.node_id,
            &Layout {
                order: item.order,
                size: child_size,
                #[cfg(feature = "content_size")]
                content_size: child_size,
                scrollbar_size: Size::ZERO,
                location: Point { x: x + shift.x, y: y + shift.y },
                padding: item.padding,
                border: item.border,
                margin,
            },
        );
    }

    for item in items.iter_mut().filter(|item| item.position == Position::Absolute) {
        let offset = item.static_position.x;
        item.static_position = Point {
            x: if direction == Direction::Rtl { inner_right - offset } else { inset.left + offset },
            y: if bottom_to_top { inner_bottom } else { inset.top },
        };
    }
    let area_offset = Point { x: border.left, y: border.top };
    perform_absolute_layout_on_absolute_children(tree, &items, outer - border.sum_axes(), area_offset, direction, bottom_to_top);

    for order in 0..tree.child_count(node_id) {
        let child = tree.get_child_id(node_id, order);
        if tree.get_block_child_style(child).box_generation_mode() == BoxGenerationMode::None {
            tree.set_unrounded_layout(child, &Layout::with_order(order as u32));
            tree.perform_child_layout(child, Size::NONE, Size::NONE, Size::MAX_CONTENT, SizingMode::InherentSize, Line::FALSE);
        }
    }

    LayoutOutput::from_sizes(outer, Size { width: content_block + inset_sum.width, height: max_inline + inset_sum.height })
}

/// Collapse two adjoining margins: the largest positive plus the most negative (CSS 2.1 section 8.3.1).
fn collapse(a: f32, b: f32) -> f32 {
    a.max(0.0).max(b.max(0.0)) + a.min(0.0).min(b.min(0.0))
}
