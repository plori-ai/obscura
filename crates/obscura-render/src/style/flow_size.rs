use crate::{Dimension, LayoutStyle, WritingMode};
use super::size_keyword::{self, Keyword};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inherited {
    pub(crate) mode: WritingMode,
    pub(crate) allow_keywords: bool,
}

impl Inherited {
    pub(crate) fn from_style(style: &LayoutStyle) -> Self {
        let control = style.longhands.as_ref().and_then(|values| values.get("interpolate-size"));
        Self {
            mode: style.writing_mode.unwrap_or(style.inherited_sizing.mode),
            allow_keywords: match control.map(String::as_str) {
                Some("allow-keywords") => true,
                Some("numeric-only") => false,
                _ => style.inherited_sizing.allow_keywords,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Value {
    pub(crate) dimension: Dimension,
    pub(crate) expression: Option<String>,
    pub(crate) keyword: Option<Keyword>,
    set: bool,
}

impl Value {
    fn read(style: &LayoutStyle, index: usize) -> Self {
        let dimensions = [style.width, style.height, style.min_width, style.min_height, style.max_width, style.max_height];
        Self { dimension: dimensions[index], expression: style.size_expressions[index].clone(),
            keyword: size_keyword::get(style,index).cloned(), set: match index { 0 => style.width_set, 1 => style.height_set, _ => true } }
    }

    fn write(&self, style: &mut LayoutStyle, index: usize) {
        match index {
            0 => { style.width = self.dimension; style.width_set = self.set; }
            1 => { style.height = self.dimension; style.height_set = self.set; }
            2 => style.min_width = self.dimension,
            3 => style.min_height = self.dimension,
            4 => style.max_width = self.dimension,
            _ => style.max_height = self.dimension,
        }
        style.size_expressions[index] = self.expression.clone();
        size_keyword::set(style,index,self.keyword.clone());
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declarations {
    base: [Value; 6],
    winners: Vec<(usize, bool, Value)>,
}

pub(crate) fn apply(style: &mut LayoutStyle, index: usize, logical: bool, text: &str) {
    if logical && style.flow_sizes.is_none() {
        style.flow_sizes = Some(Box::new(Declarations { base: std::array::from_fn(|i| Value::read(style,i)), winners: Vec::new() }));
    }
    size_keyword::apply(style, index, text);
    record(style,index,logical);
}

pub(crate) fn record(style: &mut LayoutStyle, index: usize, logical: bool) {
    if style.flow_sizes.is_none() { return; }
    let value = Value::read(style,index);
    if let Some(flow) = style.flow_sizes.as_mut() {
        flow.winners.retain(|(i,l,_)| *i != index || *l != logical);
        flow.winners.push((index,logical,value));
    }
}

pub(crate) fn sampled_value(style: &LayoutStyle, index: usize, vertical: bool) -> Value {
    if vertical {
        if let Some(flow) = &style.flow_sizes {
            return flow.winners.iter().rev()
                .find(|(i, logical, _)| *i ^ usize::from(*logical) == index)
                .map_or(&flow.base[index], |(_, _, value)| value).clone();
        }
    }
    Value::read(style, index)
}

pub(crate) fn resolve(style: &mut LayoutStyle) {
    if style.writing_mode.unwrap_or_default() == WritingMode::HorizontalTb { return; }
    let Some(flow) = style.flow_sizes.take() else { return; };
    for (i,v) in flow.base.iter().enumerate() { v.write(style,i); }
    for (index, logical, value) in &flow.winners {
        value.write(style,*index ^ usize::from(*logical));
    }
    style.flow_sizes = Some(flow);
}

pub(crate) fn map_layout_axes(style: &LayoutStyle, s: &mut taffy::Style) {
    if style.grid_item_vertical {
        std::mem::swap(&mut s.grid_row, &mut s.grid_column);
        std::mem::swap(&mut s.align_self, &mut s.justify_self);
    }
    let mode = style.writing_mode.unwrap_or_default();
    s.vertical_writing_mode = mode != WritingMode::HorizontalTb;
    if s.vertical_writing_mode { map_vertical_axes(style, mode, s); }
    let content_axis = match style.display {
        crate::Display::Flex if !style.internal_flex_container =>
            Some(matches!(s.flex_direction, taffy::FlexDirection::Row | taffy::FlexDirection::RowReverse)),
        crate::Display::Grid => Some(mode == WritingMode::HorizontalTb),
        _ => None,
    };
    if let Some(horizontal) = content_axis {
        if let Some(value) = physical_alignment(style.alignment_values[1], style, horizontal) {
            let resolved = super::content_alignment_value(&value);
            if horizontal { s.justify_content = resolved; } else if style.display == crate::Display::Grid { s.align_content = resolved; } else { s.justify_content = resolved; }
        }
    }
}

fn physical_alignment(value: super::alignment::Value, container: &LayoutStyle, horizontal: bool) -> Option<String> {
    let keyword = value.keyword();
    if !matches!(keyword, "left" | "right") { return None; }
    let mode = container.writing_mode.unwrap_or_default();
    let (reverse_x, _) = mode.reversed_axes(container.direction == Some(taffy::Direction::Rtl));
    let end = if horizontal {
        (keyword == "right") != reverse_x
    } else if mode != WritingMode::HorizontalTb {
        // Line-left is the top of a vertical line except in sideways-lr; taffy's start is the inline start.
        let (_, reverse_y) = mode.reversed_axes(container.direction == Some(taffy::Direction::Rtl));
        ((keyword == "right") != (mode == WritingMode::SidewaysLr)) != reverse_y
    } else { false };
    Some(value.css().replacen(keyword, if end { "end" } else { "start" }, 1))
}

fn map_vertical_axes(style: &LayoutStyle, mode: WritingMode, s: &mut taffy::Style) {
    let (reverse_x, reverse_y) = mode.reversed_axes(style.direction == Some(taffy::Direction::Rtl));
    let direction = if reverse_x { taffy::Direction::Rtl } else { taffy::Direction::Ltr };
    match style.display {
        crate::Display::Grid => {
            std::mem::swap(&mut s.grid_template_rows,&mut s.grid_template_columns);
            std::mem::swap(&mut s.grid_template_row_names,&mut s.grid_template_column_names);
            for area in &mut s.grid_template_areas {
                std::mem::swap(&mut area.row_start,&mut area.column_start);
                std::mem::swap(&mut area.row_end,&mut area.column_end);
            }
            std::mem::swap(&mut s.grid_auto_rows,&mut s.grid_auto_columns);
            std::mem::swap(&mut s.align_items,&mut s.justify_items);
            std::mem::swap(&mut s.align_content,&mut s.justify_content);
            std::mem::swap(&mut s.gap.width,&mut s.gap.height);
            use taffy::GridAutoFlow::*;
            s.grid_auto_flow = match s.grid_auto_flow { Row => Column, Column => Row, RowDense => ColumnDense, ColumnDense => RowDense };
            s.direction = direction;
            s.vertical_axis_reversed = reverse_y;
        }
        crate::Display::Flex if !style.internal_flex_container => {
            use taffy::FlexDirection::*;
            s.flex_direction = match s.flex_direction {
                Row => Column, RowReverse => ColumnReverse,
                Column => Row, ColumnReverse => RowReverse,
            };
            std::mem::swap(&mut s.gap.width,&mut s.gap.height);
            s.direction = direction;
            s.vertical_axis_reversed = reverse_y;
        }
        _ => {}
    }
}

pub(crate) fn map_flex_self(style: &LayoutStyle, parent: &LayoutStyle, layout: &mut taffy::Style) {
    let child_axes = style.writing_mode.unwrap_or_default().reversed_axes(style.direction == Some(taffy::Direction::Rtl));
    let parent_axes = parent.writing_mode.unwrap_or_default().reversed_axes(parent.direction == Some(taffy::Direction::Rtl));
    if parent.display == crate::Display::Grid && style.position != Some(taffy::Position::Absolute) {
        let explicit = style.alignment_values[5];
        let value = if matches!(explicit.keyword(), "" | "auto") { parent.alignment_values[3] } else { explicit };
        let horizontal = parent.writing_mode.unwrap_or_default() == WritingMode::HorizontalTb;
        if let Some(css) = physical_alignment(value, parent, horizontal) {
            let resolved = super::self_alignment_value(&css.replace("legacy ", "")).flatten();
            if horizontal { layout.justify_self = resolved; } else { layout.align_self = resolved; }
        }
        // Taffy's start is the grid's start on both physical axes (a reversed vertical axis is mirrored), so
        // self-start and self-end compare the item's direction on each axis with the grid's.
        let explicit_align = style.alignment_values[4];
        let align = if matches!(explicit_align.keyword(), "" | "auto") { parent.alignment_values[2] } else { explicit_align };
        for (value, physical_horizontal) in [(value, horizontal), (align, !horizontal)] {
            if !matches!(value.keyword(), "self-start" | "self-end") { continue; }
            let end = (value.keyword() == "self-end")
                ^ if physical_horizontal { child_axes.0 ^ parent_axes.0 } else { child_axes.1 ^ parent_axes.1 };
            let slot = if physical_horizontal { &mut layout.justify_self } else { &mut layout.align_self };
            let safe = slot.is_some_and(|a| a.is_safe());
            *slot = Some(match (end, safe) {
                (true, true) => taffy::AlignSelf::SAFE_END, (true, false) => taffy::AlignSelf::END,
                (false, true) => taffy::AlignSelf::SAFE_START, (false, false) => taffy::AlignSelf::START,
            });
        }
        return;
    }
    if (parent.display == crate::Display::Block || (parent.display == crate::Display::Inline && parent.is_inline_block))
        && style.position != Some(taffy::Position::Absolute)
    {
        // justify-self of a block-level box: left, right, self-start and self-end name physical or item-relative
        // edges, while taffy's start is the block container's inline start (CSS Box Alignment 3 section 6.1). In a
        // vertical mode the inline axis is vertical and its line-left edge is the top.
        let explicit = style.alignment_values[5];
        let value = if matches!(explicit.keyword(), "" | "auto") { parent.alignment_values[3] } else { explicit };
        let (child_reversed, parent_reversed) = if parent.writing_mode.unwrap_or_default() == WritingMode::HorizontalTb {
            (child_axes.0, parent_axes.0)
        } else { (child_axes.1, parent_axes.1) };
        let end = match value.keyword() {
            "left" => parent_reversed,
            "right" => !parent_reversed,
            "self-start" | "self-end" => (value.keyword() == "self-end") ^ child_reversed ^ parent_reversed,
            _ => return,
        };
        let safe = layout.justify_self.is_some_and(|a| a.is_safe());
        layout.justify_self = Some(match (end, safe) {
            (true, true) => taffy::AlignSelf::SAFE_END, (true, false) => taffy::AlignSelf::END,
            (false, true) => taffy::AlignSelf::SAFE_START, (false, false) => taffy::AlignSelf::START,
        });
        return;
    }
    if parent.display != crate::Display::Flex { return; }
    let mode = parent.writing_mode.unwrap_or_default();
    let row = matches!(parent.flex_direction.unwrap_or(taffy::FlexDirection::Row), taffy::FlexDirection::Row | taffy::FlexDirection::RowReverse);
    let horizontal = row == (mode != WritingMode::HorizontalTb);
    let explicit = style.alignment_values[4].keyword();
    let value = if matches!(explicit, "" | "auto") { parent.alignment_values[2].keyword() } else { explicit };
    // Taffy's start is the parent's start on both axes (a reversed vertical axis is mirrored).
    let end = match value {
        "self-start" | "self-end" => (value == "self-end") ^ if horizontal { child_axes.0 ^ parent_axes.0 } else { child_axes.1 ^ parent_axes.1 },
        "last baseline" if style.position == Some(taffy::Position::Absolute) => true,
        _ => return,
    };
    layout.align_self = Some(match (end, layout.align_self.is_some_and(|a| a.is_safe())) {
        (true,true) => taffy::AlignSelf::SAFE_END, (true,false) => taffy::AlignSelf::END,
        (false,true) => taffy::AlignSelf::SAFE_START, (false,false) => taffy::AlignSelf::START,
    });
}

pub(crate) fn absolute_alignment(style: &LayoutStyle, parent: &LayoutStyle) -> taffy::Size<Option<taffy::AbsoluteAlignment>> {
    let mode = parent.writing_mode.unwrap_or_default();
    let parent_axes = mode.reversed_axes(parent.direction == Some(taffy::Direction::Rtl));
    let child_axes = style.writing_mode.unwrap_or_default().reversed_axes(style.direction == Some(taffy::Direction::Rtl));
    let axis = |horizontal: bool, reverse: bool, child_reverse: bool| {
        let justify = horizontal == (mode == WritingMode::HorizontalTb);
        let mut value = style.alignment_values[if justify { 5 } else { 4 }];
        let mut parsed = if justify { style.justify_self } else { style.align_self };
        if parent.display == crate::Display::Grid && matches!(value.keyword(), "" | "auto") {
            value = parent.alignment_values[if justify { 3 } else { 2 }];
            parsed = if justify { parent.justify_items } else { parent.align_items };
        }
        let safe = parsed.is_some_and(|align| align.is_safe());
        let scrollable = if horizontal { parent.overflow_scroll_x } else { parent.overflow_scroll_y };
        let overflow = if !value.default_overflow() {
            taffy::AbsoluteOverflow::Explicit
        } else if scrollable && !style.position_fixed && !parent.overflow_propagated_to_viewport {
            taffy::AbsoluteOverflow::Scrollable
        } else { taffy::AbsoluteOverflow::ContainingBlock };
        use taffy::AlignSelf as A;
        let end = match value.keyword() {
            "center" => return Some(taffy::AbsoluteAlignment { position: if safe { A::SAFE_CENTER } else { A::CENTER }, reverse, overflow }),
            "start" | "flex-start" | "baseline" => false,
            "end" | "flex-end" | "last baseline" => true,
            "self-start" => child_reverse != reverse,
            "self-end" => child_reverse == reverse,
            "left" => reverse,
            "right" => !reverse,
            _ => return None,
        };
        let position = match (end, safe) {
            (false, false) => A::START, (false, true) => A::SAFE_START,
            (true, false) => A::END, (true, true) => A::SAFE_END,
        };
        Some(taffy::AbsoluteAlignment { position, reverse, overflow })
    };
    taffy::Size { width: axis(true, parent_axes.0, child_axes.0), height: axis(false, parent_axes.1, child_axes.1) }
}
