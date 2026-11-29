use super::types::TrackCounts;
#[cfg(feature = "detailed_layout_info")]
use super::types::{GridTrack, GridTrackKind};
use super::OriginZeroLine;
use crate::util::sys::Vec;

#[derive(Clone, Copy)]
pub(super) struct TrackGroup {
    pub pattern_index: usize,
    pub count: u32,
}

pub(super) struct TrackProjection {
    logical: TrackCounts,
    pub physical: TrackCounts,
    pub before: Vec<TrackGroup>,
    pub after: Vec<TrackGroup>,
    pub(super) edges: Vec<(i32, usize)>,
}

impl TrackProjection {
    pub fn new(counts: TrackCounts, pattern_length: usize, reverse_pattern: bool, mut cuts: Vec<i32>) -> Self {
        let mut plan = Self {
            logical: counts,
            physical: counts,
            before: Vec::new(),
            after: Vec::new(),
            edges: Vec::new(),
        };
        if !Self::needed(counts) { return plan; }
        let start = counts.implicit_start_line().0;
        let last = counts.implicit_end_line().0;
        let explicit = counts.explicit as i32;
        cuts.retain(|&x| x > start && x < last && (x < 0 || x > explicit));
        cuts.extend([start, 0, explicit, last]);
        cuts.sort_unstable();
        cuts.dedup();
        let pattern = pattern_length.max(1);
        let mut physical = 0;
        for ends in cuts.windows(2) {
            let (a, b) = (ends[0], ends[1]);
            plan.edges.push((a, physical));
            if a == 0 && b == explicit {
                physical += counts.explicit as usize;
                continue;
            }
            let groups = if b <= 0 { &mut plan.before } else { &mut plan.after };
            let index = |line: i32| {
                let phase = match (reverse_pattern, b <= 0) {
                    (false, true) => line,
                    (false, false) => line - explicit,
                    (true, true) => -1 - line,
                    (true, false) => explicit - 1 - line,
                };
                phase.rem_euclid(pattern as i32) as usize
            };
            let groups_before = groups.len();
            let length = (b - a) as usize;
            let prefix = length - 1;
            for i in 0..pattern.min(prefix) {
                let count = 1 + (prefix - 1 - i) / pattern;
                groups.push(TrackGroup { pattern_index: index(a + i as i32), count: count as u32 });
            }
            groups.push(TrackGroup { pattern_index: index(a + prefix as i32), count: 1 });
            physical += groups.len() - groups_before;
        }
        plan.edges.push((last, physical));
        plan.physical.negative_implicit = plan.before.len() as u32;
        plan.physical.positive_implicit = plan.after.len() as u32;
        plan
    }

    pub fn needed(counts: TrackCounts) -> bool {
        // A track and its gutter take two sizing records, with a budget of 2,048 records per implicit side.
        counts.negative_implicit > 1024 || counts.positive_implicit > 1024
    }

    pub fn compressed(&self) -> bool { !self.edges.is_empty() }

    pub fn index(&self, line: OriginZeroLine) -> Option<usize> {
        if !self.compressed() { return line.try_into_track_vec_index(self.logical); }
        if (0..=self.logical.explicit as i32).contains(&line.0) {
            return Some(2 * (self.before.len() + line.0 as usize));
        }
        self.edges.binary_search_by_key(&line.0, |&(source, _)| source).ok().map(|i| 2 * self.edges[i].1)
    }
}

#[cfg(feature = "detailed_layout_info")]
#[derive(Debug, Clone, PartialEq)]
/// Indices address logical grid tracks even when repeated tracks share storage.
pub struct DetailedTrackSizes {
    values: Vec<f32>,
    ranges: Vec<(usize, usize, usize)>,
}

#[cfg(feature = "detailed_layout_info")]
impl DetailedTrackSizes {
    pub(super) fn new(tracks: &[GridTrack], projection: &TrackProjection, kind: GridTrackKind) -> Self {
        let values = tracks.iter().filter(|track| track.kind == kind)
            .map(|track| track.base_size / track.repetitions as f32).collect();
        let mut ranges = Vec::new();
        if projection.compressed() {
            let gutter = usize::from(kind == GridTrackKind::Gutter);
            if gutter == 1 { ranges.push((1, 0, 1)); }
            let first = projection.edges[0].0;
            for edges in projection.edges.windows(2) {
                let [(start, group), (end, next)] = [edges[0], edges[1]];
                let logical_end = (end - first) as usize + gutter;
                let size = (end - start) as usize;
                let groups = next - group;
                if size > groups {
                    ranges.push((logical_end - 1, group + gutter, groups - 1));
                    ranges.push((logical_end, next - 1 + gutter, 1));
                } else {
                    ranges.push((logical_end, group + gutter, groups));
                }
            }
        }
        Self { values, ranges }
    }

    /// The length includes each occurrence of a repeated implicit track.
    pub fn len(&self) -> usize {
        self.ranges.last().map_or(self.values.len(), |r| r.0)
    }

    /// A gutter collection includes the outer grid line even on an axis without tracks.
    pub fn is_empty(&self) -> bool { self.values.is_empty() }

    /// Values follow grid-line order, including repetitions of the implicit sizing pattern.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &f32> {
        (0..self.len()).map(|i| &self[i])
    }
}

#[cfg(feature = "detailed_layout_info")]
impl core::ops::Index<usize> for DetailedTrackSizes {
    type Output = f32;

    fn index(&self, index: usize) -> &f32 {
        if self.ranges.is_empty() { return &self.values[index]; }
        let i = self.ranges.partition_point(|r| r.0 <= index);
        let start = if i == 0 { 0 } else { self.ranges[i - 1].0 };
        let (_, group, period) = self.ranges[i];
        &self.values[group + (index - start) % period]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn implicit_patterns_keep_each_item_edge_and_aggregate_the_intervening_tracks() {
        let counts = TrackCounts { negative_implicit: 30_000, explicit: 3, positive_implicit: 40_000 };
        let cuts = Vec::from([-20_005, -19_997, 12_345, 12_352]);
        for reverse in [false, true] {
            let projection = TrackProjection::new(counts, 3, reverse, cuts.clone());
            let bounds = [-30_000, -20_005, -19_997, 0, 3, 12_345, 12_352, 40_003];
            assert!(projection.physical.len() <= 27);
            for pair in bounds.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let start = projection.index(OriginZeroLine(a)).unwrap() / 2;
                let end = projection.index(OriginZeroLine(b)).unwrap() / 2;
                if a == 0 && b == 3 {
                    assert_eq!(end - start, 3);
                    continue;
                }
                let groups = if b <= 0 {
                    &projection.before[start..end]
                } else {
                    let offset = projection.before.len() + 3;
                    &projection.after[start - offset..end - offset]
                };
                let mut expanded = [0; 3];
                for line in a..b {
                    let phase = match (reverse, b <= 0) {
                        (false, true) => line,
                        (false, false) => line - 3,
                        (true, true) => -1 - line,
                        (true, false) => 2 - line,
                    };
                    expanded[phase.rem_euclid(3) as usize] += 1;
                }
                let mut grouped = [0; 3];
                for group in groups { grouped[group.pattern_index] += group.count; }
                assert_eq!(grouped, expanded);
                assert_eq!(groups.last().unwrap().count, 1);
            }
        }
    }
}
