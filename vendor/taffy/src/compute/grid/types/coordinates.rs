//! Taffy uses two coordinate systems to refer to grid lines (the gaps/gutters between rows/columns):
use super::super::types::TrackCounts;
use crate::geometry::Line;
use core::cmp::{max, Ordering};
use core::ops::{Add, AddAssign, Sub};

/// Represents a grid line position in "CSS Grid Line" coordinates
///
/// "CSS Grid Line" coordinates are those used in grid-row/grid-column in the CSS grid spec:
///   - The line at left hand (or top) edge of the explicit grid is line 1
///     (and counts up from there)
///   - The line at the right hand (or bottom) edge of the explicit grid is -1
///     (and counts down from there)
///   - 0 is not a valid index
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[repr(transparent)]
pub struct GridLine(i32);

// CSS Grid permits a UA limit, and Blink bounds GridSpan to ten million tracks per side.
pub(crate) const MAX_GRID_TRACKS: i32 = 10_000_000;

impl From<i16> for GridLine {
    fn from(value: i16) -> Self { Self(i32::from(value)) }
}

impl From<i32> for GridLine {
    fn from(value: i32) -> Self {
        Self(value)
    }
}

impl GridLine {
    pub fn as_i16(self) -> i16 {
        self.0.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    }

    /// Returns the underlying i32
    pub fn as_i32(self) -> i32 {
        self.0
    }

    /// Convert into OriginZero coordinates using the specified explicit track count
    pub(crate) fn into_origin_zero_line(self, explicit_track_count: u32) -> OriginZeroLine {
        let explicit_line_count = explicit_track_count + 1;
        let oz_line = match self.0.cmp(&0) {
            Ordering::Greater => self.0 - 1,
            Ordering::Less => self.0 + explicit_line_count as i32,
            Ordering::Equal => panic!("Grid line of zero is invalid"),
        };
        OriginZeroLine(oz_line)
    }
}

/// Represents a grid line position in "OriginZero" coordinates
///
/// "OriginZero" coordinates are a normalized form:
///   - The line at left hand (or top) edge of the explicit grid is line 0
///   - The next line to the right (or down) is 1, and so on
///   - The next line to the left (or up) is -1, and so on
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct OriginZeroLine(pub i32);

// Add and Sub with Self
impl Add<OriginZeroLine> for OriginZeroLine {
    type Output = Self;
    fn add(self, rhs: OriginZeroLine) -> Self::Output {
        OriginZeroLine(self.0 + rhs.0)
    }
}
impl Sub<OriginZeroLine> for OriginZeroLine {
    type Output = Self;
    fn sub(self, rhs: OriginZeroLine) -> Self::Output {
        OriginZeroLine(self.0 - rhs.0)
    }
}

// Add and Sub with u32
impl Add<u32> for OriginZeroLine {
    type Output = Self;
    fn add(self, rhs: u32) -> Self::Output {
        OriginZeroLine(self.0.saturating_add_unsigned(rhs))
    }
}
impl AddAssign<u32> for OriginZeroLine {
    fn add_assign(&mut self, rhs: u32) {
        self.0 = self.0.saturating_add_unsigned(rhs);
    }
}
impl Sub<u32> for OriginZeroLine {
    type Output = Self;
    fn sub(self, rhs: u32) -> Self::Output {
        OriginZeroLine(self.0.saturating_sub_unsigned(rhs))
    }
}

impl OriginZeroLine {
    pub(crate) fn try_into_track_vec_index(self, track_counts: TrackCounts) -> Option<usize> {
        // OriginZero grid line cannot be less than the number of negative grid lines
        if self.0 < -(track_counts.negative_implicit as i32) {
            return None;
        };
        // OriginZero grid line cannot be more than the number of positive grid lines
        if self.0 > (track_counts.explicit + track_counts.positive_implicit) as i32 {
            return None;
        };

        Some(2 * ((self.0 + track_counts.negative_implicit as i32) as usize))
    }

    /// The minimum number of negative implicit track there must be if a grid item starts at this line.
    pub(crate) fn implied_negative_implicit_tracks(self) -> u32 {
        if self.0 < 0 {
            self.0.unsigned_abs()
        } else {
            0
        }
    }

    /// The minimum number of positive implicit track there must be if a grid item end at this line.
    pub(crate) fn implied_positive_implicit_tracks(self, explicit_track_count: u32) -> u32 {
        if self.0 > explicit_track_count as i32 {
            self.0 as u32 - explicit_track_count
        } else {
            0
        }
    }
}

impl Line<OriginZeroLine> {
    pub(crate) fn bounded(self) -> Self {
        let start = self.start.0.clamp(-MAX_GRID_TRACKS, MAX_GRID_TRACKS - 1);
        Self { start: OriginZeroLine(start), end: OriginZeroLine(self.end.0.clamp(start + 1, MAX_GRID_TRACKS)) }
    }

    /// The number of tracks between the start and end lines
    pub(crate) fn span(self) -> u32 {
        max(self.end.0 - self.start.0, 0) as u32
    }
}

/// A trait for the different coordinates used to define grid lines.
pub trait GridCoordinate: Copy {}
impl GridCoordinate for GridLine {}
impl GridCoordinate for OriginZeroLine {}
