use super::*;
use crate::inline::float_contour::{self, Axes, Contour};

pub(super) struct Group {
    parent: NodeId,
    spacer: taffy::NodeId,
    orthogonal_block: bool,
    items: Vec<Item>,
}

struct Item {
    node: taffy::NodeId,
    owner: NodeId,
    line_break: bool,
    block: bool,
    space: f32,
}

struct Exclusion {
    side: crate::Float,
    start: f32,
    top: f32,
    width: f32,
    height: f32,
    contour: Option<Contour>,
}

impl Exclusion {
    fn span(&self, top: f32, height: f32, contour: bool) -> Option<(f32, f32)> {
        if top >= self.top + self.height || top + height <= self.top {
            return None;
        }
        if let Some(shape) = self.contour.as_ref().filter(|_| contour) {
            let (a, b) = shape.span(
                (top - self.top).max(0.0),
                (top + height - self.top).min(self.height),
            )?;
            Some((
                self.start + a.clamp(0.0, self.width),
                self.start + b.clamp(0.0, self.width),
            ))
        } else {
            Some((self.start, self.start + self.width))
        }
    }
}

fn slot(floats: &[Exclusion], inline: f32, top: f32, height: f32, use_shapes: bool) -> (f32, f32) {
    let (mut left, mut right) = (0.0_f32, inline);
    for float in floats {
        if let Some((min, max)) = float.span(top, height, use_shapes) {
            match float.side {
                crate::Float::Left => left = left.max(max),
                crate::Float::Right => right = right.min(min),
            }
        }
    }
    (left, right)
}

fn first_fitting_band(floats: &[Exclusion], inline: f32, top: f32, width: f32, height: f32) -> f32 {
    let mut events = Vec::new();
    for float in floats {
        if float.top + float.height <= top {
            continue;
        }
        events.extend([float.top - height, float.top, float.top + float.height]);
        if let Some(shape) = &float.contour {
            shape.events(float.top, height, &mut events);
        }
    }
    events.retain(|&y| y.is_finite() && y > top);
    events.sort_unstable_by(f32::total_cmp);
    events.dedup();
    let fits = |y| {
        let (left, right) = slot(floats, inline, y, height, true);
        width <= right - left || (left == 0.0 && right == inline)
    };
    let mut from = top;
    for to in events {
        if fits(to) {
            let (mut low, mut high) = (from, to);
            while high - low > 1.0 / 64.0 {
                let middle = low + (high - low) * 0.5;
                if middle <= low || middle >= high {
                    break;
                }
                if fits(middle) {
                    high = middle;
                } else {
                    low = middle;
                }
            }
            return high;
        }
        from = to;
    }
    from
}

pub(super) fn accepts(
    tree: &DomTree,
    ids: &[NodeId],
    styles: &HashMap<NodeId, crate::LayoutStyle>,
    vertical: bool,
) -> bool {
    let mut shaped = false;
    let mut atomic = false;
    let mut text = false;
    let mut block = false;
    for id in ids {
        let Some(style) = styles.get(id) else {
            text |= tree.with_node(*id, |node| matches!(&node.data, obscura_dom::tree::NodeData::Text { contents } if !contents.trim().is_empty())).unwrap_or(false);
            continue;
        };
        if style.float.is_some() {
            shaped |= float_contour::property(style, "shape-outside").is_some_and(|s| s != "none");
        } else if style.is_inline_block {
            atomic = true;
        } else if style.display != crate::Display::None
            && style.position != Some(taffy::Position::Absolute)
            && !crate::is_inline_level_box(style)
            && !tree
                .borrow_node(*id)
                .is_some_and(|n| n.as_element().is_some_and(|e| e.local.as_ref() == "br"))
        {
            block = true;
            if rendered_children(tree, *id).into_iter().any(|child| tree.with_node(child, |n|
                n.is_element() || matches!(&n.data, obscura_dom::tree::NodeData::Text { contents } if !contents.trim().is_empty())).unwrap_or(false)) {
                return false;
            }
        }
    }
    shaped || (vertical && (atomic || text || block)) || (atomic && !text && !block)
}

pub(super) fn build(
    tree: &DomTree,
    parent: NodeId,
    ids: &[NodeId],
    taffy: &mut TaffyTree<usize>,
    id_map: &mut HashMap<taffy::NodeId, NodeId>,
    words: &mut HashMap<taffy::NodeId, (NodeId, String)>,
    engine: &mut crate::inline::TextEngine,
    registry: &mut IfcRegistry,
    styles: &HashMap<NodeId, crate::LayoutStyle>,
) -> Vec<taffy::NodeId> {
    let mut nodes = Vec::new();
    let mut items = Vec::new();
    let mut space = 0.0;
    let mut space_width = None;
    let parent_style = &styles[&parent];
    for &owner in ids {
        let Some(n) = tree.borrow_node(owner) else {
            continue;
        };
        let text: Option<&str> = match &n.data {
            obscura_dom::tree::NodeData::Text { contents } => Some(contents.as_ref()),
            _ => None,
        };
        if !n.is_element() && text.is_none() {
            continue;
        }
        let gap = |engine: &mut crate::inline::TextEngine| {
            *space_width.get_or_insert_with(|| {
                let mut style = styles[&parent].clone();
                style.white_space = Some(crate::WhiteSpace::Pre);
                engine
                    .push_generated_text(" ", &style, None)
                    .map(|idx| engine.measure_word(idx).0)
                    .unwrap_or(0.0)
            })
        };
        let mut gap = gap;
        let css_space = |c: char| matches!(c, ' ' | '\t' | '\x0c' | '\n' | '\r');
        let br = n.as_element().is_some_and(|e| e.local.as_ref() == "br");
        let style = styles.get(&owner);
        if style.is_some_and(|s| s.display == crate::Display::None) {
            continue;
        }
        let positioned = style.is_some_and(|s| s.position == Some(taffy::Position::Absolute));
        let block =
            style.is_some_and(|s| !crate::is_inline_level_box(s) && s.float.is_none()) && !br;
        let mut advances = Vec::new();
        let mut built = if br {
            taffy
                .new_leaf(Default::default())
                .ok()
                .into_iter()
                .collect()
        } else if let Some(text) = text
            .filter(|_| parent_style.white_space.unwrap_or_default() == crate::WhiteSpace::Normal)
        {
            let mut built = Vec::new();
            for token in text.split_inclusive(css_space) {
                let word = token.trim_end_matches(css_space);
                if !word.is_empty() {
                    let leaves = build_shaped_word_leaves(
                        owner,
                        word,
                        parent_style,
                        crate::inline::text_clip_owner(tree, styles, parent).map(crate::inline::TextFillOwner::Element),
                        taffy,
                        words,
                        engine,
                        registry,
                    );
                    advances.extend(leaves.iter().map(|_| std::mem::take(&mut space)));
                    built.extend(leaves);
                }
                if word.len() != token.len() {
                    space = gap(engine);
                }
            }
            built
        } else {
            build_any(tree, owner, taffy, id_map, words, engine, registry, styles)
        };
        for (index, &node) in built.iter().enumerate() {
            if positioned {
                continue;
            }
            if let Ok(style) = taffy.style(node) {
                let mut style = style.clone();
                style.position = taffy::Position::Absolute;
                style.inset.left = taffy::LengthPercentageAuto::length(0.0);
                style.inset.top = taffy::LengthPercentageAuto::length(0.0);
                if block && style.size.width.is_auto() {
                    style.inset.right = taffy::LengthPercentageAuto::length(0.0);
                }
                let _ = taffy.set_style(node, style);
            }
            let before = advances
                .get(index)
                .copied()
                .unwrap_or_else(|| std::mem::take(&mut space));
            items.push(Item {
                node,
                owner,
                line_break: br,
                block,
                space: before,
            });
        }
        nodes.append(&mut built);
    }
    if let Ok(spacer) = taffy.new_leaf(Default::default()) {
        nodes.push(spacer);
        let orthogonal_block = Axes(parent_style.writing_mode.unwrap_or_default()).vertical()
            && rendered_parent(tree, parent).and_then(|id| styles.get(&id)).is_some_and(|s|
                !Axes(s.writing_mode.unwrap_or_default()).vertical() && s.display == crate::Display::Block);
        registry.shape_groups.push(Group {
            parent,
            spacer,
            orthogonal_block,
            items,
        });
    }
    nodes
}

fn place(taffy: &mut TaffyTree<usize>, node: taffy::NodeId, axes: Axes, padding: taffy::Rect<f32>, inline: f32, block: f32) {
    let Ok(old) = taffy.style(node) else {
        return;
    };
    let mut style = old.clone();
    let (x, y) = if axes.vertical() { (block, inline) } else { (inline, block) };
    if axes.reversed() {
        style.inset.left = taffy::LengthPercentageAuto::auto();
        style.inset.right = taffy::LengthPercentageAuto::length(x + padding.right);
    } else {
        style.inset.left = taffy::LengthPercentageAuto::length(x + padding.left);
    }
    style.inset.top = taffy::LengthPercentageAuto::length(y + padding.top);
    if style.inset != old.inset {
        let _ = taffy.set_style(node, style);
    }
}

pub(super) fn layout(
    taffy: &mut TaffyTree<usize>,
    groups: &[Group],
    styles: &HashMap<NodeId, crate::LayoutStyle>,
    rem: f32,
    viewport: (f32, f32),
    mut images: Option<&mut ShapeImages>,
) -> bool {
    for group in groups {
        let Some(parent_node) = taffy.parent(group.spacer) else {
            continue;
        };
        let Ok(p) = taffy.layout(parent_node).copied() else {
            continue;
        };
        let parent = &styles[&group.parent];
        let axes = Axes(parent.writing_mode.unwrap_or_default());
        let (inline, _) = axes.sizes(
            p.size.width - p.border.left - p.padding.left - p.border.right - p.padding.right,
            p.size.height - p.border.top - p.padding.top - p.border.bottom - p.padding.bottom,
        );
        let sideways_lr = axes.0 == crate::WritingMode::SidewaysLr;
        let rtl = (parent.direction == Some(taffy::Direction::Rtl)) != sideways_lr;
        let mut floats: Vec<Exclusion> = Vec::new();
        let mut cursor = 0.0;
        let mut line_top = 0.0;
        let mut line_height: f32 = 0.0;
        let mut line = Vec::new();
        let flush = |line: &mut Vec<(taffy::NodeId, f32, f32, f32)>,
                     top: f32,
                     height: f32,
                     floats: &[Exclusion],
                     taffy: &mut TaffyTree<usize>| {
            let (l, r) = slot(floats, inline, top, height, true);
            let taken = line.last().map_or(0., |(_, advance, width, _)| advance + width);
            let free = r - l - taken;
            let shift = match parent.text_align {
                Some(taffy::AlignItems::CENTER) => if rtl { -free * 0.5 } else { free * 0.5 },
                Some(taffy::AlignItems::FLEX_END) if !rtl => free,
                Some(taffy::AlignItems::FLEX_START) if rtl => -free,
                _ => 0.,
            };
            for (node, advance, w, h) in line.drain(..) {
                let i = if rtl { r - advance - w } else { l + advance } + shift;
                let remaining = height - h;
                let b = top + match taffy.style(node).ok().and_then(|style| style.align_self) {
                    Some(taffy::AlignSelf::FLEX_START) => 0.0,
                    Some(taffy::AlignSelf::CENTER) => remaining * 0.5,
                    _ => remaining,
                };
                place(taffy, node, axes, p.padding, i, b);
            }
        };
        for item in &group.items {
            if item.line_break {
                let height = line_height.max(crate::inline::used_line_height(parent));
                flush(&mut line, line_top, height, &floats, taffy);
                line_top += height;
                cursor = 0.0;
                line_height = 0.0;
                continue;
            }
            let Ok(layout) = taffy.layout(item.node).copied() else {
                continue;
            };
            let margin = layout.margin;
            let width = layout.size.width + margin.left + margin.right;
            let height = layout.size.height + margin.top + margin.bottom;
            let (w, h) = axes.sizes(width, height);
            if item.block {
                flush(&mut line, line_top, line_height, &floats, taffy);
                line_top += line_height;
                line_height = 0.0;
                cursor = 0.0;
                if let Some(clear) = styles.get(&item.owner).and_then(|s| s.clear) {
                    for f in &floats {
                        if matches!(
                            (clear, axes.float_side(f.side)),
                            (crate::Clear::Both, _)
                                | (crate::Clear::Right, crate::Float::Right)
                                | (crate::Clear::Left, crate::Float::Left)
                        ) {
                            line_top = line_top.max(f.top + f.height);
                        }
                    }
                }
                place(taffy, item.node, axes, p.padding, 0.0, line_top);
                line_top += h;
                continue;
            }
            if let Some((style, side)) = styles
                .get(&item.owner)
                .and_then(|s| s.float.map(|side| (s, side)))
            {
                let side = axes.float_side(side);
                let mut top = floats.last().map_or(line_top, |f| f.top.max(line_top));
                let i = loop {
                    let (l, r) = slot(&floats, inline, top, h.max(0.01), false);
                    if !line.is_empty() && top == line_top && w + cursor > r - l + 0.01 {
                        flush(&mut line, line_top, line_height, &floats, taffy);
                        line_top += line_height;
                        cursor = 0.0;
                        line_height = 0.0;
                        top = line_top;
                        continue;
                    }
                    if w <= r - l + 0.01 || (l == 0.0 && r == inline) {
                        break if side == crate::Float::Left { l } else { r - w };
                    }
                    let next = floats
                        .iter()
                        .map(|f| f.top + f.height)
                        .filter(|&b| b > top)
                        .fold(f32::INFINITY, f32::min);
                    if !next.is_finite() {
                        break l;
                    }
                    top = next;
                };
                place(taffy, item.node, axes, p.padding, i, top);
                let rect = Rect {
                    x: margin.left,
                    y: margin.top,
                    width: layout.size.width,
                    height: layout.size.height,
                };
                let contour = float_contour::for_float(
                    style,
                    rect,
                    (width, height),
                    axes,
                    h,
                    rem,
                    viewport,
                    inline,
                    images.as_deref_mut(),
                );
                floats.push(Exclusion {
                    side,
                    start: i,
                    top,
                    width: w,
                    height: h,
                    contour,
                });
                continue;
            }
            loop {
                let span_height = line_height.max(h).max(0.01);
                let (left, right) = slot(&floats, inline, line_top, span_height, true);
                let gap = if line.is_empty() { 0.0 } else { item.space };
                if cursor + gap + w <= right - left + 0.01
                    || (line.is_empty() && left <= 0.0 && right >= inline)
                {
                    cursor += gap;
                    line.push((item.node, cursor, w, h));
                    cursor += w;
                    line_height = line_height.max(h);
                    break;
                }
                if !line.is_empty() {
                    flush(&mut line, line_top, line_height, &floats, taffy);
                    line_top += line_height;
                    line_height = 0.0;
                    cursor = 0.0;
                } else {
                    let next = first_fitting_band(&floats, inline, line_top, w, span_height);
                    if next <= line_top {
                        break;
                    }
                    line_top = next;
                }
            }
        }
        flush(&mut line, line_top, line_height, &floats, taffy);
        let mut used = line_top + line_height;
        if group.orthogonal_block || establishes_block_formatting_context(parent) {
            used = floats.iter().map(|f| f.top + f.height).fold(used, f32::max);
        }
        if group.orthogonal_block {
            if let Ok(old) = taffy.style(parent_node) {
                let stretched = old.position == taffy::Position::Absolute && !old.inset.left.is_auto() && !old.inset.right.is_auto();
                if old.size.width.is_auto() && !stretched {
                    let mut style = old.clone();
                    let edges = p.padding.left + p.padding.right + p.border.left + p.border.right;
                    style.size.width = taffy::Dimension::length(if style.box_sizing == taffy::BoxSizing::BorderBox { used + edges } else { used });
                    let _ = taffy.set_style(parent_node, style);
                }
            }
        }
        if let Ok(old) = taffy.style(group.spacer) {
            let mut style = old.clone();
            if axes.vertical() {
                style.size.width = taffy::Dimension::length(used);
            } else {
                style.size.height = taffy::Dimension::length(used);
            }
            if style.size != old.size {
                let _ = taffy.set_style(group.spacer, style);
            }
        }
    }
    !groups.is_empty()
}

pub(super) fn inline_geometry(
    groups: &[Group],
    tree: &DomTree,
    taffy: &TaffyTree<usize>,
    words: &HashMap<taffy::NodeId, (NodeId, String)>,
    styles: &HashMap<NodeId, crate::LayoutStyle>,
    rects: &mut HashMap<NodeId, Rect>,
    fragments: &mut HashMap<NodeId, Vec<Rect>>,
) {
    for group in groups {
        let Some(parent) = rects.get(&group.parent).copied() else { continue };
        let vertical = Axes(styles[&group.parent].writing_mode.unwrap_or_default()).vertical();
        for item in &group.items {
            let Some((source, _)) = words.get(&item.node) else { continue };
            let mut owner = rendered_parent(tree, *source);
            if owner == Some(group.parent) { continue; }
            let Ok(layout) = taffy.layout(item.node) else { continue };
            let rect = Rect {
                x: parent.x + layout.location.x, y: parent.y + layout.location.y,
                width: layout.size.width, height: layout.size.height,
            };
            while let Some(id) = owner {
                if id == group.parent { break; }
                if styles.get(&id).is_some_and(|s| s.ignores_used_box_sizes()) {
                    rects.entry(id).or_insert(rect);
                    let pieces = fragments.entry(id).or_default();
                    if let Some(last) = pieces.last_mut().filter(|r| {
                        if vertical { r.x == rect.x && r.width == rect.width }
                        else { r.y == rect.y && r.height == rect.height }
                    }) {
                        *last = last.union(&rect);
                    } else {
                        pieces.push(rect);
                    }
                }
                owner = rendered_parent(tree, id);
            }
        }
    }
}
