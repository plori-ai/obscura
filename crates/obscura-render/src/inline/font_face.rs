use super::*;

#[derive(Clone, Default, Eq, Hash, PartialEq)]
pub(crate) struct Descriptors {
    features: Vec<([u8; 4], u32)>,
    metrics: [Option<u32>; 3],
    pub width: Option<[u32; 2]>,
    pub slant: Option<[u32; 2]>,
}

fn range(value: &str, parse: impl Fn(&str) -> Option<f32>) -> Option<[u32; 2]> {
    let mut parts = value.split_whitespace();
    let start = parse(parts.next()?)?;
    let end = parts.next().map_or(Some(start), parse)?;
    (parts.next().is_none() && start.is_finite() && end.is_finite() && start <= end)
        .then_some([start.to_bits(), end.to_bits()])
}

impl Descriptors {
    pub(crate) fn parse(face: &str) -> Option<Arc<Self>> {
        let value = |name| crate::paint::font_face_declaration(face, name);
        let slant = value("font-style").and_then(|s| {
            let mut words = s.split_whitespace();
            match words.next()? {
                "normal" => Some([0.0f32.to_bits(); 2]),
                "oblique" => {
                    let args = s.trim().get("oblique".len()..)?.trim();
                    if args.is_empty() { Some([14.0f32.to_bits(); 2]) } else { range(args, crate::style::parse_css_angle) }
                }
                _ => None,
            }
        });
        let result = Self {
            features: value("font-feature-settings").and_then(crate::fonts::tags).into_iter().flatten().collect(),
            metrics: ["ascent-override", "descent-override", "line-gap-override"].map(|key|
                value(key).and_then(crate::color::opacity).filter(|(n, percent)| *percent && *n >= 0.0).map(|(n, _)| n.to_bits())),
            width: value("font-width").or_else(|| value("font-stretch")).and_then(|s| range(s, crate::fonts::width)),
            slant,
        };
        (result != Self::default()).then(|| Arc::new(result))
    }

    pub(super) fn metrics(&self, mut metrics: FaceMetrics) -> FaceMetrics {
        for (target, px) in [&mut metrics.ascent, &mut metrics.descent, &mut metrics.line_gap].into_iter().zip(self.metrics) {
            if let Some(ratio) = px { *target = f32::from_bits(ratio) * metrics.units_per_em; }
        }
        metrics
    }

    pub(super) fn features(&self, element: Option<Arc<FontFeatures>>) -> Option<Arc<FontFeatures>> {
        if self.features.is_empty() { return element; }
        let mut features = FontFeatures::new();
        for (tag, value) in &self.features { features.set(cosmic_text::FeatureTag::new(tag), *value); }
        if let Some(element) = element {
            features.features.extend(element.features.iter().copied());
            if element.language.is_some() { features.language = element.language.clone(); }
        }
        Some(Arc::new(features))
    }
}
