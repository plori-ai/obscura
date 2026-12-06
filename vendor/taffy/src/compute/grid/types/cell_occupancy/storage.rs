extern crate alloc;

use self::alloc::collections::BTreeSet;
use super::CellOccupancyState;
use crate::geometry::AbsoluteAxis;
use crate::util::sys::Vec;
use core::ops::Range;
use grid::Grid;

// Two 64 KiB tables during growth use at most one eighth of a 1 MiB private L2 cache.
pub(super) const MAX_DENSE_CELLS: usize = (64 * 1024) / core::mem::size_of::<CellOccupancyState>();

struct Region {
    rows: Range<usize>,
    columns: Range<usize>,
    state: CellOccupancyState,
}

impl Region {
    fn interval(&self, axis: AbsoluteAxis, track: usize) -> Option<&Range<usize>> {
        let (along, across) = match axis {
            AbsoluteAxis::Horizontal => (&self.columns, &self.rows),
            AbsoluteAxis::Vertical => (&self.rows, &self.columns),
        };
        across.contains(&track).then_some(along)
    }

    fn overlaps(&self, rows: &Range<usize>, columns: &Range<usize>) -> bool {
        self.rows.start < rows.end && rows.start < self.rows.end
            && self.columns.start < columns.end && columns.start < self.columns.end
    }
}

enum Cells {
    Dense(Grid<CellOccupancyState>),
    Sparse(Vec<Region>),
}

pub(super) struct OccupancyStorage {
    pub(super) rows: usize,
    pub(super) columns: usize,
    cells: Cells,
}

impl OccupancyStorage {
    pub(super) fn new(rows: usize, columns: usize) -> Self {
        let cells = if rows.saturating_mul(columns) <= MAX_DENSE_CELLS {
            Cells::Dense(Grid::new(rows, columns))
        } else {
            Cells::Sparse(Vec::new())
        };
        Self { rows, columns, cells }
    }

    pub(super) fn grow(&mut self, rows: usize, columns: usize, top: usize, left: usize) {
        if let Cells::Sparse(regions) = &mut self.cells {
            if top != 0 || left != 0 {
                for region in regions {
                    region.rows.start += top;
                    region.rows.end += top;
                    region.columns.start += left;
                    region.columns.end += left;
                }
            }
            self.rows = rows;
            self.columns = columns;
            return;
        }
        let mut grown = Self::new(rows, columns);
        if let Cells::Dense(grid) = &self.cells {
            for row in 0..grid.rows() {
                let mut start = 0;
                while start < grid.cols() {
                    let state = grid[(row, start)];
                    let mut end = start + 1;
                    while end < grid.cols() && grid[(row, end)] == state { end += 1; }
                    if state != CellOccupancyState::Unoccupied {
                        let rows = row + top..row + top + 1;
                        let columns = start + left..end + left;
                        match &mut grown.cells {
                            Cells::Sparse(regions) => regions.push(Region { rows, columns, state }),
                            Cells::Dense(_) => grown.mark(rows, columns, state),
                        }
                    }
                    start = end;
                }
            }
        }
        *self = grown;
    }

    pub(super) fn mark(&mut self, rows: Range<usize>, columns: Range<usize>, state: CellOccupancyState) {
        if columns.is_empty() || rows.is_empty() { return; }
        match &mut self.cells {
            Cells::Dense(grid) => {
                for row in rows {
                    for column in columns.clone() { grid[(row, column)] = state; }
                }
            }
            Cells::Sparse(regions) => {
                debug_assert_ne!(state, CellOccupancyState::Unoccupied);
                regions.push(Region { rows, columns, state });
            }
        }
    }

    pub(super) fn cell(&self, row: usize, column: usize) -> CellOccupancyState {
        match &self.cells {
            Cells::Dense(grid) => grid[(row, column)],
            Cells::Sparse(regions) => regions.iter().rev().find(|r| r.rows.contains(&row) && r.columns.contains(&column))
                .map_or(CellOccupancyState::Unoccupied, |r| r.state),
        }
    }

    pub(super) fn any_occupied(&self, rows: Range<usize>, columns: Range<usize>) -> bool {
        let mut rows = rows.start..rows.end.min(self.rows);
        let columns = columns.start..columns.end.min(self.columns);
        if columns.is_empty() { return false; }
        match &self.cells {
            Cells::Dense(grid) => rows.any(|r| columns.clone().any(|c| grid[(r,c)] != CellOccupancyState::Unoccupied)),
            Cells::Sparse(regions) => !rows.is_empty() && regions.iter().any(|r| r.overlaps(&rows, &columns)),
        }
    }

    pub(super) fn collision_edge(
        &self, axis: AbsoluteAxis, along: Range<usize>, across: Range<usize>, reverse: bool,
    ) -> Option<usize> {
        let (rows, columns) = match axis {
            AbsoluteAxis::Horizontal => (&across, &along),
            AbsoluteAxis::Vertical => (&along, &across),
        };
        if rows.is_empty() || columns.is_empty() { return None; }
        match &self.cells {
            Cells::Dense(_) => self.any_occupied(rows.clone(), columns.clone())
                .then_some(if reverse { along.end - 1 } else { along.start + 1 }),
            Cells::Sparse(regions) => {
                let intersecting = regions.iter().filter(|r| r.overlaps(rows, columns)).map(|r| {
                    if axis == AbsoluteAxis::Horizontal { &r.columns } else { &r.rows }
                });
                if reverse { intersecting.map(|r| r.start).min() } else { intersecting.map(|r| r.end).max() }
            }
        }
    }

    pub(super) fn next_release(&self, axis: AbsoluteAxis, span: Range<usize>, reverse: bool) -> Option<usize> {
        let Cells::Sparse(regions) = &self.cells else { return None };
        let intersecting = regions.iter().map(|r| {
            if axis == AbsoluteAxis::Horizontal { &r.columns } else { &r.rows }
        }).filter(|r| r.start < span.end && span.start < r.end);
        if reverse { intersecting.map(|r| r.start).max() } else { intersecting.map(|r| r.end).min() }
    }

    pub(super) fn find_auto(&self, axis: AbsoluteAxis, track: usize, reverse: bool) -> Option<usize> {
        let (length, limit) = match axis {
            AbsoluteAxis::Horizontal => (self.columns, self.rows),
            AbsoluteAxis::Vertical => (self.rows, self.columns),
        };
        if track >= limit { return None; }
        if let Cells::Sparse(regions) = &self.cells {
            let ends = regions.iter().filter(|r| r.state == CellOccupancyState::AutoPlaced)
                .filter_map(|r| r.interval(axis, track))
                .map(|span| if reverse { span.end - 1 } else { span.start });
            let first = if reverse { ends.max()? } else { ends.min()? };
            let (row, column) = if axis == AbsoluteAxis::Horizontal { (track, first) } else { (first, track) };
            if self.cell(row, column) == CellOccupancyState::AutoPlaced { return Some(first); }
            return visible_auto(regions, axis, track, reverse, length);
        }
        let matches = |index: &usize| match axis {
            AbsoluteAxis::Horizontal => self.cell(track, *index) == CellOccupancyState::AutoPlaced,
            AbsoluteAxis::Vertical => self.cell(*index, track) == CellOccupancyState::AutoPlaced,
        };
        if reverse { (0..length).rev().find(matches) } else { (0..length).find(matches) }
    }
}

fn visible_auto(regions: &[Region], axis: AbsoluteAxis, track: usize, reverse: bool, length: usize) -> Option<usize> {
    let mut events = Vec::new();
    for (index, region) in regions.iter().enumerate() {
        if let Some(span) = region.interval(axis, track) {
            let (start, end) = if reverse { (length - span.end, length - span.start) } else { (span.start, span.end) };
            events.push((start, true, index));
            events.push((end, false, index));
        }
    }
    events.sort_unstable();
    let mut active = BTreeSet::new();
    let mut events = events.into_iter().peekable();
    while let Some(&(point, _, _)) = events.peek() {
        while let Some((_, entering, index)) = events.next_if(|e| e.0 == point) {
            if entering { active.insert(index); } else { active.remove(&index); }
        }
        if active.last().is_some_and(|&i| regions[i].state == CellOccupancyState::AutoPlaced) {
            return Some(if reverse { length - 1 - point } else { point });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use CellOccupancyState::{AutoPlaced, DefinitelyPlaced};

    #[test]
    fn sparse_spans_cost_one_region_per_item() {
        let mut cells = OccupancyStorage::new(19_997, 19_997);
        cells.mark(9_998..9_999, 9_998..19_997, AutoPlaced);
        let Cells::Sparse(regions) = &cells.cells else { panic!("expected sparse storage"); };
        assert_eq!(regions.len(), 1);
        assert_eq!(cells.find_auto(AbsoluteAxis::Horizontal, 9_998, true), Some(19_996));
        assert!(!cells.any_occupied(0..9_998, 0..19_997));
    }

    #[test]
    fn auto_placement_can_skip_to_the_edge_of_an_occupied_rectangle() {
        let mut cells = OccupancyStorage::new(50_000, 60_000);
        cells.mark(100..40_000, 10..50_000, DefinitelyPlaced);
        cells.mark(2_000..3_000, 30_000..55_000, DefinitelyPlaced);
        assert_eq!(cells.collision_edge(AbsoluteAxis::Horizontal, 32_000..32_003, 2_005..2_006, false), Some(55_000));
        assert_eq!(cells.collision_edge(AbsoluteAxis::Horizontal, 32_000..32_003, 2_005..2_006, true), Some(10));
        assert_eq!(cells.next_release(AbsoluteAxis::Vertical, 2_005..2_006, false), Some(3_000));
        assert_eq!(cells.next_release(AbsoluteAxis::Vertical, 2_005..2_006, true), Some(2_000));
    }

    #[test]
    fn growing_past_dense_capacity_keeps_coordinates_and_overlapping_marks() {
        let mut cells = OccupancyStorage::new(8, 8);
        cells.mark(1..2, 1..7, DefinitelyPlaced);
        cells.grow(400, 400, 3, 4);
        assert!(matches!(cells.cells, Cells::Sparse(_)));
        cells.mark(4..5, 6..9, AutoPlaced);
        assert_eq!(cells.cell(4, 5), DefinitelyPlaced);
        assert_eq!(cells.cell(4, 8), AutoPlaced);
        assert_eq!(cells.cell(4, 9), DefinitelyPlaced);
        assert!(cells.any_occupied(4..5, 7..10));
        assert_eq!(cells.find_auto(AbsoluteAxis::Horizontal, 4, true), Some(8));
        cells.grow(410, 405, 10, 5);
        assert_eq!(cells.find_auto(AbsoluteAxis::Vertical, 11, false), Some(14));
        assert!(!cells.any_occupied(20..30, 0..405));
    }
}

#[cfg(test)]
mod generated;
