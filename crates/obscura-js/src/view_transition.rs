use crate::ops::{ensure_resolved_scroll, frame_state, ObscuraState};
use crate::runtime::{with_sync_render_loading_disabled, RuntimeCanvasSurfaceSource};
use deno_core::{op2, OpState};
use obscura_dom::NodeId;
use obscura_render::{CaptureRegion, Pixmap, ViewSnapshot};
use std::collections::BTreeMap;

struct Transition {
    scope: NodeId,
    document: bool,
    generation: [u64; 5],
    old: ViewSnapshot,
    new: Option<ViewSnapshot>,
    sampled: Option<(obscura_render::AnimationSample, [u64; 5], u64)>,
    visible: bool,
}

#[derive(Default)]
pub(crate) struct Transitions(BTreeMap<u32, Transition>);

impl Transitions {
    pub(crate) fn snapshots(&self, scope: NodeId) -> Option<(&ViewSnapshot, &ViewSnapshot)> {
        let transition = self.0.values().find(|entry| entry.visible && entry.scope == scope)?;
        Some((&transition.old, transition.new.as_ref()?))
    }

    pub(crate) fn active(&self) -> bool { self.0.values().any(|entry| entry.visible) }

    pub(crate) fn paint(&self, surface: &mut Pixmap, region: CaptureRegion, scroll: (f32,f32), background: [u8;4]) {
        for entry in self.0.values().filter(|entry| entry.visible) {
            entry.old.composite(entry.new.as_ref(), surface, region, scroll, entry.document.then_some(background));
        }
    }
}

pub(crate) fn refresh(state: &mut ObscuraState) -> Option<()> {
    let generation = crate::ops::view_capture_generation(state);
    let sample = (state.animation_sample, generation, state.activity_generation);
    let ObscuraState { dom, prepared_render, render_resources, resolved_scroll, canvas_surfaces, view_transitions,
        stylesheet_cache, animation_timeline, render_media, .. } = state;
    let prepared = prepared_render.as_mut()?;
    let mut used = view_transitions.0.values().map(|e| e.old.bytes + e.new.as_ref().map_or(0, |s| s.bytes)).sum::<usize>();
    for entry in view_transitions.0.values_mut().filter(|entry| entry.visible) {
        let Some(last) = entry.new.as_ref() else { continue; };
        if entry.generation != generation {
            used -= last.bytes;
            let snapshot = ViewSnapshot::capture(dom.as_ref()?, prepared, render_resources, &resolved_scroll.as_ref()?.1,
                &RuntimeCanvasSurfaceSource(canvas_surfaces), entry.scope, entry.document, MAX_BYTES.checked_sub(used)?)?;
            if !entry.old.same_viewport(&snapshot) { return None; }
            used += snapshot.bytes;
            entry.new = Some(snapshot);
            entry.generation = generation;
        }
        if entry.sampled != Some(sample) {
            entry.old.sample(entry.new.as_ref()?, prepared, dom.as_ref()?, entry.scope, stylesheet_cache, animation_timeline, *render_media)?;
            entry.sampled = Some(sample);
        }
    }
    Some(())
}

const MAX_BYTES: usize = 64 * 1024 * 1024;

#[op2]
#[string]
pub(crate) fn op_view_snapshot(state: &OpState, frame: u32, id: u32, scope: u32, document: bool, new_state: bool) -> Option<String> {
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    with_sync_render_loading_disabled(&mut state, |state| {
        if new_state != state.view_transitions.0.contains_key(&id) { return None; }
        let used = state.view_transitions.0.values().map(|entry| entry.old.bytes + entry.new.as_ref().map_or(0, |s| s.bytes)).sum::<usize>();
        let budget = MAX_BYTES.checked_sub(used)?;
        ensure_resolved_scroll(state)?;
        let generation = crate::ops::view_capture_generation(state);
        let ObscuraState { dom, prepared_render, render_resources, resolved_scroll, canvas_surfaces, view_transitions, .. } = state;
        let snapshot = ViewSnapshot::capture(dom.as_ref()?, prepared_render.as_mut()?, render_resources,
            &resolved_scroll.as_ref()?.1, &RuntimeCanvasSurfaceSource(canvas_surfaces), NodeId::new(scope), document, budget)?;
        let groups: Vec<_> = snapshot.groups().map(|(name,r)| (name,[r.x,r.y,r.width,r.height])).collect();
        let result = serde_json::to_string(&groups).ok()?;
        if new_state {
            let entry = view_transitions.0.get_mut(&id)?;
            if !entry.old.same_viewport(&snapshot) { return None; }
            entry.old.release_superseded_pixels();
            entry.generation = generation;
            entry.new = Some(snapshot);
            entry.sampled = None;
        } else {
            view_transitions.0.insert(id, Transition { scope: NodeId::new(scope), document, generation, old: snapshot, new: None, sampled: None, visible: true });
        }
        Some(result)
    })
}

#[op2]
#[string]
pub(crate) fn op_view_animations(state: &OpState, frame: u32, scope: u32) -> Option<String> {
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    crate::ops::ensure_prepared_render(&mut state)?;
    let ObscuraState { dom, prepared_render, stylesheet_cache, animation_timeline, render_media, view_transitions, .. } = &mut *state;
    let scope = NodeId::new(scope);
    let animations = prepared_render.as_ref()?.view_pseudo_animations(dom.as_ref()?, scope, *render_media,
        stylesheet_cache, animation_timeline, view_transitions.snapshots(scope)?)?;
    let values: Vec<_> = animations.into_iter().map(|(pseudo, entries)| {
        let timings: Vec<_> = entries.into_iter().map(|(slot, name, timing, easing)| {
            serde_json::json!([name, slot, timing.duration_ms, timing.delay_ms,
            timing.iteration_count.is_finite().then_some(timing.iteration_count), crate::ops::css_animation_direction(timing),
            crate::ops::css_animation_fill(timing), easing, timing.play_state == obscura_render::AnimationPlayState::Paused])
        }).collect();
        (pseudo, timings)
    }).collect();
    serde_json::to_string(&values).ok()
}

#[op2(fast)]
pub(crate) fn op_view_snapshot_clear(state: &OpState, frame: u32, id: u32) {
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    if state.view_transitions.0.remove(&id).is_some() {
        state.frame_composite_generation = state.frame_composite_generation.wrapping_add(1);
    }
}

#[op2(fast)]
pub(crate) fn op_view_snapshot_visible(state: &OpState, frame: u32, id: u32, visible: bool) {
    let shared = frame_state(state, frame);
    let mut state = shared.borrow_mut();
    let Some(entry) = state.view_transitions.0.get_mut(&id) else { return };
    if entry.visible != visible {
        entry.visible = visible;
        entry.sampled = None;
        state.frame_composite_generation = state.frame_composite_generation.wrapping_add(1);
    }
}

#[op2]
#[serde]
pub(crate) fn op_view_captured_elements(state: &OpState, frame: u32) -> Option<Vec<u32>> {
    let shared = frame_state(state, frame);
    let state = shared.borrow();
    let mut visible = state.view_transitions.0.values().filter(|entry| entry.visible).peekable();
    visible.peek()?;
    Some(visible.flat_map(|entry| entry.new.as_ref().unwrap_or(&entry.old).captured_elements().map(|node| node.raw())).collect())
}
