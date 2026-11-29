use super::*;

pub struct ScrollTimelineMetrics {
    pub source: NodeId,
    font: f32,
    root: f32,
    viewport: (f32, f32),
    pub offset: f32,
    pub extent: f32,
    pub cover: (f32, f32),
    pub crossing: (f32, f32),
}

impl ScrollTimelineMetrics {
    fn range(&self, name: &str) -> Option<(f32, f32)> {
        let (start, end) = self.cover;
        let (entry_end, exit_start) = self.crossing;
        let inside = (entry_end.min(exit_start), entry_end.max(exit_start));
        Some(match name {
            "normal" | "cover" => self.cover,
            "scroll" => (0., self.extent),
            "contain" => inside,
            "entry" => (start, inside.0),
            "exit" => (inside.1, end),
            "entry-crossing" => (start, entry_end),
            "exit-crossing" => (exit_start, end),
            _ => return None,
        })
    }

    pub fn percentage(&self, value: f32) -> Option<f64> {
        let length = self.cover.1 - self.cover.0;
        (length > 0.).then(|| (f64::from(value) - f64::from(self.cover.0)) * 100. / f64::from(length))
    }

    pub fn attachment(&self, start: &str, end: &str) -> Option<((f64, f64), (bool, bool))> {
        let start = self.boundary(start, false)?;
        let end = self.boundary(end, true)?;
        // A scroll position rounds to the nearest CSS pixel at a scroll boundary.
        let half_pixel = 0.5;
        Some(((self.percentage(start).unwrap_or(0.), self.percentage(end).unwrap_or(100.)),
            (start <= half_pixel, end >= self.extent - half_pixel)))
    }

    fn boundary(&self, text: &str, end: bool) -> Option<f32> {
        let tokens = crate::style::split_ws_paren(text);
        let first = *tokens.first()?;
        let (range, length) = if let Some(range) = self.range(first) {
            (range, tokens.get(1).copied())
        } else { (self.cover, Some(first)) };
        let offset = if let Some(value) = length {
            crate::style::resolve_contextual_length(value, self.font, self.root, self.viewport.0 / 100., self.viewport.1 / 100., range.1 - range.0)?
        } else if end { range.1 - range.0 } else { 0. };
        Some(range.0 + offset)
    }
}

impl PreparedRender {
    pub fn scroll_timeline_metrics(&self, target: NodeId, root: NodeId, view: bool, axis: &str,
        inset: [&str; 2], scroll: &ResolvedScrollState) -> Option<ScrollTimelineMetrics> {
        let owner = if view {
            self.scroll_tree.movement_owner.get(target.index()).copied().flatten()?
        } else if target == root {
            crate::dom::ScrollId::ROOT
        } else {
            self.scroll_tree.node_container.get(target.index()).copied().flatten()?
        };
        let container = &self.scroll_tree.containers[owner.index()];
        let source = container.node.unwrap_or(root);
        let style = self.layout.styles.get(&source)?;
        let writing = style.writing_mode.unwrap_or_default();
        let horizontal = match axis {
            "x" => true, "y" => false,
            "inline" => writing == crate::WritingMode::HorizontalTb,
            "block" => writing != crate::WritingMode::HorizontalTb,
            _ => return None,
        };
        let along = |pair: (f32, f32)| if horizontal { pair.0 } else { pair.1 };
        let offset = along(*scroll.container_offsets.get(owner.index())?).abs();
        let extent = along(container.max_offset).abs();
        let mut metrics = ScrollTimelineMetrics { source, font: style.font_size.unwrap_or(16.), root: self.root_font_size, viewport: self.viewport, offset, extent, cover: (0., extent), crossing: (0., extent) };
        if view {
            let subject = self.layout.rects.get(&target)?;
            let origin = if container.node.is_some() {
                let port = self.layout.rects.get(&source)?;
                along((port.x + style.border.left, port.y + style.border.top))
            } else { 0. };
            let client = along(container.client_size);
            let size = along((subject.width, subject.height));
            let position = along((subject.x, subject.y)) - origin - along(container.physical_origin);
            let (rx, ry) = writing.reversed_axes(style.direction == Some(taffy::Direction::Rtl));
            let position = if (horizontal && rx) || (!horizontal && ry) { client - position - size } else { position };
            let subject_style = self.layout.styles.get(&target)?;
            let resolve = |text: &str| {
                if text == "auto" { return Some(0.); }
                crate::style::resolve_contextual_length(text, subject_style.font_size.unwrap_or(16.),
                    self.root_font_size, self.viewport.0 / 100., self.viewport.1 / 100., client)
            };
            let start_edge = resolve(inset[0])?;
            let end_edge = client - resolve(inset[1])?;
            metrics.cover = (position - end_edge, position + size - start_edge);
            metrics.crossing = (position + size - end_edge, position - start_edge);
        }
        Some(metrics)
    }
}
