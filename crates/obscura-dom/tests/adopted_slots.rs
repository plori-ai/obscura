use obscura_dom::{DomTree, NodeData};

#[test]
fn an_absent_node_reserves_its_address_without_counting_as_live() {
    let source = DomTree::new();
    let target = DomTree::new();
    let node = source.new_node(NodeData::Text { contents: "original".into() });
    let id = target.adopt_from(&source, node).unwrap()[0].1;
    assert_eq!(source.len(), 1);
    assert_eq!(target.len(), 2);
    let replacement = source.new_node(NodeData::Text { contents: "new".into() });
    assert_ne!(node, replacement);
    assert!(source.get_node(node).is_none());
    let restored = source.adopt_from(&target, id).unwrap()[0].1;
    assert_eq!(restored, node);
    assert_eq!(source.len(), 3);
    assert_eq!(target.len(), 1);
}
