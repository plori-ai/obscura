use crate::{dom::rendered_children, LayoutStyle};
use obscura_dom::tree::{DomTree, NodeId};
use std::collections::HashMap;

pub(crate) enum Piece {
    Atom(NodeId),
    Inline { owner: NodeId, first: bool, last: bool, children: Vec<Piece> },
}

pub(crate) struct Line {
    pub pieces: Vec<Piece>,
    pub end: Option<NodeId>,
}

pub(crate) fn forced_lines(tree: &DomTree, run: &[NodeId], styles: &HashMap<NodeId, LayoutStyle>) -> Option<Vec<Line>> {
    fn is_break(tree: &DomTree, id: NodeId) -> bool {
        tree.with_node(id, |n| n.as_element().is_some_and(|e| e.local.as_ref() == "br")).unwrap_or(false)
    }
    fn contains_break(tree: &DomTree, id: NodeId, styles: &HashMap<NodeId, LayoutStyle>) -> bool {
        if styles.get(&id).is_some_and(|s| s.display == crate::Display::None) { return false; }
        is_break(tree, id) || styles.get(&id).is_some_and(|s| s.ignores_used_box_sizes()
            && rendered_children(tree, id).into_iter().any(|c| contains_break(tree, c, styles)))
    }
    fn collect(tree: &DomTree, ids: &[NodeId], styles: &HashMap<NodeId, LayoutStyle>) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut pieces = Vec::new();
        for &id in ids {
            let style = styles.get(&id);
            if style.is_some_and(|s| s.display == crate::Display::None) { continue; }
            if is_break(tree, id) {
                lines.push(Line { pieces: std::mem::take(&mut pieces), end: Some(id) });
            } else if style.is_some_and(LayoutStyle::ignores_used_box_sizes) && tree.with_node(id, |n| n.is_element()).unwrap_or(false) {
                let descendants = collect(tree, &rendered_children(tree, id), styles);
                let count = descendants.len();
                for (index, line) in descendants.into_iter().enumerate() {
                    pieces.push(Piece::Inline { owner: id, first: index == 0, last: index + 1 == count, children: line.pieces });
                    if line.end.is_some() {
                        lines.push(Line { pieces: std::mem::take(&mut pieces), end: line.end });
                    }
                }
            } else {
                pieces.push(Piece::Atom(id));
            }
        }
        lines.push(Line { pieces, end: None });
        lines
    }
    fn trim(tree: &DomTree, pieces: &mut Vec<Piece>, start: bool) -> bool {
        while !pieces.is_empty() {
            let index = if start { 0 } else { pieces.len() - 1 };
            match &mut pieces[index] {
                Piece::Atom(id) if tree.with_node(*id, |n| matches!(&n.data, obscura_dom::tree::NodeData::Text { contents } if crate::dom::is_css_blank(contents))).unwrap_or(false) => { pieces.remove(index); }
                Piece::Inline { children, .. } => { trim(tree, children, start); return false; }
                _ => return false,
            }
        }
        true
    }
    if !run.iter().any(|&id| contains_break(tree, id, styles)) { return None; }
    let mut lines = collect(tree, run, styles);
    for line in &mut lines {
        trim(tree, &mut line.pieces, true);
        trim(tree, &mut line.pieces, false);
    }
    Some(lines)
}
