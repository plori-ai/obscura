use super::*;
use crate::LayoutStyle;
use crate::style::longhands;

pub(super) fn preferred_width(style: &LayoutStyle) -> Option<f32> {
    longhands::raw(style, "column-width").strip_suffix("px")?.parse().ok()
}

pub(super) fn is_multicol(style: &LayoutStyle) -> bool {
    style.column_count.is_some() || longhands::raw(style, "column-width") != "auto"
}

fn spans_all(tree: &TaffyTree<usize>, mut node: taffy::NodeId, id_map: &HashMap<taffy::NodeId, NodeId>,
    styles: &HashMap<NodeId, LayoutStyle>) -> bool {
    loop {
        let Some(style) = id_map.get(&node).and_then(|id| styles.get(id)) else { return false };
        if longhands::raw(style, "column-span") == "all" { return true; }
        let chained = style.display == crate::Display::Block && !style.flow_root && !is_multicol(style)
            && style.float.is_none() && style.position.is_none_or(|p| p != taffy::Position::Absolute)
            && !style.overflow_hidden && style.containment == 0 && !style.establishes_positioning_containing_block()
            && tree.child_count(node) == 1
            && style.margin == crate::Edges::default() && style.padding == crate::Edges::default()
            && style.border == crate::Edges::default();
        if !chained { return false; }
        let Ok(child) = tree.child_at_index(node, 0) else { return false };
        node = child;
    }
}

pub(super) struct ColumnContent {
    owner: NodeId,
    flow: Vec<taffy::NodeId>,
    positioned: Vec<taffy::NodeId>,
    anchors: HashMap<taffy::NodeId, NodeId>,
}

pub(super) struct PendingWidth {
    pub(super) node: taffy::NodeId,
    pub(super) content: ColumnContent,
    pub(super) width: Option<f32>,
}

impl ColumnContent {
    pub(super) fn new(owner: NodeId, children: Vec<taffy::NodeId>, taffy_tree: &mut TaffyTree<usize>,
        id_map: &HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>, ifc_items: &mut IfcRegistry,
    ) -> Option<Self> {
        let style = styles.get(&owner)?;
        let child_style = |child: &taffy::NodeId| id_map.get(child).and_then(|id| styles.get(id));
        let positioned_column_child = |child: &taffy::NodeId| {
            child_style(child).is_some_and(|s| s.position == Some(taffy::Position::Absolute))
        };
        let mut positioned = Vec::new();
        let mut anchors = HashMap::new();
        let mut flow = Vec::with_capacity(children.len());
        for child in children {
            if !positioned_column_child(&child) {
                flow.push(child);
                continue;
            }
            let owner = id_map[&child];
            let child_style = styles.get(&owner)?;
            if !column_blocks::has_definite_position(child_style) && !ifc_items.static_positions.contains_key(&owner) {
                let inline_size = taffy::Dimension::percent(1.);
                let block_size = taffy::Dimension::length(0.);
                let size = if style.writing_mode.unwrap_or_default() == crate::WritingMode::HorizontalTb {
                    taffy::Size { width: inline_size, height: block_size }
                } else {
                    taffy::Size { width: block_size, height: inline_size }
                };
                let anchor = taffy_tree.new_leaf(taffy::Style {
                    size,
                    ..Default::default()
                }).ok()?;
                anchors.insert(anchor, owner);
                flow.push(anchor);
            }
            positioned.push(child);
        }
        ifc_items.static_positions.extend(anchors.iter().map(|(&node, &owner)| (owner, StaticMarker::Fragment(node))));
        Some(Self { owner, flow, positioned, anchors })
    }

    pub(super) fn fragment(&self, node: taffy::NodeId, column_count: usize, gap: f32, taffy_tree: &mut TaffyTree<usize>,
        id_map: &mut HashMap<taffy::NodeId, NodeId>, styles: &HashMap<NodeId, LayoutStyle>, ifc_items: &mut IfcRegistry,
    ) -> Option<()> {
        let style = styles.get(&self.owner)?;
        if self.flow.is_empty() { return None; }
        let fits = column_count > 1 && column_blocks::fits_whole_blocks(style, &self.flow, column_count, id_map, styles);
        let eligible = self.flow.iter().all(|child| self.anchors.contains_key(child) || id_map.get(child).and_then(|id| styles.get(id)).is_some_and(|s| {
            let empty = taffy_tree.child_count(*child) == 0 && taffy_tree.get_node_context(*child).is_none();
            (s.break_inside_avoid || empty || fits || spans_all(taffy_tree, *child, id_map, styles)
                || column_blocks::can_split_nested(taffy_tree, *child, id_map, styles))
                && s.float.is_none() && s.position != Some(taffy::Position::Absolute)
        }));
        if !eligible { return None; }
        let positioned: Vec<_> = self.positioned.iter().copied()
            .filter(|&child| taffy_tree.parent(child) == Some(node)).collect();
        taffy_tree.set_children(node, &[]).ok()?;
        let mut row_style = taffy::Style {
            display: taffy::style::Display::Flex,
            flex_direction: taffy::FlexDirection::Row,
            direction: taffy_tree.style(node).ok()?.direction,
            ..Default::default()
        };
        row_style.gap.width = taffy::style::LengthPercentage::length(gap);
        let column_style = taffy::Style {
            display: taffy::style::Display::Block,
            direction: row_style.direction,
            flex_grow: 1.0,
            flex_shrink: 1.0,
            flex_basis: taffy::style::Dimension::length(0.0),
            min_size: taffy::Size { width: taffy::Dimension::length(0.0), height: taffy::Dimension::auto() },
            ..Default::default()
        };
        let mut rows = Vec::new();
        let mut pending = self.flow.as_slice();
        let mut follows_spanner = false;
        let fixed_rows = column_blocks::preferred_row_height(style).is_some_and(|height| height > 0.)
            && crate::style::longhands::raw(style, "column-wrap") != "nowrap";
        let fill_height = match style.height {
            crate::Dimension::Px(h) if crate::style::longhands::raw(style, "column-fill") == "auto" => Some(h),
            _ => None,
        };
        while !pending.is_empty() {
            let end = pending.iter().position(|&c| spans_all(taffy_tree, c, id_map, styles)).unwrap_or(pending.len());
            let (children, rest) = pending.split_at(end);
            let measure_origin = follows_spanner && fixed_rows;
            if let Some(fragmented) = (!children.is_empty() && !measure_origin).then(|| column_blocks::split_blocks(
                taffy_tree,style,children,id_map,styles,&self.anchors,&mut ifc_items.fragmented_blocks,column_count,gap,&row_style,&column_style,0.)).flatten() {
                rows.extend(fragmented.rows);
            } else if !children.is_empty() {
                let mut forced = vec![false; children.len()];
                for (i, pair) in children.windows(2).enumerate() {
                    forced[i + 1] = [(pair[0], "break-after"), (pair[1], "break-before")].iter().any(|(id, key)|
                        id_map.get(id).and_then(|id| styles.get(id)).is_some_and(|s| column_blocks::forced_column_break(s, key)));
                }
                let mut columns = vec![taffy_tree.new_with_children(column_style.clone(), children).ok()?];
                let occupied = children.len().min(column_count);
                for _ in 1..occupied {
                    columns.push(taffy_tree.new_leaf(column_style.clone()).ok()?);
                }
                column_blocks::append_empty_space(taffy_tree, &mut columns, column_count, gap, &column_style)?;
                let row = taffy_tree.new_with_children(row_style.clone(), &columns).ok()?;
                rows.push(row);
                if measure_origin {
                    ifc_items.spanned_sets.push(column_blocks::SpannedSet {
                        owner: self.owner, row, column_count, gap, set_index: ifc_items.multicol.len(),
                    });
                }
                columns.truncate(occupied);
                ifc_items.multicol.push(MulticolBuild { columns, children: children.to_vec(), forced, fill_height });
            }
            if let Some((span, tail)) = rest.split_first() {
                rows.push(*span);
                follows_spanner = true;
                pending = tail;
            } else { break; }
        }
        if !matches!(crate::style::longhands::raw(style, "column-rule-style"), "none" | "hidden") {
            ifc_items.column_rule_rows.extend(rows.iter().filter(|row| !id_map.contains_key(row)).map(|&row| (self.owner, row)));
        }
        rows.extend(positioned);
        let mut outer = taffy_tree.style(node).ok()?.clone();
        outer.display = taffy::Display::Block;
        taffy_tree.set_style(node, outer).ok()?;
        taffy_tree.set_children(node, &rows).ok()
    }
}

pub(super) fn resolve_widths(tree: &mut TaffyTree<usize>, owners: &mut HashMap<taffy::NodeId, NodeId>,
    styles: &HashMap<NodeId, LayoutStyle>, registry: &mut IfcRegistry, root_font: f32, viewport: (f32, f32),
    mut layout: impl FnMut(&mut TaffyTree<usize>),
) {
    if registry.column_widths.is_empty() { return; }
    let pending = std::mem::take(&mut registry.column_widths);
    let containers: HashSet<_> = pending.iter().map(|set| set.node).collect();
    let mut levels = std::collections::BTreeMap::<usize, Vec<PendingWidth>>::new();
    let mut depths = HashMap::new();
    for set in pending {
        let mut path = Vec::new();
        let mut current = Some(set.node);
        let mut depth = 0;
        while let Some(node) = current {
            if let Some(&known) = depths.get(&node) { depth = known; break; }
            path.push(node);
            current = tree.parent(node);
        }
        for node in path.into_iter().rev() {
            depth += usize::from(containers.contains(&node));
            depths.insert(node, depth);
        }
        levels.entry(depth).or_default().push(set);
    }
    for sets in levels.into_values() {
        let mut changed = false;
        for set in sets {
            let style = &styles[&set.content.owner];
            let bounds = tree.unrounded_layout(set.node);
            let available = if style.writing_mode.unwrap_or_default() == crate::WritingMode::HorizontalTb {
                bounds.content_box_width()
            } else {
                bounds.content_box_height()
            };
            let font = style.font_size.unwrap_or(16.);
            let gap = style.column_gap_expression.as_deref().and_then(|expression|
                crate::style::resolve_contextual_length(expression, font, root_font, viewport.0 / 100., viewport.1 / 100., available)
            ).or(style.column_gap).unwrap_or(font).max(0.);
            let count = style.column_count.map(|n| n as usize);
            let used = match set.width {
                Some(width) => {
                    let fit = ((available + gap) / (width.max(1.) + gap)).floor().max(1.) as usize;
                    count.map_or(fit, |limit| limit.min(fit))
                }
                None => count.unwrap_or(1),
            };
            changed |= set.content.fragment(set.node, used, gap, tree, owners, styles, registry).is_some();
        }
        if changed { layout(tree); }
    }
}
