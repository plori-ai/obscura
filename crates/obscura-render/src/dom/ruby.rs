use super::*;
use crate::RubyDisplay;

pub(super) fn inlinify(style: &mut crate::LayoutStyle, parent_inlinifies: bool) {
    let in_flow = style.float.is_none() && style.position != Some(taffy::Position::Absolute);
    let inlinified = parent_inlinifies && in_flow && style.display != crate::Display::None;
    style.inlinify_children = style.ruby_display != RubyDisplay::None || (inlinified &&
        (style.display_contents || (style.display == crate::Display::Inline && !style.is_inline_block)));
    if !inlinified || style.display_contents || style.table_row_display.is_some() || style.is_table_cell_box {
        return;
    }
    match style.ruby_display {
        RubyDisplay::Block => {
            style.ruby_display = RubyDisplay::Container;
            style.display = crate::Display::Inline;
        }
        RubyDisplay::None => match style.display {
            crate::Display::Block => { style.display = crate::Display::Inline; style.is_inline_block = true; }
            crate::Display::Flex | crate::Display::Grid => style.is_inline_block = true,
            _ => {}
        },
        _ => {}
    }
}

#[derive(Default)]
struct Column {
    base: Vec<NodeId>,
    annotations: Vec<NodeId>,
}

pub(super) fn has_annotation(tree: &DomTree, id: NodeId, styles: &HashMap<NodeId, crate::LayoutStyle>) -> bool {
    rendered_children(tree, id).into_iter().any(|child| styles.get(&child).is_some_and(|s|
        s.ruby_display == RubyDisplay::Annotation && s.display != crate::Display::None))
}

fn columns(tree: &DomTree, parent: NodeId, styles: &HashMap<NodeId, crate::LayoutStyle>) -> Vec<Column> {
    let mut columns = Vec::new();
    let mut base = Vec::new();
    for id in rendered_children(tree, parent) {
        let style = styles.get(&id);
        if style.is_some_and(|s| s.display == crate::Display::None) { continue; }
        if style.is_some_and(|s| s.ruby_display == RubyDisplay::Annotation) {
            columns.push(Column { base: std::mem::take(&mut base), annotations: vec![id] });
        } else if !base.is_empty() || !tree.borrow_node(id).is_some_and(|n| n.text_content_of_text_node().is_some_and(|s| s.trim().is_empty())) {
            base.push(id);
        }
    }
    if !base.is_empty() { columns.push(Column { base, ..Default::default() }); }
    columns
}

pub(super) fn build_ruby(
    tree: &DomTree, id: NodeId, arena: &mut TaffyTree<usize>,
    id_map: &mut HashMap<taffy::NodeId, NodeId>, words: &mut HashMap<taffy::NodeId, (NodeId, String)>,
    engine: &mut crate::inline::TextEngine, registry: &mut IfcRegistry, styles: &HashMap<NodeId, crate::LayoutStyle>,
) -> Option<taffy::NodeId> {
    let style = styles.get(&id)?;
    let under = crate::style::longhands::raw(style, "ruby-position") == "under";
    let mut tracks = Vec::new();
    for column in columns(tree, id, styles) {
        let mut cell = |nodes: &[NodeId], arena: &mut TaffyTree<usize>| -> Option<taffy::NodeId> {
            if nodes.is_empty() { return None; }
            let node = if nodes.len() == 1 && styles.get(&nodes[0]).is_some_and(|s| s.ruby_display != RubyDisplay::None) {
                build(tree, nodes[0], arena, id_map, words, engine, registry, styles)?
            } else {
                let row = taffy::Style { display: taffy::Display::Flex, align_items: Some(taffy::AlignItems::BASELINE), ..Default::default() };
                if let Some(item) = engine.try_build_run(tree, id, nodes, styles) {
                    let leaf = arena.new_leaf_with_context(row, item).ok()?;
                    registry.runs.entry(id).or_default().push(item);
                    leaf
                } else {
                    let children: Vec<_> = nodes.iter().flat_map(|&node| build_any(tree, node, arena, id_map, words, engine, registry, styles)).collect();
                    arena.new_with_children(row, &children).ok()?
                }
            };
            let cell_style = if nodes.len() == 1 { styles.get(&nodes[0]).unwrap_or(style) } else { style };
            let alignment = crate::style::longhands::raw(cell_style, "ruby-align");
            let mut box_style = arena.style(node).ok()?.clone();
            #[cfg(feature = "paint")]
            let shaped = arena.get_node_context(node).is_some_and(|&index| engine.align_ruby_cell(index, alignment));
            #[cfg(not(feature = "paint"))]
            let shaped = false;
            box_style.align_self = Some(if shaped { taffy::AlignItems::STRETCH }
                else if alignment == "start" { taffy::AlignItems::START } else { taffy::AlignItems::CENTER });
            arena.set_style(node, box_style).ok()?;
            Some(node)
        };
        let out_of_flow = |node: &NodeId| styles.get(node).is_some_and(|s|
            s.position == Some(taffy::Position::Absolute) || s.box_float().is_some());
        let empty_base = cfg!(feature = "paint") && !column.annotations.is_empty() && column.base.iter().all(out_of_flow);
        let base = if empty_base { None } else { cell(&column.base, arena) };
        let annotations = cell(&column.annotations, arena);
        #[cfg(feature = "paint")]
        let base = if base.is_none() && annotations.is_some() {
            let (ascent, descent) = engine.line_strut(style);
            let root = taffy::Style {
                display: taffy::Display::Flex,
                inline_line_box: taffy::InlineLineBox::Root { ascent, descent },
                ..Default::default()
            };
            let mut children = vec![arena.new_leaf(Default::default()).ok()?];
            if empty_base {
                for node in column.base.iter().flat_map(|&node| build_any(tree, node, arena, id_map, words, engine, registry, styles)).collect::<Vec<_>>() {
                    // The flex track cannot float a box, so a float keeps its static position out of flow.
                    let mut out_of_flow = arena.style(node).ok()?.clone();
                    out_of_flow.position = taffy::Position::Absolute;
                    arena.set_style(node, out_of_flow).ok()?;
                    children.push(node);
                }
            }
            Some(arena.new_with_children(root, &children).ok()?)
        } else { base };
        let children: Vec<_> = if under { [base, annotations] } else { [annotations, base] }.into_iter().flatten().collect();
        let track = taffy::Style { display: taffy::Display::Flex, flex_direction: taffy::FlexDirection::Column, flex_shrink: 0.0,
            baseline_source: base.map(|_| u16::from(!under && annotations.is_some())), ..Default::default() };
        tracks.push(arena.new_with_children(track, &children).ok()?);
    }
    let mut ruby = to_taffy_style(style);
    ruby.display = taffy::Display::Flex;
    ruby.flex_direction = taffy::FlexDirection::Row;
    ruby.align_items = Some(taffy::AlignItems::BASELINE);
    let node = arena.new_with_children(ruby, &tracks).ok()?;
    id_map.insert(node, id);
    Some(node)
}
