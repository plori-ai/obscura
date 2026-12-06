use super::*;

impl PreparedRender {
    pub fn transition_keyframes(&self, timeline: &crate::AnimationTimelineState, node: NodeId, pseudo: Option<bool>,
        sequence: u64) -> Option<(&'static str, String, String, String)> {
        let style = self.layout.styles.get(&node)?;
        let base = match pseudo {
            Some(true) => style.before_pseudo.as_deref()?,
            Some(false) => style.after_pseudo.as_deref()?,
            None => style,
        };
        timeline.transitions.get(&(node, pseudo))?.keyframes(sequence, base, |style, name| {
            self.computed_style_values(style, None).remove(name)
        })
    }
}
