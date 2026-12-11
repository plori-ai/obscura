use super::{rendered_parent, resolve_sticky_inset};
use crate::{Dimension, LayoutStyle};
use obscura_dom::tree::{DomTree, NodeId};
use std::collections::HashMap;
use taffy::{Direction, GridPlacement, Line, Position, Style, TaffyTree};

type BoxId = taffy::NodeId;
type Owners = [Option<NodeId>; 2];

pub(super) struct PositionedTable {
    table: BoxId,
    reverse: (bool, bool),
    entries: Vec<(BoxId, Owners)>,
}

fn row_owners(tree: &DomTree, row: NodeId, table_id: NodeId) -> Owners {
    [Some(row), rendered_parent(tree, row).filter(|&parent| parent != table_id)]
}

impl PositionedTable {
    pub(super) fn build(
        tree: &DomTree,
        table_id: NodeId,
        table: BoxId,
        rows: &[(NodeId, usize)],
        cells: &[BoxId],
        styles: &HashMap<NodeId, LayoutStyle>,
        boxes: &mut TaffyTree<usize>,
        ids: &mut HashMap<BoxId, NodeId>,
    ) -> Option<Self> {
        let positioned = |id: &NodeId| *id != table_id && styles.get(id).is_some_and(|s|
            (s.position == Some(Position::Relative) && !s.position_sticky) || s.establishes_positioning_containing_block());
        let mut bands: HashMap<NodeId, (usize, usize)> = HashMap::new();
        for (index, &(row, _)) in rows.iter().enumerate() {
            for id in row_owners(tree, row, table_id).into_iter().flatten().filter(positioned) {
                bands.entry(id).and_modify(|range| range.1 = index + 1).or_insert((index, index + 1));
            }
        }
        if bands.is_empty() { return None; }
        let mut entries = Vec::new();
        for &cell in cells {
            let Some(row) = ids.get(&cell).and_then(|&id| rendered_parent(tree, id)) else { continue };
            let owners = row_owners(tree, row, table_id).map(|id| id.filter(|id| bands.contains_key(id)));
            if owners != [None, None] { entries.push((cell, owners)); }
        }
        for (&id, &(start, end)) in &bands {
            let line = |n: i32| GridPlacement::Line(n.into());
            let band = Style {
                position: Position::Absolute,
                inset: taffy::Rect::zero(),
                grid_column: Line { start: line(1), end: line(-1) },
                grid_row: Line { start: line(start as i32 + 1), end: line(end as i32 + 1) },
                ..Style::default()
            };
            let Ok(node) = boxes.new_leaf(band) else { continue };
            if boxes.add_child(table, node).is_err() {
                let _ = boxes.remove(node);
                continue;
            }
            ids.insert(node, id);
            let parent = rendered_parent(tree, id).filter(|p| bands.contains_key(p));
            entries.push((node, [Some(id), parent]));
        }
        let containing = &styles[&table_id];
        let reverse = containing.writing_mode.unwrap_or_default().reversed_axes(containing.direction == Some(Direction::Rtl));
        Some(Self { table, reverse, entries })
    }

    pub(super) fn offsets(
        tables: &[Self], boxes: &TaffyTree<usize>, styles: &HashMap<NodeId, LayoutStyle>,
    ) -> HashMap<BoxId, (f32, f32)> {
        let mut offsets = HashMap::new();
        for table in tables {
            let Ok(bounds) = boxes.layout(table.table) else { continue };
            let axis = |start: Option<Dimension>, end: Option<Dimension>, basis| {
                resolve_sticky_inset(start, basis).or_else(|| resolve_sticky_inset(end, basis).map(|end| -end)).unwrap_or(0.)
            };
            for &(node, owners) in &table.entries {
                let mut offset = (0., 0.);
                for id in owners.into_iter().flatten() {
                    let style = &styles[&id];
                    if style.position != Some(Position::Relative) || style.position_sticky { continue; }
                    let [top, right, bottom, left] = style.inset;
                    offset.0 += if table.reverse.0 {
                        -axis(right, left, bounds.content_box_width())
                    } else {
                        axis(left, right, bounds.content_box_width())
                    };
                    offset.1 += if table.reverse.1 {
                        -axis(bottom, top, bounds.content_box_height())
                    } else {
                        axis(top, bottom, bounds.content_box_height())
                    };
                }
                if offset != (0., 0.) { offsets.insert(node, offset); }
            }
        }
        offsets
    }
}
