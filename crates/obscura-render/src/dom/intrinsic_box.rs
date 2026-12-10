use super::{HashMap, NodeId, TaffyTree};
use crate::{BoxSizing, Dimension, LayoutStyle, style::size_keyword::{self, Keyword}};
use taffy::{AvailableSpace, Size, tree::TraversePartialTree, util::MaybeResolve};

struct Candidate {
    node: taffy::NodeId,
    dom: NodeId,
    depth: usize,
    fill: [f32; 2],
    basis: [f32; 2],
    edges: [f32; 2],
    initial: [f32; 2],
    definite_height: bool,
    ratio_min_axis: Option<usize>,
    grid_item: bool,
}

fn inset(value: Option<Dimension>, basis: f32) -> Option<f32> {
    match value {
        Some(Dimension::Px(n)) => Some(n),
        Some(Dimension::Percent(n)) => Some(n * basis),
        _ => None,
    }
}

fn overflowing_ratio_axis(tree: &TaffyTree<usize>, node: taffy::NodeId, style: &LayoutStyle) -> Option<usize> {
    if style.aspect_ratio.is_none() || style.has_replaced_sizing
        || style.position == Some(taffy::Position::Absolute) || tree.child_count(node) == 0
    { return None; }
    let parent = tree.style(tree.parent(node)?).ok()?;
    if parent.display != taffy::Display::Block { return None; }
    let used = tree.style(node).ok()?;
    let axis = match (used.size.width.is_auto(), used.size.height.is_auto()) {
        (true, false) => 0,
        (false, true) => 1,
        (true, true) if style.display == crate::Display::Block && style.float.is_none() => {
            usize::from(style.writing_mode.unwrap_or_default() == crate::WritingMode::HorizontalTb)
        }
        _ => return None,
    };
    if axis == 0 && (!used.min_size.width.is_auto() || used.intrinsic_size_containment.width || used.overflow.x.is_scroll_container())
        || axis == 1 && (!used.min_size.height.is_auto() || used.intrinsic_size_containment.height || used.overflow.y.is_scroll_container())
    { return None; }
    let outer = tree.layout(node).ok()?;
    let end = if axis == 0 { outer.size.width - outer.border.right - outer.padding.right }
        else { outer.size.height - outer.border.bottom - outer.padding.bottom };
    let overflow = if axis == 0 { outer.content_size.width } else { outer.content_size.height };
    (overflow > end || tree.child_ids(node).any(|child| {
        if tree.style(child).is_ok_and(|s| s.position == taffy::Position::Absolute) { return false; }
        tree.layout(child).is_ok_and(|l| if axis == 0 {
            l.location.x + l.size.width + l.margin.right > end
        } else { l.location.y + l.size.height + l.margin.bottom > end })
    })).then_some(axis)
}

fn candidate(tree: &TaffyTree<usize>, node: taffy::NodeId, dom: NodeId, style: &LayoutStyle, viewport: [f32; 2]) -> Option<Candidate> {
    if style.ignores_used_box_sizes() { return None; }
    let ratio_min_axis = overflowing_ratio_axis(tree, node, style);
    if !style.width_fit_content && style.size_keywords.is_none() && ratio_min_axis.is_none() { return None; }
    let layout = tree.layout(node).ok()?;
    let parent = tree.parent(node);
    let parent_style = parent.and_then(|p| tree.style(p).ok());
    let parent_box = parent.and_then(|p| tree.layout(p).ok());
    let absolute = style.position == Some(taffy::Position::Absolute);
    let basis = parent_box.map_or(viewport, |p| if absolute {
        [p.size.width - p.border.left - p.border.right, p.size.height - p.border.top - p.border.bottom]
    } else { [p.content_box_width(), p.content_box_height()] });
    let margin = [layout.margin.left + layout.margin.right, layout.margin.top + layout.margin.bottom];
    let mut available = basis;
    if absolute {
        for (axis, (start, end)) in [(3, 1), (0, 2)].into_iter().enumerate() {
            let start = inset(style.inset[start], basis[axis]);
            let end = inset(style.inset[end], basis[axis]);
            let static_start = if start.is_none() && end.is_none() && parent_style.is_some_and(|p| p.display == taffy::Display::Block) {
                parent_box.map_or(0., |p| if axis == 0 { p.padding.left } else { p.padding.top })
            } else { 0. };
            available[axis] -= start.unwrap_or(static_start) + end.unwrap_or_default();
        }
    } else if let Some(parent) = parent_style {
        let child = tree.style(node).ok()?;
        if parent.display != taffy::Display::Grid && !style.has_replaced_sizing && child.size.width.is_auto() && (style.width_fit_content || size_keyword::get(style,0) == Some(&Keyword::Stretch)) && (
            parent.display == taffy::Display::Block && style.float.is_none()
            || parent.display == taffy::Display::Flex && matches!(parent.flex_direction, taffy::FlexDirection::Column | taffy::FlexDirection::ColumnReverse)
                && child.align_self.or(parent.align_items).unwrap_or(taffy::AlignItems::NORMAL)
                    .resolve_normal(taffy::AlignItems::STRETCH) == taffy::AlignItems::STRETCH
        ) { available[0] = layout.size.width + margin[0]; }
    }
    let edges = [layout.border.left + layout.border.right + layout.padding.left + layout.padding.right,
        layout.border.top + layout.border.bottom + layout.padding.top + layout.padding.bottom];
    let depth = std::iter::successors(parent, |p| tree.parent(*p)).count();
    Some(Candidate { node, dom, depth, basis, ratio_min_axis, fill: [available[0]-margin[0], available[1]-margin[1]], edges, initial: [layout.size.width, layout.size.height], definite_height: absolute || parent_style.is_none_or(|p| !p.size.height.is_auto()),
        grid_item: !absolute && parent_style.is_some_and(|p| p.display == taffy::Display::Grid) })
}

pub(super) fn resolve(
    tree: &mut TaffyTree<usize>, ids: &HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>,
    viewport: [f32; 2], root_font_size: f32,
    mut measure: impl FnMut(&mut TaffyTree<usize>, taffy::NodeId, Size<AvailableSpace>) -> Option<Size<f32>>,
) -> bool {
    let mut boxes = ids.iter().filter_map(|(&node,&dom)| candidate(tree, node, dom, styles.get(&dom)?, viewport)).collect::<Vec<_>>();
    boxes.sort_unstable_by_key(|c| std::cmp::Reverse(c.depth));
    let mut changed = false;
    for c in boxes {
        let style = &styles[&c.dom];
        let Ok(original) = tree.style(c.node) else { continue };
        let mut resolved = original.clone();
        let initial_block_sizes = [original.size.height, original.min_size.height, original.max_size.height];
        let ratio = style.aspect_ratio.or_else(|| style.replaced_intrinsic.and_then(|v| v.ratio));
        let preferred_width_is_auto = style.width == Dimension::Auto
            && size_keyword::get(style, 0).is_none() && size_keyword::calculation(style, 0).is_none();
        let mut width = c.initial[0];
        for axis in 0..2 {
            let indices = [axis, axis+2, axis+4];
            let auto_minimum = c.ratio_min_axis == Some(axis) && size_keyword::get(style, axis+2).is_none() && size_keyword::calculation(style, axis+2).is_none();
            if !auto_minimum && !indices.iter().any(|&i| size_keyword::get(style,i).is_some() || size_keyword::calculation(style,i).is_some()) { continue; }
            let edge = if style.box_sizing == BoxSizing::ContentBox { c.edges[axis] } else { 0. };
            let mut min = 0.;
            let mut max = 0.;
            let other_size = if axis == 0 { style.height } else { style.width };
            let transferred = ratio.filter(|_| style.has_replaced_sizing && other_size != Dimension::Auto).map(|r| {
                let other = c.initial[1-axis] - c.edges[1-axis];
                (if axis == 0 { other*r } else { other/r }) + c.edges[axis]
            });
            if let Some(size) = transferred {
                min = size;
                max = size;
            } else if axis == 1 && style.has_replaced_sizing && ratio.is_some() {
                let mut natural = resolved.clone();
                if preferred_width_is_auto {
                    natural.size.width = taffy::Dimension::auto();
                }
                if let Dimension::Percent(value) = style.max_width {
                    natural.max_size.width = taffy::Dimension::length(value * c.basis[0]);
                }
                if let Dimension::Percent(value) = style.min_width {
                    natural.min_size.width = taffy::Dimension::length(value * c.basis[0]);
                }
                natural.size.height = taffy::Dimension::auto();
                natural.min_size.height = taffy::Dimension::auto();
                natural.max_size.height = taffy::Dimension::auto();
                if tree.set_style(c.node, natural).is_err() { continue; }
                min = measure(tree, c.node, Size {
                    width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent,
                }).map_or(c.initial[1], |size| size.height);
                max = min;
            } else if axis == 1 && style.has_replaced_sizing && indices.iter().skip(1).all(|&i| size_keyword::get(style,i).is_none()) {
                min = c.initial[1];
                max = min;
            } else if auto_minimum || indices.iter().any(|&i| size_keyword::get(style,i).is_some_and(|v| *v != Keyword::Stretch) || size_keyword::calculation(style,i).is_some()) {
                let mut natural = resolved.clone();
                if auto_minimum { natural.aspect_ratio = None; }
                if axis == 0 {
                    natural.size.width = taffy::Dimension::auto();
                    natural.min_size.width = taffy::Dimension::auto();
                    natural.max_size.width = taffy::Dimension::auto();
                } else {
                    let inline_edges = if style.box_sizing == BoxSizing::ContentBox { c.edges[0] } else { 0. };
                    natural.size.width = taffy::Dimension::length((width - inline_edges).max(0.));
                    natural.size.height = taffy::Dimension::auto();
                    natural.min_size.height = taffy::Dimension::auto();
                    natural.max_size.height = taffy::Dimension::auto();
                }
                if tree.set_style(c.node,natural).is_err() { continue; }
                if axis == 0 {
                    min = measure(tree,c.node,Size { width: AvailableSpace::MinContent, height: AvailableSpace::MaxContent }).map_or(0.,|s| s.width);
                    max = if auto_minimum && style.size_keywords.is_none() { min } else {
                        measure(tree,c.node,Size { width: AvailableSpace::MaxContent, height: AvailableSpace::MaxContent }).map_or(min,|s| s.width)
                    };
                } else {
                    max = measure(tree,c.node,Size { width: AvailableSpace::Definite(width), height: AvailableSpace::MaxContent }).map_or(0.,|s| s.height);
                    min = max;
                }
            }
            for i in indices {
                if c.grid_item && matches!(size_keyword::get(style,i), Some(Keyword::Stretch | Keyword::FitContent)) { continue; }
                let outer = if let Some(keyword) = size_keyword::get(style,i) {
                    if axis == 1 && keyword == &Keyword::Stretch && !c.definite_height { continue; }
                    keyword.outer_size(min,max,c.fill[axis])
                } else if let Some(expr) = size_keyword::calculation(style, i) {
                    let property = ["width","height","min-width","min-height","max-width","max-height"][i];
                    let measured = |basis: &str| {
                        let outer = match basis {
                            "auto" if i < 2 => {
                                ratio.filter(|_| matches!(other_size, Dimension::Px(_) | Dimension::Percent(_)))
                                    .map_or(c.initial[axis], |r| {
                                        let other = c.initial[1-axis] - c.edges[1-axis];
                                        (if axis == 0 { other*r } else { other/r }) + c.edges[axis]
                                    })
                            }
                            "auto" => min,
                            _ => Keyword::parse(basis)?.outer_size(min, max, c.fill[axis]),
                        };
                        Some((outer - edge).max(0.))
                    };
                    let length = |value: &str| crate::style::resolve_contextual_length(value,
                        style.font_size.unwrap_or(16.), root_font_size, viewport[0]/100., viewport[1]/100., c.basis[axis]);
                    let Some(size) = crate::style::resolve_intrinsic_size(property, expr, measured, length) else { continue; };
                    size + edge
                } else if auto_minimum && i == axis+2 {
                    let cap = if axis == 0 { style.max_width } else { style.max_height };
                    let capped = inset(Some(cap), c.basis[axis]).map_or(min, |limit| min.min(limit + edge));
                    if capped <= c.initial[axis] { continue; }
                    capped
                } else { continue; };
                let outer = outer.max(c.edges[axis]);
                let dimension = taffy::Dimension::length((outer-edge).max(0.));
                let dest = match i/2 { 0 => &mut resolved.size, 1 => &mut resolved.min_size, _ => &mut resolved.max_size };
                if axis == 0 {
                    dest.width = dimension;
                    width = match i/2 { 0 => outer, 1 => width.max(outer), _ => width.min(outer) };
                } else { dest.height = dimension; }
            }
        }
        if style.has_replaced_sizing && ratio.is_some() && preferred_width_is_auto
            && [resolved.size.height, resolved.min_size.height, resolved.max_size.height] != initial_block_sizes
        {
            if let Some(height) = resolved.size.height.into_option() {
                let bound = |value: taffy::Dimension| value.maybe_resolve(
                    c.definite_height.then_some(c.basis[1]), crate::style::resolve_grid_calc);
                let height = bound(resolved.max_size.height).map_or(height, |max| height.min(max));
                let height = bound(resolved.min_size.height).map_or(height, |min| height.max(min));
                resolved.size.height = taffy::Dimension::length(height);
                resolved.size.width = taffy::Dimension::auto();
                resolved.aspect_ratio = ratio;
                if let Dimension::Percent(value) = style.max_width {
                    resolved.max_size.width = taffy::Dimension::percent(value);
                }
            }
        }
        changed |= tree.set_style(c.node,resolved).is_ok();
    }
    changed
}
