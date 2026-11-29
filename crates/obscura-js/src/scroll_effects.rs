use super::*;
use std::rc::Weak;

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScrollSource {
    pub frame: u32,
    pub target: u32,
    pub root: u32,
    pub axis: String,
    pub view: bool,
    pub insets: [String; 2],
    pub range_start: String,
    pub range_end: String,
    pub auto_align: bool,
    pub auto_duration: bool,
}

pub(crate) struct ScrollEffect {
    generation: Option<SourceGeneration>,
    other: Option<Weak<RefCell<ObscuraState>>>,
    document: u64,
    input: ScrollSource,
    duration: f32,
    delay: f32,
    end_delay: f32,
    iterations: f32,
}

#[derive(PartialEq, Clone, Copy)]
struct SourceGeneration {
    document: u64,
    activity: u64,
    layout: u64,
    scroll: u64,
    sheet: u64,
    viewport: (f32, f32),
    sample: Option<obscura_render::AnimationSample>,
}

impl SourceGeneration {
    fn read(state: &ObscuraState) -> Self {
        Self { document: state.document_generation, activity: state.activity_generation,
            layout: state.frame_layout_generation, scroll: state.scroll_generation,
            sheet: state.dom.as_ref().map_or(0, |dom| dom.external_stylesheet_generation()),
            viewport: state.viewport, sample: state.prepared_render.as_ref().and_then(|prepared|
                (!prepared.can_reuse_geometry_for_animation_sample(state.animation_sample)).then_some(state.animation_sample)) }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Metrics {
    source: u32,
    progress: Option<f64>,
    start: f64,
    end: f64,
    cover: (f32, f32),
    aligned: (bool, bool),
}

fn geometry(state: &mut ObscuraState, target: u32, root: u32, view: bool, axis: &str,
    inset: [&str; 2], start: &str, end: &str) -> Option<Metrics> {
    if target == 0 || root == 0 { return None; }
    ensure_resolved_scroll_for_geometry(state)?;
    let render = state.prepared_render.as_ref()?;
    let scroll = &state.resolved_scroll.as_ref()?.1;
    let metrics = render.scroll_timeline_metrics(NodeId::new(target), NodeId::new(root), view, axis, inset, scroll)?;
    let ((start, end), aligned) = metrics.attachment(start, end)?;
    Some(Metrics { source: metrics.source.raw(), progress: metrics.percentage(metrics.offset), start, end, cover: metrics.cover, aligned })
}

#[op2]
#[serde]
pub(super) fn op_scroll_timeline_metrics(state: &OpState, frame: u32, target: u32, root: u32, view: bool,
    #[string] axis: &str, #[string] leading: &str, #[string] trailing: &str, #[string] start: &str, #[string] end: &str)
    -> Option<Metrics> {
    let shared = frame_state(state, frame);
    let mut state = shared.try_borrow_mut().ok()?;
    geometry(&mut state, target, root, view, axis, [leading, trailing], start, end)
}

impl ScrollEffect {
    pub(super) fn align(&mut self, auto: bool) -> bool {
        self.generation = None;
        std::mem::replace(&mut self.input.auto_align, auto) != auto
    }

    pub(super) fn invalidate(&mut self) { self.generation = None; }

    fn current_generation(&self, state: &ObscuraState) -> Option<SourceGeneration> {
        match &self.other {
            Some(other) => {
                let source = other.upgrade()?;
                let state = source.try_borrow().ok()?;
                Some(SourceGeneration::read(&state))
            }
            None => Some(SourceGeneration::read(state)),
        }
    }

    pub(super) fn new(input: ScrollSource, source: &SharedState, target: &SharedState, target_document: u64,
        duration: f32, delay: f32, end_delay: f32, iterations: f32) -> Option<Self> {
        let other = (!Rc::ptr_eq(source, target)).then(|| Rc::downgrade(source));
        let document = if other.is_some() { source.try_borrow().ok()?.document_generation } else { target_document };
        Some(Self { generation: None, other, document, input, duration, delay, end_delay, iterations })
    }

    fn sample(&self, state: &mut ObscuraState) -> Option<Metrics> {
        if state.document_generation != self.document { return None; }
        let i = &self.input;
        geometry(state, i.target, i.root, i.view, &i.axis,
            [&i.insets[0], &i.insets[1]], &i.range_start, &i.range_end)
    }

}

#[op2]
#[serde]
pub(super) fn op_progress_effect_timing(length: f64, duration: f64, auto: bool, delay: f64, end_delay: f64, iterations: f64) -> (f64, f64, f64) {
    normalized_timing(length, duration, auto, delay, end_delay, iterations).into()
}

fn normalized_timing(length: f64, duration: f64, auto: bool, delay: f64, end_delay: f64, iterations: f64) -> [f64; 3] {
    if auto {
        if length <= 0. || iterations == 0. || !iterations.is_finite() { return [0., 0., 100.]; }
        return [length / iterations, 0., 0.];
    }
    let active = if duration == 0. || iterations == 0. { 0. } else { duration * iterations };
    let end = (active + delay + end_delay).max(0.);
    if end == 0. { return [0.; 3]; }
    if end.is_infinite() { return [100. / iterations, 0., 0.]; }
    let scale = length / end;
    [duration * scale, delay * scale, end_delay * scale]
}

pub(crate) fn update(state: &mut ObscuraState) {
    if state.scroll_effects.values().all(|effect| effect.generation.is_some() && effect.generation == effect.current_generation(state)) {
        return;
    }
    let mut effects = std::mem::take(&mut state.scroll_effects);
    let mut samples = Vec::with_capacity(effects.len());
    effects.retain(|&id, effect| {
        let Some(node) = state.animation_timeline.waapi_node(id) else { return false; };
        if effect.generation.is_some() && effect.generation == effect.current_generation(state) { return true; }
        let phase = match &effect.other {
            Some(other) => other.upgrade().and_then(|source| effect.sample(&mut *source.try_borrow_mut().ok()?)),
            None => effect.sample(state),
        };
        let (time, start, end, align) = phase.map_or((None, 0., 100., (false, false)),
            |metrics| (metrics.progress.map(|v| v as f32), metrics.start, metrics.end, metrics.aligned));
        let [duration, delay, end_delay] = normalized_timing((end - start).max(0.),
            f64::from(effect.duration), effect.input.auto_duration, f64::from(effect.delay),
            f64::from(effect.end_delay), f64::from(effect.iterations));
        let edges = (effect.input.auto_align && delay <= 0. && align.0, effect.input.auto_align && end_delay <= 0. && align.1);
        samples.push((id, node, time, effect.input.auto_align.then_some((start as f32, end as f32)), edges,
            (duration as f32, delay as f32, end_delay as f32)));
        effect.generation = effect.current_generation(state);
        true
    });
    state.scroll_effects = effects;
    for (id, node, time, alignment, edges, timing) in samples {
        if state.animation_timeline.set_progress_sample(id, time, alignment, edges, timing) {
            invalidate_waapi_render(state, node);
        }
    }
    let generation = SourceGeneration::read(state);
    for effect in state.scroll_effects.values_mut().filter(|effect| effect.other.is_none()) {
        effect.generation = Some(generation);
    }
}
