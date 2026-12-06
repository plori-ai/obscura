use super::{DomTree, NodeId, RenderResourceCache};
use crate::ReplacedIntrinsic;
use std::sync::Arc;

pub(super) struct Document {
    pub(super) intrinsic: ReplacedIntrinsic,
    pub(super) bytes: Arc<[u8]>,
}

impl RenderResourceCache {
    pub fn update_embedded_svg(&mut self, id: NodeId, document: &DomTree) {
        let Some(root) = document.find_child(document.document(), |n| n.is_element()) else {
            self.forget_embedded_svg(id);
            return;
        };
        let Some(svg) = document.borrow_node(root) else {
            return;
        };
        if !svg.as_element().is_some_and(|el| {
            el.ns.as_ref() == "http://www.w3.org/2000/svg" && el.local.as_ref() == "svg"
        }) {
            self.forget_embedded_svg(id);
            return;
        }
        let intrinsic = super::svg_view::natural_dimensions(svg.get_attribute("width"),
            svg.get_attribute("height"), svg.get_attribute("viewBox"));
        drop(svg);
        let xml = obscura_dom::xml::serialize_xml(document, root);
        self.embedded_documents.insert(
            id,
            Document {
                intrinsic,
                bytes: xml.into_bytes().into(),
            },
        );
    }

    pub fn forget_embedded_svg(&mut self, id: NodeId) {
        self.embedded_documents.remove(&id);
    }
}
