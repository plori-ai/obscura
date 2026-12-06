use super::{composition::length_text, AnimatedLength, AnimatedProperty, AnimationValue, Keyframes, PropertyTrackStop};
use std::collections::HashMap;
use crate::{style::{flow_size, math}, Dimension, LayoutStyle, WritingMode};

pub(super) const LOGICAL: [&str; 6] = [
    "inline-size", "block-size", "min-inline-size", "min-block-size", "max-inline-size", "max-block-size",
];

fn for_axis(property: AnimatedProperty, vertical: bool) -> AnimatedProperty {
    use AnimatedProperty::*;
    if let LogicalSize(index) = property {
        [Width, Height, MinWidth, MinHeight, MaxWidth, MaxHeight][index ^ usize::from(vertical)]
    } else {
        property
    }
}

pub(super) fn physical(property: AnimatedProperty, style: &LayoutStyle) -> AnimatedProperty {
    for_axis(property, style.writing_mode.unwrap_or(style.inherited_sizing.mode) != WritingMode::HorizontalTb)
}

type Tracks = HashMap<AnimatedProperty, Vec<PropertyTrackStop>>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct AliasedTracks([Tracks; 2]);

impl AliasedTracks {
    pub(super) fn new(tracks: &Tracks, css_keyframes: bool) -> Option<Box<Self>> {
        let mut result = None;
        for (&logical, logical_stops) in tracks {
            if !matches!(logical, AnimatedProperty::LogicalSize(_)) { continue; }
            for vertical in [false, true] {
                let physical = for_axis(logical, vertical);
                let Some(physical_stops) = tracks.get(&physical) else { continue };
                let mut stops = Vec::with_capacity(logical_stops.len() + physical_stops.len());
                stops.extend(logical_stops.iter().chain(physical_stops).cloned());
                stops.sort_by(|a, b| a.offset.total_cmp(&b.offset)
                    .then(a.source_order.cmp(&b.source_order)).then(a.declaration.order.cmp(&b.declaration.order)));
                let mut merged: Vec<PropertyTrackStop> = Vec::with_capacity(stops.len());
                for stop in stops {
                    if let Some(last) = merged.last_mut().filter(|last| last.offset == stop.offset &&
                        (css_keyframes || last.source_order == stop.source_order)) {
                        *last = stop;
                    } else {
                        merged.push(stop);
                    }
                }
                let aliases = result.get_or_insert_with(|| Box::new(Self(Default::default())));
                aliases.0[usize::from(vertical)].insert(physical, merged);
            }
        }
        result
    }
}

impl Keyframes {
    pub(super) fn sampled_tracks(&self, style: &LayoutStyle) -> impl Iterator<Item = (AnimatedProperty, &[PropertyTrackStop])> {
        let vertical = style.writing_mode.unwrap_or(style.inherited_sizing.mode) != WritingMode::HorizontalTb;
        let aliases = self.size_aliases.as_ref().map(|aliases| &aliases.0[usize::from(vertical)]);
        self.tracks.iter().filter_map(move |(&property, track)| {
            if let Some(merged) = aliases.and_then(|a| a.get(&for_axis(property, vertical))) {
                if matches!(property, AnimatedProperty::LogicalSize(_)) { return None; }
                return Some((property, merged.as_slice()));
            }
            Some((property, track.as_slice()))
        })
    }
}

pub(super) fn read(property: AnimatedProperty, style: &LayoutStyle) -> AnimationValue {
    use AnimatedProperty::*;
    let sizing = flow_size::Inherited::from_style(style);
    let vertical = sizing.mode != WritingMode::HorizontalTb;
    let index = match property {
        Width => 0,
        Height => 1,
        MinWidth => 2,
        MinHeight => 3,
        MaxWidth => 4,
        MaxHeight => 5,
        LogicalSize(i) => i ^ usize::from(vertical),
        _ => unreachable!(),
    };
    let value = flow_size::sampled_value(style, index, vertical);
    if let Some(css) = value.expression {
        return AnimationValue::Length(AnimatedLength::Expression(css));
    }
    if let Some(keyword) = value.keyword {
        return AnimationValue::SizeKeyword { css: keyword.css(), allow_keywords: sizing.allow_keywords };
    }
    if index < 4 && value.dimension == Dimension::Auto {
        return AnimationValue::SizeKeyword { css: "auto".into(), allow_keywords: sizing.allow_keywords };
    }
    AnimationValue::Length(AnimatedLength::Dimension(value.dimension))
}

pub(super) fn combine_keywords(a: &AnimationValue, x: f32, b: &AnimationValue, y: f32) -> Option<AnimationValue> {
    use AnimationValue::{Length, SizeKeyword};
    let (keyword, allow, length, keyword_weight, length_weight) = match (a, b) {
        (SizeKeyword { css, allow_keywords }, Length(length)) => (css, allow_keywords, length, x, y),
        (Length(length), SizeKeyword { css, allow_keywords }) => (css, allow_keywords, length, y, x),
        _ => return None,
    };
    let text = length_text(length)?;
    if !allow && !math::is_intrinsic_size(&text) { return None; }
    let basis = format!("calc-size({keyword}, size)");
    let css = math::combine_intrinsic(&basis, keyword_weight, &text, length_weight)??;
    Some(Length(AnimatedLength::Expression(css)))
}
