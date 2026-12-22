use super::*;

pub(super) struct ArenaAddresses {
    arena: u64,
    pub(super) reserved: usize,
    previous: HashMap<NodeId, Vec<(u64, NodeId)>>,
}

impl Default for ArenaAddresses {
    fn default() -> Self {
        static NEXT_ARENA: AtomicU64 = AtomicU64::new(1);
        Self { arena: NEXT_ARENA.fetch_add(1, Ordering::Relaxed), reserved: 0, previous: HashMap::new() }
    }
}

impl ArenaAddresses {
    pub(super) fn remove(&mut self, id: NodeId) {
        self.previous.remove(&id);
    }

    fn transfer(source: &mut Self, destination: &mut DomTreeInner, old: NodeId) -> NodeId {
        let mut previous = source.previous.remove(&old).unwrap_or_default();
        let arena = destination.adoption_addresses().arena;
        let new = match previous.iter().position(|(owner, _)| *owner == arena) {
            Some(index) => {
                destination.adoption_addresses().reserved -= 1;
                previous.swap_remove(index).1
            }
            None => destination.allocate_node_slot(),
        };
        source.reserved += 1;
        previous.push((source.arena, old));
        destination.adoption_addresses().previous.insert(new, previous);
        new
    }
}

impl DomTree {
    pub fn adopt_from(&self, source: &DomTree, root: NodeId) -> Option<Vec<(NodeId, NodeId)>> {
        if std::ptr::eq(self, source) || root == source.document() || source.is_shadow_root(root) {
            return None;
        }
        let ids = source.inclusive_owned_subtrees(root, true);
        if ids.is_empty() { return None; }
        let owned: HashSet<_> = ids.iter().copied().collect();
        {
            let src = source.inner.borrow();
            for &id in &ids {
                let node = src.nodes.get(id.index())?.as_ref()?;
                let contents = match node.data {
                    NodeData::Element { template_contents, .. } => template_contents,
                    _ => None,
                };
                let links = [node.first_child, node.last_child, contents,
                    src.shadow_roots.get(&id).map(|shadow| shadow.host),
                    src.shadow_roots_by_host.get(&id).copied()];
                if links.into_iter().flatten().any(|link| !owned.contains(&link)) { return None; }
                if id != root && [node.parent, node.prev_sibling, node.next_sibling]
                    .into_iter().flatten().any(|link| !owned.contains(&link)) { return None; }
            }
        }
        source.detach(root);
        self.parser_depth_cache.set(None);
        self.invalidate_form_caches();
        let mut src = source.borrow_inner_mut();
        let mut dest = self.borrow_inner_mut();
        let addresses = src.adoption_addresses();
        let mapping: HashMap<_, _> = ids.iter().map(|&old| (old, ArenaAddresses::transfer(addresses, &mut dest, old))).collect();
        for &old in &ids {
            let new = mapping[&old];
            let mut node = src.nodes[old.index()].take()?;
            if let Some(value) = node.get_attribute("id") {
                if src.id_index.get(value) == Some(&old) { src.id_index.remove(value); }
                dest.id_index.entry(value.to_owned()).or_insert(new);
            }
            if let Some(name) = node.as_element() { dest.element_names.insert(name.local.clone()); }
            node.id = new;
            node.connected = false;
            node.parent = node.parent.and_then(|id| mapping.get(&id).copied());
            node.first_child = node.first_child.map(|id| mapping[&id]);
            node.last_child = node.last_child.map(|id| mapping[&id]);
            node.next_sibling = node.next_sibling.map(|id| mapping[&id]);
            node.prev_sibling = node.prev_sibling.map(|id| mapping[&id]);
            if let NodeData::Element { template_contents: Some(contents), .. } = &mut node.data {
                *contents = mapping[contents];
            }
            if let Some(state) = src.form_controls.remove(&old) { dest.form_controls.insert(new, state); }
            if let Some(value) = src.is_values.remove(&old) { dest.is_values.insert(new, value); }
            if src.form_associated.remove(&old) { dest.form_associated.insert(new); }
            if let Some(states) = src.custom_states.remove(&old) { dest.custom_states.insert(new, states); }
            if let Some(mut shadow) = src.shadow_roots.remove(&old) {
                src.shadow_roots_by_host.remove(&shadow.host);
                shadow.host = mapping[&shadow.host];
                shadow.id = new;
                dest.shadow_roots_by_host.insert(shadow.host, new);
                dest.shadow_roots.insert(new, shadow);
            }
            if let Some(scale) = src.node_generations.as_mut().and_then(|m| m.svg_view_scales.remove(&old)) {
                dest.node_generations.get_or_insert_with(Default::default).svg_view_scales.insert(new, scale);
            }
            if src.node_generations.as_mut().is_some_and(|m| m.cdata_sections.remove(&old)) {
                dest.node_generations.get_or_insert_with(Default::default).cdata_sections.insert(new);
            }
            if src.node_generations.as_mut().is_some_and(|m| m.parser_started_scripts.remove(&old)) {
                dest.node_generations.get_or_insert_with(Default::default).parser_started_scripts.insert(new);
            }
            if node.get_attribute("autofocus").is_some() { dest.autofocus_candidates.push(new); }
            src.external_stylesheets.remove(&old);
            src.external_font_owners.remove(&old);
            if let Some(fragment) = node.svg_animation_href().and_then(|s| s.strip_prefix('#')) {
                src.unindex_svg_animation(old, fragment);
            }
            dest.nodes[new.index()] = Some(node);
            dest.index_svg_animation(new);
        }
        src.autofocus_candidates.retain(|id| !mapping.contains_key(id));
        src.parser_form_owners.retain(|control, form| !mapping.contains_key(control) && !mapping.contains_key(form));
        if src.focused.is_some_and(|id| mapping.contains_key(&id)) { src.focused = None; }
        if src.hovered.is_some_and(|id| mapping.contains_key(&id)) { src.hovered = None; }
        Some(ids.into_iter().map(|id| (id, mapping[&id])).collect())
    }
}
