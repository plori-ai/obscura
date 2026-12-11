use super::*;
use crate::LayoutStyle;
use crate::style::longhands;

struct BoxLayer {
    node: taffy::NodeId,
    owner: NodeId,
    before: f32,
    after: f32,
    clone_edges: bool,
}

impl BoxLayer {
    fn edges(&self, first: bool, last: bool) -> f32 {
        let before = if first || self.clone_edges { self.before } else { 0. };
        let after = if last || self.clone_edges { self.after } else { 0. };
        before + after
    }

    fn fragment(
        &self, tree: &mut TaffyTree<usize>, height: f32, child: Option<taffy::NodeId>,
        first: bool, last: bool,
    ) -> Option<taffy::NodeId> {
        let mut piece = tree.style(self.node).ok()?.clone();
        let edges = self.edges(first, last);
        let used = if piece.box_sizing == taffy::BoxSizing::ContentBox { height - edges } else { height };
        if !first && !self.clone_edges {
            piece.border.top = taffy::LengthPercentage::length(0.);
            piece.padding.top = taffy::LengthPercentage::length(0.);
        }
        if !last && !self.clone_edges {
            piece.border.bottom = taffy::LengthPercentage::length(0.);
            piece.padding.bottom = taffy::LengthPercentage::length(0.);
        }
        piece.size.height = taffy::Dimension::length(used.max(0.));
        match child {
            Some(child) => tree.new_with_children(piece, &[child]).ok(),
            None => tree.new_leaf(piece).ok(),
        }
    }
}

struct Block {
    breaks_before: bool,
    breaks_after: bool,
    leaf: BoxLayer,
    wrappers: Vec<BoxLayer>,
    height: f32,
    before: f32,
    after: f32,
    repeat_before: f32,
    repeat_after: f32,
}

fn describe(
    tree: &TaffyTree<usize>, mut node: taffy::NodeId,
    owners: &HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>,
) -> Option<Block> {
    let mut wrappers: Vec<BoxLayer> = Vec::new();
    let mut breaks_before = false;
    let mut breaks_after = false;
    loop {
        let owner = *owners.get(&node)?;
        let style = styles.get(&owner)?;
        if style.break_inside_avoid || style.is_replaced_box || style.has_replaced_sizing || style.overflow_scroll_container
            || style.containment & crate::CONTAIN_SIZE != 0 || tree.get_node_context(node).is_some()
            || style.margin != crate::Edges::default() || style.padding_percent.iter().any(Option::is_some)
            || style.float.is_some() || style.position == Some(taffy::Position::Absolute)
            || style.min_height != crate::Dimension::Auto || style.max_height != crate::Dimension::Auto {
            return None;
        }
        breaks_before |= forced_column_break(style, "break-before");
        breaks_after |= forced_column_break(style, "break-after");
        let layer = BoxLayer {
            node, owner, before: style.padding.top + style.border.top,
            after: style.padding.bottom + style.border.bottom, clone_edges: style.clones_box_decoration(),
        };
        match (style.height, tree.child_count(node)) {
            (crate::Dimension::Px(height), 0) => {
                let mut block = Block { leaf: layer, wrappers, height, breaks_before, breaks_after, before: 0., after: 0.,
                    repeat_before: 0., repeat_after: 0. };
                if style.box_sizing == crate::BoxSizing::BorderBox {
                    block.height = (block.height - block.leaf.edges(true, true)).max(0.);
                }
                for layer in block.wrappers.iter().chain(std::iter::once(&block.leaf)) {
                    block.height += layer.edges(true, true);
                    block.before += layer.before;
                    block.after += layer.after;
                    if layer.clone_edges {
                        block.repeat_before += layer.before;
                        block.repeat_after += layer.after;
                    }
                }
                return Some(block);
            }
            (crate::Dimension::Auto, 1) if style.display == crate::Display::Block
                && !columns::is_multicol(style) && !style.internal_flex_container
                && style.writing_mode.unwrap_or_default() == crate::WritingMode::HorizontalTb => {
                wrappers.push(layer);
                node = tree.child_at_index(node, 0).ok()?;
            }
            _ => return None,
        }
    }
}

pub(super) fn forced_column_break(style: &LayoutStyle, name: &str) -> bool {
    matches!(longhands::raw(style, name), "column" | "always" | "all")
}

fn balanced_height(blocks: &[Block], sum: f32, count: usize) -> f32 {
    let lower = (sum / count as f32).ceil();
    if !blocks.windows(2).any(|pair| pair[0].breaks_after || pair[1].breaks_before) { return lower; }
    let mut runs = Vec::new();
    let mut height = blocks[0].height;
    for pair in blocks.windows(2) {
        if pair[0].breaks_after || pair[1].breaks_before {
            runs.push(height);
            height = 0.;
        }
        height += pair[1].height;
    }
    runs.push(height);
    let count = count.max(runs.len());
    let fits = |extent: f32| runs.iter().try_fold(0usize, |used, height| {
        let columns = (*height / extent).ceil().max(1.) as usize;
        used.checked_add(columns).filter(|&total| total <= count)
    }).is_some();
    let mut low = (sum / count as f32).ceil().max(1.);
    if fits(low) { return low; }
    let mut high = runs.iter().copied().fold(0., f32::max).ceil();
    while high - low > 1. {
        let middle = low.midpoint(high).floor();
        if middle <= low || middle >= high { break; }
        if fits(middle) { high = middle; } else { low = middle; }
    }
    high
}

pub(super) fn can_split_nested(
    tree: &TaffyTree<usize>, node: taffy::NodeId,
    owners: &HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>,
) -> bool {
    tree.child_count(node) == 1 && describe(tree, node, owners, styles).is_some()
}

pub(super) fn has_definite_position(style: &LayoutStyle) -> bool {
    style.position == Some(taffy::Position::Absolute)
        && (style.inset[0].is_some() || style.inset[2].is_some())
        && (style.inset[1].is_some() || style.inset[3].is_some())
}

pub(super) fn append_empty_space(
    tree: &mut TaffyTree<usize>, columns: &mut Vec<taffy::NodeId>, count: usize, gap: f32, column: &taffy::Style,
) -> Option<()> {
    let missing = count.saturating_sub(columns.len());
    if missing > 0 {
        let mut space = column.clone();
        space.flex_grow = missing as f32;
        // The flex row supplies the first gap before the empty columns.
        space.margin.right = taffy::LengthPercentageAuto::length((missing - 1) as f32 * gap);
        columns.push(tree.new_leaf(space).ok()?);
    }
    Some(())
}

pub(super) fn preferred_row_height(container: &LayoutStyle) -> Option<f32> {
    longhands::raw(container, "column-height").strip_suffix("px")?.parse().ok()
}

pub(super) struct SpannedSet {
    pub(super) owner: NodeId,
    pub(super) row: taffy::NodeId,
    pub(super) column_count: usize,
    pub(super) gap: f32,
    pub(super) set_index: usize,
}

pub(super) struct FragmentRows {
    pub(super) rows: Vec<taffy::NodeId>,
    advance: f32,
}

pub(super) fn layout_spanned_sets(
    tree: &mut TaffyTree<usize>, owners: &mut HashMap<taffy::NodeId, NodeId>,
    styles: &HashMap<NodeId, LayoutStyle>, registry: &mut IfcRegistry,
) -> bool {
    if registry.spanned_sets.is_empty() { return false; }
    let mut advances = HashMap::<taffy::NodeId, f32>::new();
    let anchors = registry.static_positions.iter().map(|(&owner, anchor)| (anchor.node(), owner)).collect();
    for set in &registry.spanned_sets {
        let Some(parent) = tree.parent(set.row) else { continue };
        let Some(style) = styles.get(&set.owner) else { continue };
        let Some(source) = registry.multicol.get(set.set_index) else { continue };
        let Some(column) = source.columns.first().and_then(|node| tree.style(*node).ok()).cloned() else { continue };
        let Ok(row) = tree.style(set.row).cloned() else { continue };
        let measured = tree.unrounded_layout(set.row);
        let previous_height = measured.size.height;
        let container = tree.unrounded_layout(parent);
        let origin = measured.location.y - container.border.top - container.padding.top
            + advances.get(&parent).copied().unwrap_or_default();
        let Some(fragmented) = split_blocks(tree, style, &source.children, owners, styles, &anchors,
            &mut registry.fragmented_blocks, set.column_count, set.gap, &row, &column, origin) else { continue };
        if tree.set_children(set.row, &fragmented.rows).is_err() { continue; }
        let _ = tree.set_style(set.row, taffy::Style { display: taffy::Display::Block, ..Default::default() });
        *advances.entry(parent).or_default() += fragmented.advance - previous_height;
        if let Some(i) = registry.column_rule_rows.iter().position(|(_, row)| *row == set.row) {
            registry.column_rule_rows.swap_remove(i);
            registry.column_rule_rows.extend(fragmented.rows.iter().map(|&row| (set.owner, row)));
        }
    }
    !advances.is_empty()
}

pub(super) fn split_blocks(
    tree: &mut TaffyTree<usize>,
    container: &LayoutStyle,
    children: &[taffy::NodeId],
    owners: &mut HashMap<taffy::NodeId,NodeId>,
    styles: &HashMap<NodeId,LayoutStyle>,
    anchors: &HashMap<taffy::NodeId, NodeId>,
    continuations: &mut HashSet<NodeId>,
    count: usize,
    gap: f32,
    row: &taffy::Style,
    column: &taffy::Style,
    origin: f32,
) -> Option<FragmentRows> {
    if container.writing_mode.unwrap_or_default() != crate::WritingMode::HorizontalTb { return None; }
    let blocks = children.iter().map(|&child| {
        if let Some(&owner) = anchors.get(&child) {
            return Some(Block {
                leaf: BoxLayer { node: child, owner, before: 0., after: 0., clone_edges: false },
                wrappers: Vec::new(), height: 0., before: 0., after: 0., repeat_before: 0., repeat_after: 0.,
                breaks_before: false, breaks_after: false,
            });
        }
        describe(tree, child, owners, styles)
    }).collect::<Option<Vec<_>>>()?;
    let sum: f32 = blocks.iter().map(|b| b.height).sum();
    let preferred = preferred_row_height(container);
    let limit = preferred.or_else(|| if let crate::Dimension::Px(h) = container.height { Some(h) } else { None });
    let balanced = balanced_height(&blocks, sum, count);
    let height = match (limit,longhands::raw(container,"column-fill")) {
        (Some(h),"auto") => h, (Some(h),_) => h.min(balanced), (None,_) => balanced,
    };
    if !height.is_finite() || height <= 0. || blocks.iter().any(|b| b.before + b.after >= height && b.height > height) { return None; }
    let wrap = match longhands::raw(container, "column-wrap") {
        "wrap" => true,
        "nowrap" => false,
        _ => preferred.is_some(),
    };
    let balance_rows = wrap && longhands::raw(container, "column-fill") != "auto"
        && !blocks.iter().any(|block| block.repeat_before + block.repeat_after > 0.);
    let row_gap = container.row_gap.unwrap_or(0.);
    let mut row_height = height;
    let mut leading_gap = 0.;
    if let Some(fixed) = preferred.filter(|h| wrap && *h > 0.) {
        let phase = origin.rem_euclid(fixed + row_gap);
        if phase >= fixed {
            leading_gap = fixed + row_gap - phase;
        } else {
            row_height = row_height.min(fixed - phase);
        }
    }
    let mut row_sizes = vec![row_height];
    let mut height_left = sum;
    let mut plan = Vec::new();
    let mut index = 0usize;
    let mut used = 0.;
    let mut previous_break = false;
    for block in &blocks {
        if !plan.is_empty() && (previous_break || block.breaks_before) { used = row_height; }
        previous_break = block.breaks_after;
        let mut remaining = block.height;
        let mut first = true;
        loop {
            if used >= row_height {
                used = 0.;
                index += 1;
                if wrap && index % count == 0 {
                    row_height = if balance_rows && height_left > 0. {
                        height.min((height_left / count as f32).ceil())
                    } else { height };
                    row_sizes.push(row_height);
                }
            }
            let room = row_height - used;
            let repeated = if first { 0. } else { block.repeat_before };
            let last = remaining + repeated <= room;
            let edge = repeated + if last { 0. } else { block.repeat_after };
            let start_edges = if first { block.before } else { 0. };
            if !last && room <= start_edges + edge && used > 0. {
                used = row_height;
                continue;
            }
            let take = if last { remaining } else { (room - edge).min(remaining - block.after) };
            if remaining > 0. && (take <= 0. || remaining - take == remaining) { return None; }
            plan.push((index,block,take+edge,first,last));
            if plan.len() > 8192 { return None; }
            height_left -= take;
            remaining -= take;
            used = if last { used + take + edge } else { row_height };
            if last { break; }
            first = false;
        }
    }
    if index < count && preferred.is_none() && plan.iter().all(|(_, _, _, first, last)| *first && *last) {
        return None;
    }
    let mut columns = vec![Vec::new(); index+1];
    for (i,block,size,first,last) in plan {
        if anchors.contains_key(&block.leaf.node) {
            columns[i].push(block.leaf.node);
            continue;
        }
        let wrapper_edges: f32 = block.wrappers.iter().map(|layer| layer.edges(first, last)).sum();
        let mut height = size - wrapper_edges;
        let mut piece = block.leaf.fragment(tree, height, None, first, last)?;
        owners.insert(piece, block.leaf.owner);
        if !first || !last { continuations.insert(block.leaf.owner); }
        for layer in block.wrappers.iter().rev() {
            height += layer.edges(first, last);
            piece = layer.fragment(tree, height, Some(piece), first, last)?;
            owners.insert(piece, layer.owner);
            if !first || !last { continuations.insert(layer.owner); }
        }
        columns[i].push(piece);
    }
    let mut rows = Vec::new();
    let mut column = column.clone();
    let mut row = row.clone();
    let per_row = if wrap { count } else { count.max(columns.len()) };
    if per_row > count {
        let gutter = taffy::LengthPercentageAuto::length(gap * (count - 1) as f32);
        if row.direction == taffy::Direction::Rtl {
            row.margin.left = gutter;
        } else {
            row.margin.right = gutter;
        }
        column.flex_basis = taffy::Dimension::percent(1. / count as f32);
        column.flex_grow = 0.;
        column.flex_shrink = 0.;
    }
    let mut advance = 0.;
    for (groups, row_size) in columns.chunks(per_row).zip(row_sizes) {
        if preferred.is_some() { column.size.height = taffy::Dimension::length(row_size); }
        let mut nodes = Vec::with_capacity(groups.len());
        for children in groups { nodes.push(tree.new_with_children(column.clone(),children).ok()?); }
        append_empty_space(tree, &mut nodes, count, gap, &column)?;
        let mut row = row.clone();
        let gap_before = if rows.is_empty() { leading_gap } else { row_gap };
        row.margin.top = taffy::LengthPercentageAuto::length(gap_before);
        advance += gap_before + row_size;
        rows.push(tree.new_with_children(row,&nodes).ok()?);
    }
    Some(FragmentRows { rows, advance })
}


pub(super) fn fits_whole_blocks(
    container: &LayoutStyle, children: &[taffy::NodeId], count: usize,
    owners: &HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>,
) -> bool {
    let height = |node: &taffy::NodeId| {
        let style = styles.get(owners.get(node)?)?;
        let crate::Dimension::Px(h) = style.height else { return None };
        if style.margin != crate::Edges::default() || style.padding_percent.iter().any(Option::is_some) { return None; }
        let edges = style.border.top + style.border.bottom + style.padding.top + style.padding.bottom;
        Some(if style.box_sizing == crate::BoxSizing::BorderBox { h.max(edges) } else { h + edges })
    };
    let Some(total) = children.iter().try_fold(0., |sum, child| Some(sum + height(child)?)) else { return false };
    let limit = match container.height {
        crate::Dimension::Px(h) if longhands::raw(container, "column-fill") == "auto" => h,
        crate::Dimension::Px(h) => h.min((total / count as f32).ceil()),
        _ => (total / count as f32).ceil(),
    };
    let mut used = 0.;
    children.iter().all(|child| {
        if used >= limit { used = 0.; }
        used += height(child).unwrap();
        used <= limit
    })
}

pub(super) fn rule_positions(
    tree: &TaffyTree<usize>, row: taffy::NodeId, origin: Rect,
) -> Vec<Rect> {
    let Ok(bounds) = tree.layout(row) else { return Vec::new() };
    let Ok(columns) = tree.children(row) else { return Vec::new() };
    let visible = columns.iter().rposition(|&node| tree.child_count(node) != 0)
        .map_or(0, |index| index + 1);
    let mut result = Vec::new();
    for pair in columns[..visible].windows(2) {
        let (Ok(a), Ok(b)) = (tree.layout(pair[0]), tree.layout(pair[1])) else { continue };
        let (left, right) = if a.location.x <= b.location.x { (a, b) } else { (b, a) };
        result.push(Rect {
            x: origin.x + bounds.location.x + (left.location.x + left.size.width + right.location.x) / 2.,
            y: origin.y + bounds.location.y, width: 0., height: bounds.size.height,
        });
    }
    result
}
