use super::{NodeId, ObscuraState};

pub(super) struct HiddenGeometry<'a> {
    state: &'a mut ObscuraState,
    original: Option<(NodeId, obscura_render::PreparedRender, Option<(u64, obscura_render::ResolvedScrollState)>)>,
}

impl<'a> HiddenGeometry<'a> {
    pub(super) fn for_node(state: &'a mut ObscuraState, id: NodeId) -> Self {
        let query = (|| {
            let document = state.dom.as_ref()?;
            let prepared = state.prepared_render.as_ref()?;
            let owner = prepared.hidden_content_ancestor(document, id)?;
            let cached = state.hidden_geometry.take().filter(|(node, activity, generation, media, view)|
                *node == owner && *activity == state.activity_generation && *generation == state.document_generation &&
                *media == state.render_media && view.animation_sample() == prepared.animation_sample() &&
                view.viewport() == prepared.viewport() && view.base_url() == prepared.base_url());
            let measured = if let Some((_, _, _, _, cached)) = cached { cached } else {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| prepared.measure_hidden_content(
                    document, owner, &mut state.render_resources, &state.dynamic_fonts, &mut state.stylesheet_cache,
                    state.render_media, &state.animation_timeline))).ok()??
            };
            let original = state.prepared_render.replace(measured)?;
            Some((owner, original, state.resolved_scroll.take()))
        })();
        Self { state, original: query }
    }
}

impl std::ops::Deref for HiddenGeometry<'_> {
    type Target = ObscuraState;
    fn deref(&self) -> &Self::Target { self.state }
}

impl std::ops::DerefMut for HiddenGeometry<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { self.state }
}

impl Drop for HiddenGeometry<'_> {
    fn drop(&mut self) {
        if let Some((owner, prepared, scroll)) = self.original.take() {
            if let Some(view) = self.state.prepared_render.replace(prepared) {
                self.state.hidden_geometry = Some((owner, self.state.activity_generation, self.state.document_generation,
                    self.state.render_media, view));
            }
            self.state.resolved_scroll = scroll;
        }
    }
}
