use super::*;
use CellOccupancyState::{AutoPlaced, DefinitelyPlaced, Unoccupied};

struct Sequence(u32);

impl Sequence {
    fn choose(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % count
    }

    fn span(&mut self, extent: usize) -> Range<usize> {
        let start = self.choose(extent);
        let length = match self.choose(5) {
            0 => 0,
            1 => extent,
            2 => 1,
            _ => self.choose(extent.min(11)) + 1,
        };
        start..extent.min(start + length)
    }
}

fn free_start(storage: &OccupancyStorage, axis: AbsoluteAxis, across: Range<usize>,
    start: usize, span: usize, reverse: bool) -> Option<usize>
{
    let extent = if axis == AbsoluteAxis::Horizontal { storage.columns } else { storage.rows };
    let mut index = start;
    while index + span <= extent {
        match storage.collision_edge(axis, index..index + span, across.clone(), reverse) {
            None => return Some(index),
            Some(edge) if reverse => index = edge.checked_sub(span)?,
            Some(edge) => index = edge,
        }
    }
    None
}

fn free_track(storage: &OccupancyStorage, axis: AbsoluteAxis, start: usize, reverse: bool) -> Option<usize> {
    let extent = if axis == AbsoluteAxis::Horizontal { storage.columns } else { storage.rows };
    let mut track = start;
    while track < extent {
        let across = track..track + 1;
        if free_start(storage, axis.other_axis(), across.clone(), 0, 1, false).is_some() {
            return Some(track);
        }
        track = match (reverse, storage.next_release(axis, across, reverse)) {
            (true, edge) => edge.unwrap_or(track).checked_sub(1)?,
            (false, edge) => edge.unwrap_or(track + 1),
        };
    }
    None
}

fn grow_reference(storage: &mut OccupancyStorage, rows: usize, columns: usize, top: usize, left: usize) {
    let mut grid = Grid::new(rows, columns);
    for row in 0..storage.rows {
        for column in 0..storage.columns {
            grid[(row + top, column + left)] = storage.cell(row, column);
        }
    }
    *storage = OccupancyStorage { rows, columns, cells: Cells::Dense(grid) };
}

#[test]
fn generated_placement_queries_agree_across_storage_representations() {
    for seed in 1..=12 {
        let mut sequence = Sequence(seed);
        let (mut rows, mut columns) = match seed % 4 {
            0 => (8, 17),
            1 => (255, 257),
            2 => (256, 256),
            _ => (257, 256),
        };
        let mut dense = OccupancyStorage { rows, columns, cells: Cells::Dense(Grid::new(rows, columns)) };
        let mut region = OccupancyStorage { rows, columns, cells: Cells::Sparse(Vec::new()) };
        let mut automatic = OccupancyStorage::new(rows, columns);
        assert_eq!(matches!(automatic.cells, Cells::Dense(_)), rows * columns <= MAX_DENSE_CELLS);
        for step in 0..40 {
            if step % 9 == 5 {
                let (top, left) = (sequence.choose(3), sequence.choose(3));
                rows += top + sequence.choose(3);
                columns += left + sequence.choose(3);
                grow_reference(&mut dense, rows, columns, top, left);
                automatic.grow(rows, columns, top, left);
                region.grow(rows, columns, top, left);
            }
            let row_span = sequence.span(rows);
            let column_span = sequence.span(columns);
            let state = if sequence.choose(2) == 0 { AutoPlaced } else { DefinitelyPlaced };
            for storage in [&mut dense, &mut region, &mut automatic] {
                storage.mark(row_span.clone(), column_span.clone(), state);
            }
            for _ in 0..5 {
                let (r, c) = (sequence.choose(rows), sequence.choose(columns));
                let rx = sequence.span(rows + 2);
                let cx = sequence.span(columns + 2);
                for storage in [&automatic, &region] {
                    assert_eq!(storage.cell(r, c), dense.cell(r, c), "seed {seed}, step {step}");
                    assert_eq!(storage.any_occupied(rx.clone(), cx.clone()), dense.any_occupied(rx.clone(), cx.clone()));
                    for (axis, track, extent) in [(AbsoluteAxis::Horizontal, r, columns), (AbsoluteAxis::Vertical, c, rows)] {
                        for reverse in [false, true] {
                            assert_eq!(storage.find_auto(axis, track, reverse), dense.find_auto(axis, track, reverse),
                                "seed {seed}, step {step}, {axis:?}, track {track}, reverse {reverse}");
                            let band = track..track + 1;
                            let start = if reverse { extent - 2 } else { 0 };
                            assert_eq!(free_start(storage, axis, band.clone(), start, 2, reverse),
                                free_start(&dense, axis, band, start, 2, reverse));
                            assert_eq!(free_track(storage, axis.other_axis(), track, reverse),
                                free_track(&dense, axis.other_axis(), track, reverse));
                        }
                    }
                }
            }
        }
        for row in 0..rows {
            for column in 0..columns {
                let expected = dense.cell(row, column);
                for storage in [&region, &automatic] {
                    assert_eq!(storage.cell(row, column), expected);
                    assert_eq!(storage.any_occupied(row..row + 1, column..column + 1), expected != Unoccupied);
                }
            }
        }
    }
}
