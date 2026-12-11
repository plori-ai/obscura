//! Contains CellOccupancyMatrix used to track occupied cells during grid placement
use super::TrackCounts;
use crate::compute::grid::OriginZeroLine;
use crate::geometry::AbsoluteAxis;
use crate::geometry::Line;
use core::cmp::max;
use core::fmt::Debug;
use core::ops::Range;
mod storage;
use storage::OccupancyStorage;

/// The occupancy state of a single grid cell
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default)]
pub(crate) enum CellOccupancyState {
    #[default]
    /// Indicates that a grid cell is unoccupied
    Unoccupied,
    /// Indicates that a grid cell is occupied by a definitely placed item
    DefinitelyPlaced,
    /// Indicates that a grid cell is occupied by an item that was placed by the auto placement algorithm
    AutoPlaced,
}

/// A dynamically sized matrix (2d grid) which tracks the occupancy of each grid cell during auto-placement
/// It also keeps tabs on how many tracks there are and which tracks are implicit and which are explicit.
pub(crate) struct CellOccupancyMatrix {
    /// The grid of occupancy states
    inner: OccupancyStorage,
    /// The counts of implicit and explicit columns
    columns: TrackCounts,
    /// The counts of implicit and explicit rows
    rows: TrackCounts,
}

/// Debug impl that represents the matrix in a compact 2d text format
impl Debug for CellOccupancyMatrix {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        writeln!(
            f,
            "Rows: neg_implicit={} explicit={} pos_implicit={}",
            self.rows.negative_implicit, self.rows.explicit, self.rows.positive_implicit
        )?;
        writeln!(
            f,
            "Cols: neg_implicit={} explicit={} pos_implicit={}",
            self.columns.negative_implicit, self.columns.explicit, self.columns.positive_implicit
        )?;
        if self.rows.len().saturating_mul(self.columns.len()) > storage::MAX_DENSE_CELLS {
            return Ok(());
        }
        writeln!(f, "State:")?;

        for row_idx in 0..self.inner.rows {
            for col_idx in 0..self.inner.columns {
                let letter = match self.inner.cell(row_idx, col_idx) {
                    CellOccupancyState::Unoccupied => '_',
                    CellOccupancyState::DefinitelyPlaced => 'D',
                    CellOccupancyState::AutoPlaced => 'A',
                };
                write!(f, "{letter}")?;
            }
            writeln!(f)?;
        }

        Ok(())
    }
}

impl CellOccupancyMatrix {
    /// Create a CellOccupancyMatrix given a set of provisional track counts. The grid can expand as needed to fit more tracks,
    /// the provisional track counts represent a best effort attempt to avoid the extra allocations this requires.
    pub fn with_track_counts(columns: TrackCounts, rows: TrackCounts) -> Self {
        Self { inner: OccupancyStorage::new(rows.len(), columns.len()), rows, columns }
    }

    /// Determines whether the specified area fits within the tracks currently represented by the matrix
    pub fn is_area_in_range(
        &self,
        primary_axis: AbsoluteAxis,
        primary_range: Range<i32>,
        secondary_range: Range<i32>,
    ) -> bool {
        if primary_range.start < 0 || primary_range.end > self.track_counts(primary_axis).len() as i32 {
            return false;
        }
        if secondary_range.start < 0 || secondary_range.end > self.track_counts(primary_axis.other_axis()).len() as i32
        {
            return false;
        }
        true
    }

    /// Expands the grid (potentially in all 4 directions) in order to ensure that the specified range fits within the allocated space
    fn expand_to_fit_range(&mut self, row_range: Range<i32>, col_range: Range<i32>) {
        // Calculate number of rows and columns missing to accommodate ranges (if any)
        let req_negative_rows = max(-row_range.start, 0);
        let req_positive_rows = max(row_range.end - self.rows.len() as i32, 0);
        let req_negative_cols = max(-col_range.start, 0);
        let req_positive_cols = max(col_range.end - self.columns.len() as i32, 0);

        let old_row_count = self.rows.len();
        let old_col_count = self.columns.len();
        let new_row_count = old_row_count + (req_negative_rows + req_positive_rows) as usize;
        let new_col_count = old_col_count + (req_negative_cols + req_positive_cols) as usize;

        self.inner.grow(new_row_count, new_col_count, req_negative_rows as usize, req_negative_cols as usize);
        self.rows.negative_implicit += req_negative_rows as u32;
        self.rows.positive_implicit += req_positive_rows as u32;
        self.columns.negative_implicit += req_negative_cols as u32;
        self.columns.positive_implicit += req_positive_cols as u32;
    }

    /// Mark an area of the matrix as occupied, expanding the allocated space as necessary to accommodate the passed area.
    pub fn mark_area_as(
        &mut self,
        primary_axis: AbsoluteAxis,
        primary_span: Line<OriginZeroLine>,
        secondary_span: Line<OriginZeroLine>,
        value: CellOccupancyState,
    ) {
        let (row_span, column_span) = match primary_axis {
            AbsoluteAxis::Horizontal => (secondary_span, primary_span),
            AbsoluteAxis::Vertical => (primary_span, secondary_span),
        };

        let mut col_range = self.columns.oz_line_range_to_track_range(column_span);
        let mut row_range = self.rows.oz_line_range_to_track_range(row_span);

        // Check that if the resolved ranges fit within the allocated grid. And if they don't then expand the grid to fit
        // and then re-resolve the ranges once the grid has been expanded as the resolved indexes may have changed
        let is_in_range = self.is_area_in_range(AbsoluteAxis::Horizontal, col_range.clone(), row_range.clone());
        if !is_in_range {
            self.expand_to_fit_range(row_range.clone(), col_range.clone());
            col_range = self.columns.oz_line_range_to_track_range(column_span);
            row_range = self.rows.oz_line_range_to_track_range(row_span);
        }

        self.inner.mark(row_range.start as usize..row_range.end as usize,
            col_range.start as usize..col_range.end as usize, value);
    }

    pub(in super::super) fn next_candidate(
        &self, axis: AbsoluteAxis, along: Line<OriginZeroLine>, across: Line<OriginZeroLine>, reverse: bool,
    ) -> Option<OriginZeroLine> {
        let index_range = |axis, span| {
            let range = self.track_counts(axis).oz_line_range_to_track_range(span);
            range.start.max(0) as usize..range.end.max(0) as usize
        };
        let boundary = self.inner.collision_edge(axis, index_range(axis, along), index_range(axis.other_axis(), across), reverse)?;
        let line = self.track_counts(axis).track_to_prev_oz_line(boundary as u32);
        Some(if reverse { line - 1 } else { line })
    }

    pub(in super::super) fn next_release(&self, axis: AbsoluteAxis, span: Line<OriginZeroLine>, reverse: bool) -> Option<OriginZeroLine> {
        let counts = self.track_counts(axis);
        let range = counts.oz_line_range_to_track_range(span);
        let boundary = self.inner.next_release(axis, range.start.max(0) as usize..range.end.max(0) as usize, reverse)?;
        let line = counts.track_to_prev_oz_line(boundary as u32);
        Some(if reverse { line - 1 } else { line })
    }

    /// Determines whether the specified row contains any items
    pub fn row_is_occupied(&self, row_index: usize) -> bool {
        self.inner.any_occupied(row_index..row_index.saturating_add(1), 0..self.inner.columns)
    }

    /// Determines whether the specified column contains any items
    pub fn column_is_occupied(&self, column_index: usize) -> bool {
        self.inner.any_occupied(0..self.inner.rows, column_index..column_index.saturating_add(1))
    }

    /// Returns the track counts of this CellOccunpancyMatrix in the relevant axis
    pub fn track_counts(&self, track_type: AbsoluteAxis) -> &TrackCounts {
        match track_type {
            AbsoluteAxis::Horizontal => &self.columns,
            AbsoluteAxis::Vertical => &self.rows,
        }
    }

    /// Given an axis and a track index
    /// Search backwards from the end of the track and find the last grid cell occupied by an auto-placed item (if any)
    /// Return the index of that cell or None.
    pub fn last_auto_placed(
        &self,
        track_type: AbsoluteAxis,
        start_at: OriginZeroLine,
    ) -> Option<OriginZeroLine> {
        let track_counts = self.track_counts(track_type.other_axis());
        let track_computed_index = track_counts.oz_line_to_next_track(start_at);

        self.inner.find_auto(track_type, track_computed_index as usize, true)
            .map(|idx| self.track_counts(track_type).track_to_prev_oz_line(idx as u32))
    }

    /// Given an axis and a track index
    /// Search forwards from the start of the track and find the first grid cell occupied by an auto-placed item (if any)
    /// Return the index of that cell or None.
    pub fn first_auto_placed(
        &self,
        track_type: AbsoluteAxis,
        start_at: OriginZeroLine,
    ) -> Option<OriginZeroLine> {
        let track_counts = self.track_counts(track_type.other_axis());
        let track_computed_index = track_counts.oz_line_to_next_track(start_at);

        self.inner.find_auto(track_type, track_computed_index as usize, false)
            .map(|idx| self.track_counts(track_type).track_to_prev_oz_line(idx as u32))
    }
}
