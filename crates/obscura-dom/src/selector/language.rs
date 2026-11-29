use crate::tree::{DomTree, NodeId};
use html5ever::ns;

pub(super) fn matches(tree: &DomTree, mut id: NodeId, range: &str) -> bool {
    for _ in 0..=tree.node_slot_count() {
        let Some(node) = tree.borrow_node(id) else { break };
        let attribute = node.get_attribute_ns(ns!(xml).as_ref(), "lang").or_else(|| {
            node.as_element().filter(|n| n.ns == ns!(html) || n.ns == ns!(svg))?;
            node.get_attribute_ns("", "lang")
        });
        if let Some(tag) = attribute {
            return tag.get(..range.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(range))
                && (tag.len() == range.len() || tag.as_bytes().get(range.len()) == Some(&b'-'));
        }
        let Some(parent) = node.parent.or_else(|| tree.shadow_root_info(id).map(|r| r.host)) else { break };
        id = parent;
    }
    false
}
