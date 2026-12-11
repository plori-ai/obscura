use super::{DomTree, DomTreeInner, Node, NodeId};

impl Node {
    pub fn svg_animation_href(&self) -> Option<&str> {
        let el = self.as_element()?;
        if el.ns.as_ref() != "http://www.w3.org/2000/svg"
            || !matches!(
                el.local.as_ref(),
                "animate" | "set" | "animateTransform" | "animateMotion"
            )
        {
            return None;
        }
        self.get_attribute_ns("", "href")
            .or_else(|| self.get_attribute_ns("http://www.w3.org/1999/xlink", "href"))
    }
}

impl DomTreeInner {
    pub(super) fn index_svg_animation(&mut self, id: NodeId) {
        let Some(fragment) = self.nodes[id.index()]
            .as_ref()
            .and_then(Node::svg_animation_href)
            .and_then(|value| value.strip_prefix('#'))
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        self.svg_animations
            .entry(fragment.to_owned())
            .or_default()
            .push(id);
    }

    pub(super) fn unindex_svg_animation(&mut self, id: NodeId, fragment: &str) {
        if let Some(ids) = self.svg_animations.get_mut(fragment) {
            ids.retain(|&n| n != id);
            if ids.is_empty() {
                self.svg_animations.remove(fragment);
            }
        }
    }
}

impl DomTree {
    pub fn has_linked_svg_animation(&self, id: NodeId) -> bool {
        let inner = self.inner.borrow();
        !inner.svg_animations.is_empty()
            && inner
                .nodes
                .get(id.index())
                .and_then(Option::as_ref)
                .and_then(|node| node.get_attribute("id"))
                .is_some_and(|s| inner.svg_animations.contains_key(s))
    }

    pub fn linked_svg_animations(&self, target: NodeId) -> Vec<NodeId> {
        let inner = self.inner.borrow();
        if inner.svg_animations.is_empty() {
            return Vec::new();
        }
        let Some(id) = inner
            .nodes
            .get(target.index())
            .and_then(Option::as_ref)
            .and_then(|node| node.get_attribute("id"))
        else {
            return Vec::new();
        };
        let Some(nodes) = inner.svg_animations.get(id) else {
            return Vec::new();
        };
        if self.get_element_by_id(id) != Some(target) {
            return Vec::new();
        }
        nodes
            .iter()
            .copied()
            .filter(|&id| self.is_connected(id))
            .collect()
    }
}

impl DomTree {
    fn outer_svg_viewport(&self, id: NodeId) -> bool {
        self.borrow_node(id).is_some_and(|n| {
            n.connected
                && n.as_element().is_some_and(|el| {
                    el.ns.as_ref() == "http://www.w3.org/2000/svg" && el.local.as_ref() == "svg"
                })
                && !n.parent.and_then(|p| self.borrow_node(p)).is_some_and(|p| {
                    p.as_element()
                        .is_some_and(|el| el.ns.as_ref() == "http://www.w3.org/2000/svg")
                })
        })
    }

    pub fn svg_view_scale(&self, id: NodeId) -> f32 {
        let inner = self.inner.borrow();
        inner
            .node_generations
            .as_ref()
            .and_then(|m| m.svg_view_scales.get(&id))
            .copied()
            .filter(|_| self.outer_svg_viewport(id))
            .unwrap_or(1.)
    }

    pub fn set_svg_view_scale(&self, id: NodeId, scale: f32) -> bool {
        if !scale.is_finite() || !self.outer_svg_viewport(id) || self.svg_view_scale(id) == scale {
            return false;
        }
        let mut inner = self.inner.borrow_mut();
        if scale == 1. {
            if let Some(m) = inner.node_generations.as_mut() {
                m.svg_view_scales.remove(&id);
            }
        } else {
            inner
                .node_generations
                .get_or_insert_with(Default::default)
                .svg_view_scales
                .insert(id, scale);
        }
        true
    }
}
