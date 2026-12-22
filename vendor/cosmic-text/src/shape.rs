// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(clippy::too_many_arguments)]

use alloc::sync::Arc;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
use core::cmp::{max, min};
use core::fmt;
use core::mem;
use core::ops::Range;
use unicode_linebreak::{break_property, linebreaks, BreakClass};
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) mod justification;
use justification::{opportunity, Edge};

use crate::fallback::FontFallbackIter;
use crate::{
    math, Align, AttrsList, CacheKeyFlags, Color, CssLineBreak, CssOverflowWrap, CssWordBreak,
    Font, FontSystem, GlyphRendering, LayoutGlyph, LayoutLine, Metrics, Wrap,
};

/// The shaping strategy of some text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shaping {
    /// Basic shaping with no font fallback.
    ///
    /// This shaping strategy is very cheap, but it will not display complex
    /// scripts properly nor try to find missing glyphs in your system fonts.
    ///
    /// You should use this strategy when you have complete control of the text
    /// and the font you are displaying in your application.
    #[cfg(feature = "swash")]
    Basic,
    /// Advanced text shaping and font fallback.
    ///
    /// You will need to enable this strategy if the text contains a complex
    /// script, the font used needs it, and/or multiple fonts in your system
    /// may be needed to display all of the glyphs.
    Advanced,
}

impl Shaping {
    fn run(
        self,
        glyphs: &mut Vec<ShapeGlyph>,
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        start_run: usize,
        end_run: usize,
        span_rtl: bool,
    ) {
        match self {
            #[cfg(feature = "swash")]
            Self::Basic => shape_skip(font_system, glyphs, line, attrs_list, start_run, end_run),
            #[cfg(not(feature = "shape-run-cache"))]
            Self::Advanced => shape_run(
                glyphs,
                font_system,
                line,
                attrs_list,
                start_run,
                end_run,
                span_rtl,
            ),
            #[cfg(feature = "shape-run-cache")]
            Self::Advanced => shape_run_cached(
                glyphs,
                font_system,
                line,
                attrs_list,
                start_run,
                end_run,
                span_rtl,
            ),
        }
    }
}

/// A set of buffers containing allocations for shaped text.
#[derive(Default)]
pub struct ShapeBuffer {
    /// Buffer for holding unicode text.
    rustybuzz_buffer: Option<rustybuzz::UnicodeBuffer>,

    shape_plans: Vec<CachedShapePlan>,

    /// Temporary buffers for scripts.
    scripts: Vec<Script>,

    /// Buffer for shape spans.
    spans: Vec<ShapeSpan>,

    /// Buffer for shape words.
    words: Vec<ShapeWord>,

    /// Buffers for visual lines.
    visual_lines: Vec<VisualLine>,
    cached_visual_lines: Vec<VisualLine>,

    /// Buffer for sets of layout glyphs.
    glyph_sets: Vec<Vec<LayoutGlyph>>,
}

const SHAPE_PLAN_CACHE_LIMIT: usize = 32;
const SHAPE_PLAN_FEATURE_LIMIT: usize = 16;

struct CachedShapePlan {
    font: Arc<Font>,
    direction: rustybuzz::Direction,
    script: rustybuzz::Script,
    language: Option<rustybuzz::Language>,
    features: Vec<rustybuzz::Feature>,
    plan: rustybuzz::ShapePlan,
}

impl ShapeBuffer {
    fn cached_shape_plan(
        &mut self,
        font: &Arc<Font>,
        direction: rustybuzz::Direction,
        script: rustybuzz::Script,
        language: Option<rustybuzz::Language>,
        features: &[rustybuzz::Feature],
    ) -> &rustybuzz::ShapePlan {
        if let Some(index) = self.shape_plans.iter().position(|cached| {
            Arc::ptr_eq(&cached.font, font)
                && cached.direction == direction
                && cached.script == script
                && cached.language == language
                && cached.features == features
        }) {
            return &self.shape_plans[index].plan;
        }
        let plan = rustybuzz::ShapePlan::new(
            font.rustybuzz(), direction, Some(script), language.as_ref(), features,
        );
        // Font IDs can be reused after a database change. Retaining the exact
        // immutable Font prevents a cached plan from matching a different face.
        // Bound both retained plans and their feature lists for arbitrary text.
        if self.shape_plans.len() == SHAPE_PLAN_CACHE_LIMIT {
            self.shape_plans.remove(0);
        }
        self.shape_plans.push(CachedShapePlan {
            font: Arc::clone(font), direction, script, language,
            features: features.to_vec(), plan,
        });
        &self.shape_plans.last().expect("inserted shape plan").plan
    }
}

impl fmt::Debug for ShapeBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad("ShapeBuffer { .. }")
    }
}

#[inline]
fn is_cursive_script(script: Script) -> bool {
    matches!(
        script,
        Script::Arabic
            | Script::Hanifi_Rohingya
            | Script::Mandaic
            | Script::Mongolian
            | Script::Nko
            | Script::Phags_Pa
            | Script::Syriac
    )
}

#[inline]
fn cluster_allows_letter_spacing(line: &str, cluster_start: usize) -> bool {
    line[cluster_start..]
        .chars()
        .next()
        .map_or(true, |base| base != '\u{ad}' && !is_cursive_script(base.script()))
}

struct FallbackContext {
    run: Range<usize>,
    synthetic_bold: bool,
}

fn shape_fallback(
    scratch: &mut ShapeBuffer,
    glyphs: &mut Vec<ShapeGlyph>,
    font: &Arc<Font>,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
    span_rtl: bool,
    rendering: GlyphRendering,
    context: Option<FallbackContext>,
) -> Vec<usize> {
    let run = &line[start_run..end_run];

    let attrs = attrs_list.span_at(start_run);
    let rendering = rendering.with_geometric_precision(attrs.cache_key_flags.contains(CacheKeyFlags::GEOMETRIC_PRECISION));
    let rendering_flags = rendering.cache_key_flags();
    // A Font owns Rustybuzz's default face, which must remain immutable because
    // it is shared by every span using that font. Clone only when a span
    // requests non-default variation coordinates, then use the varied face for
    // metrics, plan construction, and shaping so advances and glyph selection
    // are derived from the same instance.
    let varied_face = if !font.rustybuzz().is_variable()
        || (attrs.font_variations.is_empty()
            && attrs.font_weight_axis_opt.is_none()
            && attrs.font_optical_size_opt.is_none()
            && !attrs.font_italic_axis)
    {
        None
    } else {
        let mut face = font.rustybuzz().clone();
        if let Some(value) = attrs
            .font_weight_axis_opt
            .map(|value| value.0)
            .filter(|value| value.is_finite())
        {
            let _ = face.set_variation(rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value);
        }
        if let Some(value) = attrs
            .font_optical_size_opt
            .map(|value| value.0)
            .filter(|value| value.is_finite())
        {
            let _ = face.set_variation(rustybuzz::ttf_parser::Tag::from_bytes(b"opsz"), value);
        }
        if attrs.font_italic_axis {
            let italic = rustybuzz::ttf_parser::Tag::from_bytes(b"ital");
            if face
                .variation_axes()
                .into_iter()
                .any(|axis| axis.tag == italic)
            {
                let _ = face.set_variation(italic, 1.0);
            } else {
                let _ = face.set_variation(rustybuzz::ttf_parser::Tag::from_bytes(b"slnt"), -14.0);
            }
        }
        for variation in attrs
            .font_variations
            .iter()
            .filter(|variation| variation.value.0.is_finite())
        {
            let _ = face.set_variation(
                rustybuzz::ttf_parser::Tag::from_bytes(variation.tag.as_bytes()),
                variation.value.0,
            );
        }
        Some(face)
    };
    let face = varied_face.as_ref().unwrap_or_else(|| font.rustybuzz());

    let font_scale = face.units_per_em() as f32;
    let ascent = face.ascender() as f32 / font_scale;
    let descent = -face.descender() as f32 / font_scale;

    let mut buffer = scratch.rustybuzz_buffer.take().unwrap_or_default();
    buffer.set_direction(if span_rtl {
        rustybuzz::Direction::RightToLeft
    } else {
        rustybuzz::Direction::LeftToRight
    });
    if run.contains('\t') {
        // Push string to buffer, replacing tabs with spaces
        //TODO: Find a way to do this with minimal allocating, calling
        // UnicodeBuffer::push_str multiple times causes issues and
        // UnicodeBuffer::add resizes the buffer with every character
        buffer.push_str(&run.replace('\t', " "));
    } else {
        buffer.push_str(run);
    }
    if let Some(context) = &context {
        buffer.set_pre_context(&line[context.run.start..start_run]);
        buffer.set_post_context(&line[end_run..context.run.end]);
        let script = |text: &str| {
            text.chars().map(|ch| ch.script())
                .find(|script| !matches!(script, Script::Common | Script::Inherited | Script::Unknown))
        };
        if let Some(script) = script(run).or_else(|| script(&line[context.run.clone()])) {
            if let Ok(script) = script.short_name().parse::<rustybuzz::Script>() {
                buffer.set_script(script);
            }
        }
    }
    if let Some(language) = &attrs.font_features.language {
        buffer.set_language(language.clone());
    }
    buffer.guess_segment_properties();

    let rtl = matches!(buffer.direction(), rustybuzz::Direction::RightToLeft);
    assert_eq!(rtl, span_rtl);

    let mut rb_font_features = Vec::new();

    // Convert attrs::Feature to rustybuzz::Feature
    for feature in &attrs.font_features.features {
        rb_font_features.push(rustybuzz::Feature::new(
            rustybuzz::ttf_parser::Tag::from_bytes(feature.tag.as_bytes()),
            feature.value,
            0..usize::MAX,
        ));
    }

    // Plans depend on face coordinates as well as segment properties. Cache
    // only the Font's immutable default face; per-span variable coordinates
    // keep their existing plan construction and shaping behavior.
    let uncached_plan;
    let shape_plan = if varied_face.is_none() && rb_font_features.len() <= SHAPE_PLAN_FEATURE_LIMIT {
        scratch.cached_shape_plan(
            font, buffer.direction(), buffer.script(), buffer.language(), &rb_font_features,
        )
    } else {
        uncached_plan = rustybuzz::ShapePlan::new(
            face, buffer.direction(), Some(buffer.script()),
            buffer.language().as_ref(), &rb_font_features,
        );
        &uncached_plan
    };
    let glyph_buffer = rustybuzz::shape_with_plan(face, shape_plan, buffer);
    let glyph_infos = glyph_buffer.glyph_infos();
    let glyph_positions = glyph_buffer.glyph_positions();

    let mut missing = Vec::new();
    glyphs.reserve(glyph_infos.len());
    let glyph_start = glyphs.len();
    for (glyph_index, (info, pos)) in glyph_infos.iter().zip(glyph_positions.iter()).enumerate() {
        let start_glyph = start_run + info.cluster as usize;

        if info.glyph_id == 0 {
            missing.push(start_glyph);
        }

        let attrs = attrs_list.span_at(start_glyph);
        let mut cache_key_flags = attrs.cache_key_flags
            - (CacheKeyFlags::GEOMETRIC_PRECISION | CacheKeyFlags::DISABLE_BOLD_SYNTHESIS);
        if let Some(context) = &context {
            cache_key_flags.set(CacheKeyFlags::FAKE_BOLD, context.synthetic_bold
                && !attrs.cache_key_flags.contains(CacheKeyFlags::DISABLE_BOLD_SYNTHESIS));
        } else if attrs.font_id_opt != Some(font.id()) {
            cache_key_flags.remove(CacheKeyFlags::FAKE_BOLD);
        }
        // Rustybuzz can emit several glyphs for one character cluster (for
        // example a base plus combining marks). Apply tracking once, after the
        // final glyph in Rustybuzz's cluster order, instead of once per glyph.
        //
        // ShapeSpan reverses every word's glyphs for an overall RTL line. The
        // final glyph here therefore becomes the first stored glyph there,
        // which puts the added advance on the physical right of both LTR and
        // RTL clusters without separating a base from its marks.
        let letter_spacing = match attrs.letter_spacing_opt {
            Some(spacing) if spacing.0 != 0.0 => {
                let cluster_end = glyph_infos
                    .get(glyph_index + 1)
                    .map_or(true, |next| next.cluster != info.cluster);
                if cluster_end && cluster_allows_letter_spacing(line, start_glyph) {
                    spacing.0
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let word_spacing = attrs.word_spacing_opt.map_or(0.0, |spacing| {
            let cluster_end = glyph_infos.get(glyph_index + 1)
                .map_or(true, |next| next.cluster != info.cluster);
            if cluster_end && matches!(line[start_glyph..].chars().next(), Some(' ' | '\u{00a0}')) {
                spacing.0
            } else {
                0.0
            }
        });
        let mut advance = pos.x_advance as f32 / font_scale;
        let mut x_offset = pos.x_offset as f32 / font_scale;
        let mut y_offset = pos.y_offset as f32 / font_scale;
        let mut line_extents = None;
        let mut fitted_advance = None;
        if let Some(size) = attrs.metrics_opt.map(|metrics| Metrics::from(metrics).font_size).filter(|&size| size > 0.0) {
            if pos.x_advance != 0 {
                let nominal = face.glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(info.glyph_id as u16))
                    .unwrap_or_default() as f32 / font_scale;
                let scaler = nominal * font.scaler_ppem(size);
                let base = rendering.advance(nominal * size, || Some(math::roundf(scaler * 64.0) / 64.0));
                let pixels = rendering.shaped_advance(base, (advance - nominal) * size);
                fitted_advance = Some(pixels + size * (letter_spacing + word_spacing));
                advance = pixels / size;
            }
            x_offset = rendering.offset(x_offset * size) / size;
            y_offset = rendering.offset(y_offset * size) / size;
        }
        if let (Some(strut), Some(metrics)) = (attrs.css_font_metrics, attrs.metrics_opt) {
            let metrics = Metrics::from(metrics);
            let size = metrics.font_size;
            if size > 0.0 {
                let mut above = strut.baseline as f32;
                let mut below = metrics.line_height - above;
                if strut.normal_line_height && Some(font.id()) != attrs.font_id_opt {
                    let gap = math::roundf(face.line_gap() as f32 * size / font_scale);
                    let before = math::floorf(gap * 0.5);
                    above = above.max(math::roundf(ascent * size) + before);
                    below = below.max(math::roundf(descent * size) + gap - before);
                }
                line_extents = Some((above, below));
            }
        }
        let x_advance = advance + letter_spacing + word_spacing;
        if let Some(metrics) = attrs.metrics_opt.filter(|_| attrs.baseline_shift.0 != 0.0) {
            let size = Metrics::from(metrics).font_size;
            if size > 0.0 {
                y_offset += attrs.baseline_shift.0 / size;
                if let Some((above, below)) = line_extents.as_mut() {
                    *above += attrs.baseline_shift.0;
                    *below -= attrs.baseline_shift.0;
                }
            }
        }
        let y_advance = pos.y_advance as f32 / font_scale;


        glyphs.push(ShapeGlyph {
            character: line[start_glyph..].chars().next().unwrap_or_default(),
            fitted_advance,
            line_extents,
            start: start_glyph,
            end: end_run, // Set later
            x_advance,
            y_advance,
            x_offset,
            y_offset,
            ascent,
            descent,
            font_monospace_em_width: font.monospace_em_width(),
            font_id: font.id(),
            glyph_id: info.glyph_id.try_into().expect("failed to cast glyph ID"),
            font_is_variable: face.is_variable(),
            font_weight_axis_opt: attrs.font_weight_axis_opt.map(|value| value.0),
            font_optical_size_opt: attrs.font_optical_size_opt.map(|value| value.0),
            font_italic_axis: attrs.font_italic_axis,
            //TODO: color should not be related to shaping
            color_opt: attrs.color_opt,
            metadata: attrs.metadata,
            cache_key_flags: cache_key_flags | rendering_flags,
            metrics_opt: attrs.metrics_opt.map(|x| x.into()),
        });
    }

    // Adjust end of glyphs
    if rtl {
        for i in glyph_start + 1..glyphs.len() {
            let next_start = glyphs[i - 1].start;
            let next_end = glyphs[i - 1].end;
            let prev = &mut glyphs[i];
            if prev.start == next_start {
                prev.end = next_end;
            } else {
                prev.end = next_start;
            }
        }
    } else {
        for i in (glyph_start + 1..glyphs.len()).rev() {
            let next_start = glyphs[i].start;
            let next_end = glyphs[i].end;
            let prev = &mut glyphs[i - 1];
            if prev.start == next_start {
                prev.end = next_end;
            } else {
                prev.end = next_start;
            }
        }
    }

    // Restore the buffer to save an allocation.
    scratch.rustybuzz_buffer = Some(glyph_buffer.clear());

    missing
}

#[cfg(feature = "std")]
fn shape_character_fallbacks(
    glyphs: &mut Vec<ShapeGlyph>,
    glyph_start: usize,
    missing: &mut Vec<usize>,
    font_system: &mut FontSystem,
    line: &str,
    attrs_list: &AttrsList,
    run: Range<usize>,
    span_rtl: bool,
) {
    let attrs = attrs_list.get_span(run.start);
    let size = attrs.metrics_opt.map_or(0.0, |metrics| Metrics::from(metrics).font_size);
    let named: Vec<_> = attrs.named_fallbacks.as_deref().unwrap_or_default().iter()
        .filter_map(|fallback| {
            let font = font_system.get_font(fallback.font_id)?;
            let rendering = font_system.glyph_rendering(fallback.font_id, size);
            Some((font, rendering, fallback.synthetic_bold))
        }).collect();
    let mut ranges = Vec::<(Range<usize>, Range<usize>, Arc<Font>, GlyphRendering, bool)>::new();
    let mut start = glyph_start;
    while start < glyphs.len() {
        let glyph = &glyphs[start];
        let end = start + glyphs[start..].iter().take_while(|candidate| candidate.start == glyph.start).count();
        if glyphs[start..end].iter().any(|glyph| glyph.glyph_id == 0) {
            let fallback = named.iter().find(|(font, _, _)| {
                font.id() != glyph.font_id && font.rustybuzz().glyph_index(glyph.character).is_some_and(|id| id.0 != 0)
            }).cloned().or_else(|| {
                let (font, rendering, weight) = font_system.character_fallback(glyph.character)?;
                let desired = attrs.weight.0;
                let synthesize = desired >= 600 && weight < 600
                    && !font.rustybuzz().variation_axes().into_iter().any(|axis| {
                        axis.tag == rustybuzz::ttf_parser::Tag::from_bytes(b"wght") && axis.max_value >= f32::from(desired)
                    });
                Some((font, rendering, synthesize))
            });
            if let Some((font, rendering, synthetic_bold)) = fallback {
                let previous = ranges.last_mut().filter(|(indices, bytes, previous, _, _)| {
                    indices.end == start && previous.id() == font.id()
                        && (bytes.end == glyph.start || bytes.start == glyph.end)
                });
                if let Some((indices, bytes, ..)) = previous {
                    indices.end = end;
                    bytes.start = bytes.start.min(glyph.start);
                    bytes.end = bytes.end.max(glyph.end);
                } else {
                    ranges.push((start..end, glyph.start..glyph.end, font, rendering, synthetic_bold));
                }
            }
        }
        start = end;
    }

    let mut replacement = Vec::new();
    for (indices, bytes, font, rendering, synthetic_bold) in ranges.into_iter().rev() {
        let context = FallbackContext { run: run.clone(), synthetic_bold };
        replacement.clear();
        if shape_fallback(&mut font_system.shape_buffer, &mut replacement, &font, line,
            attrs_list, bytes.start, bytes.end, span_rtl, rendering, Some(context)).is_empty()
        {
            glyphs.splice(indices, replacement.drain(..));
        }
    }
    missing.clear();
    missing.extend(glyphs[glyph_start..].iter().filter(|glyph| glyph.glyph_id == 0).map(|glyph| glyph.start));
}

fn shape_run(
    glyphs: &mut Vec<ShapeGlyph>,
    font_system: &mut FontSystem,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
    span_rtl: bool,
) {
    // Re-use the previous script buffer if possible.
    let mut scripts = {
        let mut scripts = mem::take(&mut font_system.shape_buffer.scripts);
        scripts.clear();
        scripts
    };
    for c in line[start_run..end_run].chars() {
        match c.script() {
            Script::Common | Script::Inherited | Script::Latin | Script::Unknown => (),
            script => {
                if !scripts.contains(&script) {
                    scripts.push(script);
                }
            }
        }
    }

    log::trace!("      Run {:?}: '{}'", &scripts, &line[start_run..end_run],);

    let attrs = attrs_list.get_span(start_run);

    // A higher-level CSS matcher may already have selected an exact
    // @font-face resource. Load it before constructing the ordinary family
    // fallback iterator so sibling resources with identical internal
    // metadata cannot replace it.
    let selected_font = attrs
        .font_id_opt
        .and_then(|font_id| font_system.get_font(font_id));
    let fonts = font_system.get_font_matches(&attrs);

    let default_families = [&attrs.family];
    let mut font_iter = FontFallbackIter::new(
        font_system,
        &fonts,
        attrs.font_id_opt,
        &default_families,
        &scripts,
        &line[start_run..end_run],
    );

    let font = selected_font
        .or_else(|| font_iter.next())
        .expect("no default font found");

    let size = attrs.metrics_opt.map_or(0.0, |metrics| Metrics::from(metrics).font_size);
    let glyph_start = glyphs.len();
    let mut missing = {
        let rendering = font_iter.glyph_rendering(font.id(), size);
        let scratch = font_iter.shape_caches();
        shape_fallback(
            scratch, glyphs, &font, line, attrs_list, start_run, end_run, span_rtl, rendering, None,
        )
    };

    #[cfg(feature = "std")]
    if !missing.is_empty() && (attrs.named_fallbacks.is_some() || font_iter.font_system().has_character_fallback()) {
        shape_character_fallbacks(glyphs, glyph_start, &mut missing, font_iter.font_system(),
            line, attrs_list, start_run..end_run, span_rtl);
    }

    //TODO: improve performance!
    while !missing.is_empty() {
        let font = match font_iter.next() {
            Some(some) => some,
            None => break,
        };

        log::trace!(
            "Evaluating fallback with font '{}'",
            font_iter.face_name(font.id())
        );
        let mut fb_glyphs = Vec::new();
        let rendering = font_iter.glyph_rendering(font.id(), size);
        let scratch = font_iter.shape_caches();
        let fb_missing = shape_fallback(
            scratch,
            &mut fb_glyphs,
            &font,
            line,
            attrs_list,
            start_run,
            end_run,
            span_rtl,
            rendering,
            None,
        );

        // Insert all matching glyphs
        let mut fb_i = 0;
        while fb_i < fb_glyphs.len() {
            let start = fb_glyphs[fb_i].start;
            let end = fb_glyphs[fb_i].end;

            // Skip clusters that are not missing, or where the fallback font is missing
            if !missing.contains(&start) || fb_missing.contains(&start) {
                fb_i += 1;
                continue;
            }

            let mut missing_i = 0;
            while missing_i < missing.len() {
                if missing[missing_i] >= start && missing[missing_i] < end {
                    // println!("No longer missing {}", missing[missing_i]);
                    missing.remove(missing_i);
                } else {
                    missing_i += 1;
                }
            }

            // Find prior glyphs
            let mut i = glyph_start;
            while i < glyphs.len() {
                if glyphs[i].start >= start && glyphs[i].end <= end {
                    break;
                } else {
                    i += 1;
                }
            }

            // Remove prior glyphs
            while i < glyphs.len() {
                if glyphs[i].start >= start && glyphs[i].end <= end {
                    let _glyph = glyphs.remove(i);
                    // log::trace!("Removed {},{} from {}", _glyph.start, _glyph.end, i);
                } else {
                    break;
                }
            }

            while fb_i < fb_glyphs.len() {
                if fb_glyphs[fb_i].start >= start && fb_glyphs[fb_i].end <= end {
                    let fb_glyph = fb_glyphs.remove(fb_i);
                    // log::trace!("Insert {},{} from font {} at {}", fb_glyph.start, fb_glyph.end, font_i, i);
                    glyphs.insert(i, fb_glyph);
                    i += 1;
                } else {
                    break;
                }
            }
        }
    }

    // Debug missing font fallbacks
    font_iter.check_missing(&line[start_run..end_run]);

    /*
    for glyph in glyphs.iter() {
        log::trace!("'{}': {}, {}, {}, {}", &line[glyph.start..glyph.end], glyph.x_advance, glyph.y_advance, glyph.x_offset, glyph.y_offset);
    }
    */

    // Restore the scripts buffer.
    font_system.shape_buffer.scripts = scripts;
}

#[cfg(feature = "shape-run-cache")]
fn shape_run_cached(
    glyphs: &mut Vec<ShapeGlyph>,
    font_system: &mut FontSystem,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
    span_rtl: bool,
) {
    use crate::ShapeRunKey;

    // ShapeRunKey is public and has no direction field. Only memoize LTR
    // shaping so existing key construction stays source-compatible and RTL
    // runs cannot collide with a previously cached LTR run.
    if span_rtl || end_run - start_run > crate::shape_run_cache::MAX_RUN_BYTES {
        shape_run(glyphs, font_system, line, attrs_list, start_run, end_run, span_rtl);
        return;
    }
    let run_range = start_run..end_run;
    let mut key = ShapeRunKey {
        text: line[run_range.clone()].to_string(),
        default_attrs: attrs_list.defaults.clone(),
        attrs_spans: Vec::new(),
    };
    for (attrs_range, attrs) in attrs_list.spans.overlapping(&run_range) {
        if attrs == &key.default_attrs {
            // Skip if attrs matches default attrs
            continue;
        }
        let start = max(attrs_range.start, start_run).saturating_sub(start_run);
        let end = min(attrs_range.end, end_run).saturating_sub(start_run);
        if end > start {
            if key.attrs_spans.len() == crate::shape_run_cache::MAX_RUN_SPANS {
                shape_run(glyphs, font_system, line, attrs_list, start_run, end_run, span_rtl);
                return;
            }
            let range = start..end;
            key.attrs_spans.push((range, attrs.clone()));
        }
    }
    if !key.is_cacheable() {
        shape_run(glyphs, font_system, line, attrs_list, start_run, end_run, span_rtl);
        return;
    }
    if let Some(cache_glyphs) = font_system.shape_run_cache.get(&key) {
        for mut glyph in cache_glyphs.iter().cloned() {
            // Adjust glyph start and end to match run position
            glyph.start += start_run;
            glyph.end += start_run;
            glyphs.push(glyph);
        }
        return;
    }

    // Fill in cache if not already set
    let mut cache_glyphs = Vec::new();
    shape_run(
        &mut cache_glyphs,
        font_system,
        line,
        attrs_list,
        start_run,
        end_run,
        span_rtl,
    );
    glyphs.extend_from_slice(&cache_glyphs);
    for glyph in cache_glyphs.iter_mut() {
        // Adjust glyph start and end to remove run position
        glyph.start -= start_run;
        glyph.end -= start_run;
    }
    font_system.shape_run_cache.insert(key, cache_glyphs);
}

#[cfg(feature = "swash")]
fn shape_skip(
    font_system: &mut FontSystem,
    glyphs: &mut Vec<ShapeGlyph>,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
) {
    let attrs = attrs_list.get_span(start_run);
    let selected_font = attrs
        .font_id_opt
        .and_then(|font_id| font_system.get_font(font_id));
    let fonts = font_system.get_font_matches(&attrs);

    let default_families = [&attrs.family];
    let mut font_iter = FontFallbackIter::new(
        font_system,
        &fonts,
        attrs.font_id_opt,
        &default_families,
        &[],
        "",
    );

    let font = selected_font
        .or_else(|| font_iter.next())
        .expect("no default font found");
    let font_id = font.id();
    let font_monospace_em_width = font.monospace_em_width();
    let font_is_variable = font.rustybuzz().is_variable();
    let font = font.as_swash();

    let charmap = font.charmap();
    let metrics = font.metrics(&[]);
    let glyph_metrics = font.glyph_metrics(&[]).scale(1.0);

    let ascent = metrics.ascent / f32::from(metrics.units_per_em);
    let descent = metrics.descent / f32::from(metrics.units_per_em);

    glyphs.extend(
        line[start_run..end_run]
            .char_indices()
            .map(|(chr_idx, codepoint)| {
                let glyph_id = charmap.map(codepoint);
                let glyph_attrs = attrs_list.span_at(start_run + chr_idx);
                let word_spacing = if matches!(codepoint, ' ' | '\u{00a0}') {
                    glyph_attrs.word_spacing_opt.map_or(0.0, |spacing| spacing.0)
                } else { 0.0 };
                let x_advance = word_spacing + glyph_metrics.advance_width(glyph_id)
                    + attrs.letter_spacing_opt.map_or(0.0, |spacing| spacing.0);

                ShapeGlyph {
                    character: codepoint,
                    fitted_advance: None,
                    line_extents: None,
                    start: chr_idx + start_run,
                    end: chr_idx + start_run + codepoint.len_utf8(),
                    x_advance,
                    y_advance: 0.0,
                    x_offset: 0.0,
                    y_offset: 0.0,
                    ascent,
                    descent,
                    font_monospace_em_width,
                    font_id,
                    glyph_id,
                    font_is_variable,
                    font_weight_axis_opt: glyph_attrs.font_weight_axis_opt.map(|value| value.0),
                    font_optical_size_opt: glyph_attrs.font_optical_size_opt.map(|value| value.0),
                    font_italic_axis: glyph_attrs.font_italic_axis,
                    color_opt: glyph_attrs.color_opt,
                    metadata: glyph_attrs.metadata,
                    cache_key_flags: glyph_attrs.cache_key_flags,
                    metrics_opt: glyph_attrs.metrics_opt.map(|x| x.into()),
                }
            }),
    );
}

/// A shaped glyph
#[derive(Clone, Debug)]
pub struct ShapeGlyph {
    character: char,
    fitted_advance: Option<f32>,
    line_extents: Option<(f32, f32)>,
    pub start: usize,
    pub end: usize,
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    pub ascent: f32,
    pub descent: f32,
    pub font_monospace_em_width: Option<f32>,
    pub font_id: fontdb::ID,
    pub glyph_id: u16,
    pub font_is_variable: bool,
    pub font_weight_axis_opt: Option<f32>,
    pub font_optical_size_opt: Option<f32>,
    pub font_italic_axis: bool,
    pub color_opt: Option<Color>,
    pub metadata: usize,
    pub cache_key_flags: CacheKeyFlags,
    pub metrics_opt: Option<Metrics>,
}

impl ShapeGlyph {
    fn layout(
        &self,
        font_size: f32,
        line_height_opt: Option<f32>,
        x: f32,
        y: f32,
        w: f32,
        level: unicode_bidi::Level,
    ) -> LayoutGlyph {
        LayoutGlyph {
            start: self.start,
            end: self.end,
            font_size,
            line_height_opt,
            font_id: self.font_id,
            glyph_id: self.glyph_id,
            font_is_variable: self.font_is_variable,
            font_weight_axis_opt: self.font_weight_axis_opt,
            font_optical_size_opt: self.font_optical_size_opt,
            font_italic_axis: self.font_italic_axis,
            x,
            y,
            w,
            level,
            x_offset: self.x_offset,
            y_offset: self.y_offset,
            color_opt: self.color_opt,
            metadata: self.metadata,
            cache_key_flags: self.cache_key_flags,
        }
    }

    /// Get the width of the [`ShapeGlyph`] in pixels, either using the provided font size
    /// or the [`ShapeGlyph::metrics_opt`] override.
    pub fn width(&self, font_size: f32) -> f32 {
        self.fitted_advance.unwrap_or_else(|| self.metrics_opt.map_or(font_size, |m| m.font_size) * self.x_advance)
    }
}

/// A shaped word (for word wrapping)
#[derive(Clone, Debug)]
pub struct ShapeWord {
    pub blank: bool,
    hanging_space: bool,
    pub glyphs: Vec<ShapeGlyph>,
    /// Additional ordinary soft-wrap positions inside this UAX#14 word.
    /// Values are glyph indices and therefore never split a shaped cluster.
    soft_breaks: Vec<usize>,
    /// Emergency positions used by constrained layout.
    emergency_breaks: Vec<usize>,
    /// Emergency positions that also contribute to min-content.
    min_content_breaks: Vec<usize>,
    /// Whether this word came from CSS-policy-bearing rich text. When false,
    /// cosmic-text's historical `WordOrGlyph` behavior remains unchanged.
    custom_line_breaks: bool,
}

impl ShapeWord {
    /// Creates an empty word.
    ///
    /// The returned word is in an invalid state until [`Self::build_in_buffer`] is called.
    pub(crate) fn empty() -> Self {
        Self {
            blank: true,
            hanging_space: false,
            glyphs: Vec::default(),
            soft_breaks: Vec::new(),
            emergency_breaks: Vec::new(),
            min_content_breaks: Vec::new(),
            custom_line_breaks: false,
        }
    }

    fn glyph_indices_for_offsets(&self, mut offsets: Vec<usize>) -> Vec<usize> {
        offsets.sort_unstable();
        offsets.dedup();
        (1..self.glyphs.len())
            .filter(|&index| {
                let before = &self.glyphs[index - 1];
                let after = &self.glyphs[index];
                let offset = if before.end <= after.start {
                    after.start
                } else if after.end <= before.start {
                    before.start
                } else {
                    return false;
                };
                offsets.binary_search(&offset).is_ok()
            })
            .collect()
    }

    fn set_line_breaks(
        &mut self,
        custom: bool,
        soft_offsets: impl Iterator<Item = usize>,
        emergency_offsets: impl Iterator<Item = usize>,
        min_content_offsets: impl Iterator<Item = usize>,
    ) {
        let soft_breaks = self.glyph_indices_for_offsets(soft_offsets.collect());
        let emergency_breaks = self.glyph_indices_for_offsets(emergency_offsets.collect());
        let min_content_breaks =
            self.glyph_indices_for_offsets(min_content_offsets.collect());
        self.custom_line_breaks = custom;
        self.soft_breaks = soft_breaks;
        self.emergency_breaks = emergency_breaks;
        self.min_content_breaks = min_content_breaks;
    }

    fn reverse_glyphs(&mut self) {
        self.glyphs.reverse();
        let len = self.glyphs.len();
        for breaks in [
            &mut self.soft_breaks,
            &mut self.emergency_breaks,
            &mut self.min_content_breaks,
        ] {
            for index in breaks.iter_mut() {
                *index = len.saturating_sub(*index);
            }
            breaks.sort_unstable();
        }
    }

    fn cluster_boundaries(&self) -> Vec<usize> {
        (1..self.glyphs.len())
            .filter(|&index| {
                let before = &self.glyphs[index - 1];
                let after = &self.glyphs[index];
                before.end <= after.start || after.end <= before.start
            })
            .collect()
    }

    fn break_indices(&self, wrap: Wrap, use_emergency: bool) -> Vec<usize> {
        if wrap == Wrap::Glyph || (!self.custom_line_breaks && use_emergency) {
            return self.cluster_boundaries();
        }
        let mut breaks = self.soft_breaks.clone();
        if use_emergency {
            let emergency = if wrap == Wrap::WordOrGlyphMinContent {
                &self.min_content_breaks
            } else {
                &self.emergency_breaks
            };
            breaks.extend(emergency.iter().copied());
            breaks.sort_unstable();
            breaks.dedup();
        }
        breaks
    }

    /// Shape a word into a set of glyphs.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        word_range: Range<usize>,
        level: unicode_bidi::Level,
        blank: bool,
        shaping: Shaping,
    ) -> Self {
        let mut empty = Self::empty();
        empty.build(
            font_system,
            line,
            attrs_list,
            word_range,
            level,
            blank,
            shaping,
        );
        empty
    }

    /// See [`Self::new`].
    ///
    /// Reuses as much of the pre-existing internal allocations as possible.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        word_range: Range<usize>,
        level: unicode_bidi::Level,
        blank: bool,
        shaping: Shaping,
    ) {
        let word = &line[word_range.clone()];

        log::trace!(
            "      Word{}: '{}'",
            if blank { " BLANK" } else { "" },
            word
        );

        let mut glyphs = mem::take(&mut self.glyphs);
        glyphs.clear();

        let span_rtl = level.is_rtl();

        let mut start_run = word_range.start;
        if let Some(attrs) = attrs_list.uniform_attrs(&word_range) {
            // Preserve the initial run boundary when the first span differs
            // from the line defaults.
            if !word.is_empty()
                && !core::ptr::eq(attrs, &attrs_list.defaults)
                && !attrs_list.defaults().compatible(&attrs.as_attrs())
            {
                shaping.run(
                    &mut glyphs,
                    font_system,
                    line,
                    attrs_list,
                    start_run,
                    start_run,
                    span_rtl,
                );
            }
        } else {
            let mut attrs = attrs_list.defaults();
            for (egc_i, _egc) in word.grapheme_indices(true) {
                let start_egc = word_range.start + egc_i;
                let attrs_egc = attrs_list.get_span(start_egc);
                if !attrs.compatible(&attrs_egc) {
                    shaping.run(
                        &mut glyphs,
                        font_system,
                        line,
                        attrs_list,
                        start_run,
                        start_egc,
                        span_rtl,
                    );
                    start_run = start_egc;
                    attrs = attrs_egc;
                }
            }
        }
        if start_run < word_range.end {
            shaping.run(
                &mut glyphs,
                font_system,
                line,
                attrs_list,
                start_run,
                word_range.end,
                span_rtl,
            );
        }

        self.glyphs = glyphs;
        self.reset(blank);
    }

    /// Takes the glyphs of `range` from a shaping of the whole span, so kerning and other
    /// contextual positioning across word boundaries stays as the shaper produced it.
    fn assign(&mut self, span: &ShapeWord, range: Range<usize>, blank: bool) {
        self.glyphs.clear();
        self.glyphs.extend(span.glyphs.iter().filter(|glyph| range.contains(&glyph.start)).cloned());
        self.reset(blank);
    }

    fn reset(&mut self, blank: bool) {
        self.blank = blank;
        self.hanging_space = false;
        self.soft_breaks.clear();
        self.emergency_breaks.clear();
        self.min_content_breaks.clear();
        self.custom_line_breaks = false;
    }

    /// Get the width of the [`ShapeWord`] in pixels, using the [`ShapeGlyph::width`] function.
    pub fn width(&self, font_size: f32) -> f32 {
        let mut width = 0.0;
        for glyph in self.glyphs.iter() {
            width += glyph.width(font_size);
        }
        width
    }
}

#[derive(Clone, Copy)]
struct GraphemeBreakData {
    end: usize,
    /// The unmodified UAX#14 class, used by `keep-all`.
    class: BreakClass,
    /// Blink's break-all iterator tailors a small number of characters before
    /// consulting its pair table. Keep that tailoring out of `keep-all`.
    break_all_class: BreakClass,
    vertical_line: bool,
    space: bool,
    iteration_mark: bool,
    east_asian_hyphen: bool,
    centered_punctuation: bool,
    fullwidth: bool,
    policy: Option<CssLineBreak>,
}

/// East Asian Width property F (Unicode EastAsianWidth.txt).
fn east_asian_fullwidth(ch: char) -> bool {
    matches!(ch, '\u{3000}' | '\u{ff01}'..='\u{ff60}' | '\u{ffe0}'..='\u{ffe6}')
}

fn breakable_space(ch: char) -> bool {
    ch.is_whitespace() && !matches!(break_property(ch as u32), BreakClass::NonBreakingGlue | BreakClass::WordJoiner)
}

fn grapheme_break_class(grapheme: &str) -> BreakClass {
    grapheme
        .chars()
        .map(|ch| break_property(ch as u32))
        .find(|class| {
            !matches!(
                class,
                BreakClass::CombiningMark | BreakClass::ZeroWidthJoiner
            )
        })
        .unwrap_or(BreakClass::CombiningMark)
}

/// Letter/number-like UAX#14 classes governed by `word-break`'s "within
/// words" rules. Complex-context scripts deliberately stay out of keep-all,
/// matching Blink's exemption for Southeast Asian dictionary breaking.
fn keep_all_word_class(class: BreakClass) -> bool {
    matches!(
        class,
        BreakClass::Alphabetic
            | BreakClass::Ambiguous
            | BreakClass::HebrewLetter
            | BreakClass::Numeric
            | BreakClass::Ideographic
            | BreakClass::ConditionalJapaneseStarter
            | BreakClass::HangulLvSyllable
            | BreakClass::HangulLvtSyllable
            | BreakClass::HangulLJamo
            | BreakClass::HangulVJamo
            | BreakClass::HangulTJamo
    )
}

/// CSS `break-all` adds opportunities between typographic letter units. The
/// surrounding UAX#14 iterator continues to own punctuation, emoji, spaces,
/// joiners, and mandatory breaks; this is the key distinction from terminal
/// style "break character" wrapping.
fn break_all_class(grapheme: &str, class: BreakClass) -> BreakClass {
    // Blink tailors PLUS SIGN to the alphabetic class for break-all.
    if grapheme == "+" {
        BreakClass::Alphabetic
    } else {
        class
    }
}

fn break_all_pair(before: GraphemeBreakData, after: GraphemeBreakData) -> bool {
    use BreakClass::{
        After, Alphabetic, Ambiguous, CloseParenthesis, ClosePunctuation, ComplexContext,
        Exclamation, HebrewLetter, Hyphen, InfixSeparator, Numeric, OpenPunctuation, Postfix,
        Prefix, Symbol,
    };

    let before_class = before.break_all_class;
    let after_class = after.break_all_class;
    let after_vertical_line = after_class == After && after.vertical_line;
    let al_like_after = matches!(
        after_class,
        Ambiguous
            | Alphabetic
            | Hyphen
            | Numeric
            | OpenPunctuation
            | Prefix
            | ComplexContext
            | HebrewLetter
    ) || after_vertical_line;
    match before_class {
        Ambiguous | Alphabetic | After | Numeric | ComplexContext | Symbol | HebrewLetter => {
            al_like_after
        }
        ClosePunctuation => {
            matches!(
                after_class,
                Ambiguous | Alphabetic | Hyphen | Numeric | Prefix | HebrewLetter
            ) || after_vertical_line
        }
        CloseParenthesis => {
            matches!(
                after_class,
                Ambiguous
                    | Alphabetic
                    | Hyphen
                    | Numeric
                    | Prefix
                    | ComplexContext
                    | HebrewLetter
            ) || after_vertical_line
        }
        Exclamation | Postfix => matches!(
            after_class,
            Ambiguous
                | Alphabetic
                | Hyphen
                | Numeric
                | Postfix
                | Prefix
                | HebrewLetter
        ) || after_vertical_line,
        InfixSeparator => {
            matches!(
                after_class,
                Ambiguous | Alphabetic | Hyphen | Numeric | HebrewLetter
            ) || after_vertical_line
        }
        Hyphen => after_class == Numeric,
        Prefix => after_class == Postfix,
        _ => false,
    }
}

fn blink_normal_break(
    normal_break: bool,
    before: GraphemeBreakData,
    after: GraphemeBreakData,
) -> bool {
    if !normal_break {
        return false;
    }

    // unicode-linebreak follows the default UAX#14 pair table, while Blink's
    // ICU iterator keeps ASCII solidus and vertical line inside ordinary word
    // runs (`a/b`, `a|b`). Blink's break-all tailoring then adds the narrower
    // opportunities explicitly. Keep this browser-specific adjustment behind
    // CssLineBreak so cosmic-text's existing non-browser behavior is stable.
    !(before.vertical_line
        || (before.class == BreakClass::Symbol && keep_all_word_class(after.class)))
}

struct CssBreakData {
    word_breaks: Vec<usize>,
    soft_breaks: Vec<usize>,
    emergency_breaks: Vec<usize>,
    min_content_breaks: Vec<usize>,
}

fn css_break_data(span: &str, span_start: usize, attrs_list: &AttrsList) -> CssBreakData {
    let mut normal_breaks = linebreaks(span).peekable();
    let uniform = attrs_list.uniform_attrs(&(span_start..span_start + span.len()));
    let mut graphemes = span
        .grapheme_indices(true)
        .map(|(start, grapheme)| {
            let class = grapheme_break_class(grapheme);
            let attrs = uniform.unwrap_or_else(|| attrs_list.span_at(span_start + start));
            GraphemeBreakData {
                end: start + grapheme.len(),
                class,
                break_all_class: break_all_class(grapheme, class),
                vertical_line: grapheme == "|",
                space: grapheme.chars().all(breakable_space),
                east_asian_hyphen: matches!(grapheme, "〜" | "゠" | "‐" | "–"),
                iteration_mark: matches!(grapheme, "々" | "〻" | "ゝ" | "ゞ" | "ヽ" | "ヾ"),
                centered_punctuation: matches!(grapheme, "・" | "：" | "；" | "･" | "‼" | "⁇" | "⁈" | "⁉" | "！" | "？"),
                fullwidth: grapheme.chars().all(east_asian_fullwidth),
                policy: attrs.css_line_break,
            }
        })
        .peekable();
    let mut data = CssBreakData {
        word_breaks: Vec::new(),
        soft_breaks: Vec::new(),
        emergency_breaks: Vec::new(),
        min_content_breaks: Vec::new(),
    };

    while let Some(before) = graphemes.next() {
        let Some(&after) = graphemes.peek() else {
            break;
        };
        let offset = before.end;
        let absolute = span_start + offset;
        // Ignore UAX #14 opportunities inside an extended grapheme cluster.
        while normal_breaks.next_if(|(end, _)| *end < offset).is_some() {}
        let normal_break = normal_breaks.next_if(|(end, _)| *end == offset).is_some();
        let Some(policy) = before.policy else {
            if normal_break {
                data.word_breaks.push(offset);
            }
            continue;
        };
        if !policy.wrap { continue; }
        if before.space && !policy.anywhere {
            if policy.spaces == crate::CssSpaceWrap::BreakSpaces { data.word_breaks.push(offset); continue; }
            if after.space && after.policy.is_some_and(|next| next.spaces == policy.spaces) { continue; }
        }
        if span[..offset].ends_with('\u{ad}') {
            if !matches!(attrs_list.span_at(absolute - 2).css_hyphenation, crate::CssHyphenation::None) {
                data.soft_breaks.push(absolute);
            }
            continue;
        }

        let keep_all = policy.word_break == CssWordBreak::KeepAll
            && keep_all_word_class(before.class)
            && keep_all_word_class(after.class);
        // CSS Text 3 section 5.3 loose opportunities; the punctuation, suffix and prefix ones need Chinese or Japanese.
        let loose_break = policy.loose && keep_all_word_class(before.class)
            && (after.iteration_mark || after.class == BreakClass::ConditionalJapaneseStarter)
            || policy.loose && before.class == BreakClass::Inseparable && after.class == BreakClass::Inseparable
            || policy.loose && policy.chinese_or_japanese && (after.centered_punctuation
                || after.class == BreakClass::Postfix && after.fullwidth
                || before.class == BreakClass::Prefix && before.fullwidth);
        let hyphen_break = policy.east_asian_hyphens && after.east_asian_hyphen;
        if policy.anywhere || (loose_break || hyphen_break || blink_normal_break(normal_break, before, after)) && !keep_all {
            data.word_breaks.push(offset);
        } else if policy.word_break == CssWordBreak::BreakAll && break_all_pair(before, after) {
            data.soft_breaks.push(absolute);
        }

        let anywhere = policy.word_break == CssWordBreak::BreakWord
            || policy.overflow_wrap == CssOverflowWrap::Anywhere;
        let emergency = anywhere || policy.overflow_wrap == CssOverflowWrap::BreakWord;
        if emergency {
            data.emergency_breaks.push(absolute);
        }
        if anywhere {
            data.min_content_breaks.push(absolute);
        }
    }
    // ShapeLine represents one mandatory-line segment. Its end must terminate
    // the final word even when the preceding CSS span disables soft wrapping.
    data.word_breaks.push(span.len());
    data
}

/// A shaped span (for bidirectional processing)
#[derive(Clone, Debug)]
pub struct ShapeSpan {
    pub level: unicode_bidi::Level,
    pub words: Vec<ShapeWord>,
    break_before: bool,
}

impl ShapeSpan {
    /// Creates an empty span.
    ///
    /// The returned span is in an invalid state until [`Self::build_in_buffer`] is called.
    pub(crate) fn empty() -> Self {
        Self {
            level: unicode_bidi::Level::ltr(),
            break_before: false,
            words: Vec::default(),
        }
    }

    /// Shape a span into a set of words.
    pub fn new(
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        span_range: Range<usize>,
        line_rtl: bool,
        level: unicode_bidi::Level,
        shaping: Shaping,
    ) -> Self {
        let mut empty = Self::empty();
        empty.build(
            font_system,
            line,
            attrs_list,
            span_range,
            line_rtl,
            level,
            shaping,
        );
        empty
    }

    /// See [`Self::new`].
    ///
    /// Reuses as much of the pre-existing internal allocations as possible.
    pub fn build(
        &mut self,
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        span_range: Range<usize>,
        line_rtl: bool,
        level: unicode_bidi::Level,
        shaping: Shaping,
    ) {
        self.break_before = false;
        let span = &line[span_range.start..span_range.end];

        log::trace!(
            "  Span {}: '{}'",
            if level.is_rtl() { "RTL" } else { "LTR" },
            span
        );

        let mut words = mem::take(&mut self.words);

        // Cache the shape words in reverse order so they can be popped for reuse in the same order.
        let mut cached_words = mem::take(&mut font_system.shape_buffer.words);
        cached_words.clear();
        if line_rtl != level.is_rtl() {
            // Un-reverse previous words so the internal glyph counts match accurately when rewriting memory.
            cached_words.append(&mut words);
        } else {
            cached_words.extend(words.drain(..).rev());
        }

        let mut breaks = css_break_data(span, span_range.start, attrs_list);
        let mut prior_face = None;
        let mut may_join = |id: Option<fontdb::ID>, css: bool| {
            if !css || id == prior_face { return false; }
            prior_face = id;
            id.and_then(|id| font_system.get_font(id)).is_some_and(|font| font.ligatures_include_space())
        };
        let joins_spaces = span.contains(' ') && {
            let default = attrs_list.defaults();
            may_join(default.font_id_opt, default.css_line_break.is_some()) || attrs_list.spans_iter().any(|(range, attrs)|
                range.start < span_range.end && span_range.start < range.end && may_join(attrs.font_id_opt, attrs.css_line_break.is_some()))
        };
        let shaped = ShapeWord::new(font_system, line, attrs_list, span_range.clone(), level, false, shaping);
        if joins_spaces {
            let mut joined = shaped.glyphs.iter().filter(|glyph| {
                glyph.end > glyph.start + 1 && line[glyph.start..glyph.end].contains(' ')
            }).map(|glyph| glyph.start..glyph.end).collect::<Vec<_>>();
            joined.sort_unstable_by_key(|range| range.start);
            let mut ranges = joined.iter().peekable();
            breaks.word_breaks.retain(|offset| {
                let absolute = span_range.start + *offset;
                while ranges.peek().is_some_and(|range| range.end <= absolute) { ranges.next(); }
                !ranges.peek().is_some_and(|range| range.start < absolute)
            });
        }
        let mut start_word = 0;
        for end_lb in breaks.word_breaks.iter().copied() {
            let mut start_lb = end_lb;
            for (i, c) in span[start_word..end_lb].char_indices().rev() {
                // TODO: Not all whitespace characters are linebreakable, e.g. 00A0 (No-break
                // space)
                // https://www.unicode.org/reports/tr14/#GL
                // https://www.unicode.org/Public/UCD/latest/ucd/PropList.txt
                if c.is_whitespace() && (attrs_list.span_at(span_range.start + start_word + i).css_line_break.is_none() || breakable_space(c)) {
                    start_lb = start_word + i;
                } else {
                    break;
                }
            }
            if start_word < start_lb {
                let mut word = cached_words.pop().unwrap_or_else(ShapeWord::empty);
                word.assign(&shaped, (span_range.start + start_word)..(span_range.start + start_lb), false);
                let absolute = (span_range.start + start_word)..(span_range.start + start_lb);
                let custom = line[absolute.clone()]
                    .char_indices()
                    .any(|(offset, _)| {
                        attrs_list
                            .span_at(absolute.start + offset)
                            .css_line_break
                            .is_some()
                    });
                let soft_start = breaks
                    .soft_breaks
                    .partition_point(|offset| *offset <= absolute.start);
                let soft_end = breaks
                    .soft_breaks
                    .partition_point(|offset| *offset < absolute.end);
                let emergency_start = breaks
                    .emergency_breaks
                    .partition_point(|offset| *offset <= absolute.start);
                let emergency_end = breaks
                    .emergency_breaks
                    .partition_point(|offset| *offset < absolute.end);
                let min_start = breaks
                    .min_content_breaks
                    .partition_point(|offset| *offset <= absolute.start);
                let min_end = breaks
                    .min_content_breaks
                    .partition_point(|offset| *offset < absolute.end);
                word.set_line_breaks(
                    custom,
                    breaks.soft_breaks[soft_start..soft_end].iter().copied(),
                    breaks.emergency_breaks[emergency_start..emergency_end]
                        .iter()
                        .copied(),
                    breaks.min_content_breaks[min_start..min_end]
                        .iter()
                        .copied(),
                );
                words.push(word);
            }
            let mut position = span_range.start + start_lb;
            let limit = span_range.start + end_lb;
            while position < limit {
                let mut chars = line[position..limit].char_indices();
                let Some((_, first)) = chars.next() else { break; };
                let policy = attrs_list.span_at(position).css_line_break;
                let spaces = policy.map(|p| p.spaces);
                let end = if policy.is_some_and(|p| !p.anywhere && p.spaces != crate::CssSpaceWrap::BreakSpaces) {
                    chars.find(|&(i, _)| attrs_list.span_at(position + i).css_line_break != policy)
                        .map_or(limit, |(i, _)| position + i)
                } else { position + first.len_utf8() };
                let mut word = cached_words.pop().unwrap_or_else(ShapeWord::empty);
                word.assign(&shaped, position..end, spaces != Some(crate::CssSpaceWrap::BreakSpaces));
                word.hanging_space = spaces == Some(crate::CssSpaceWrap::Hang) ||
                    spaces == Some(crate::CssSpaceWrap::Collapse) && line[position..end].chars().any(|c| !c.is_ascii());
                word.set_line_breaks(policy.is_some(), core::iter::empty(), core::iter::empty(), core::iter::empty());
                words.push(word);
                position = end;
            }
            start_word = end_lb;
        }

        // Reverse glyphs in RTL lines
        if line_rtl {
            for word in &mut words {
                word.reverse_glyphs();
            }
        }

        // Reverse words in spans that do not match line direction
        if line_rtl != level.is_rtl() {
            words.reverse();
        }

        self.level = level;
        self.words = words;

        // Cache buffer for future reuse.
        font_system.shape_buffer.words = cached_words;
    }
}

/// A shaped line (or paragraph)
#[derive(Clone, Debug)]
pub struct ShapeLine {
    hyphens: Vec<(usize, Vec<ShapeGlyph>)>,
    css_layout: bool,
    pub rtl: bool,
    pub spans: Vec<ShapeSpan>,
    pub metrics_opt: Option<Metrics>,
}

// Visual Line Ranges: (span_index, (first_word_index, first_glyph_index), (last_word_index, last_glyph_index))
type VlRange = (usize, (usize, usize), (usize, usize));

#[derive(Default)]
struct VisualLine {
    ranges: Vec<VlRange>,
    w: f32,
}

impl VisualLine {
    fn clear(&mut self) {
        self.ranges.clear();
        self.w = 0.;
    }
}

impl ShapeLine {
    /// Creates an empty line.
    ///
    /// The returned line is in an invalid state until [`Self::build_in_buffer`] is called.
    pub(crate) fn empty() -> Self {
        Self {
            hyphens: Vec::new(),
            css_layout: false,
            rtl: false,
            spans: Vec::default(),
            metrics_opt: None,
        }
    }

    /// Shape a line into a set of spans, using a scratch buffer. If [`unicode_bidi::BidiInfo`]
    /// detects multiple paragraphs, they will be joined.
    ///
    /// # Panics
    ///
    /// Will panic if `line` contains multiple paragraphs that do not have matching direction
    pub fn new(
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        shaping: Shaping,
        tab_width: u16,
    ) -> Self {
        let mut empty = Self::empty();
        empty.build(font_system, line, attrs_list, shaping, tab_width);
        empty
    }

    /// See [`Self::new`].
    ///
    /// Reuses as much of the pre-existing internal allocations as possible.
    ///
    /// # Panics
    ///
    /// Will panic if `line` contains multiple paragraphs that do not have matching direction
    pub fn build(
        &mut self,
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        shaping: Shaping,
        tab_width: u16,
    ) {
        self.build_formatted(font_system, line, attrs_list, shaping, tab_width, None, None);
    }

    pub(crate) fn build_formatted(
        &mut self, font_system: &mut FontSystem, line: &str, attrs_list: &AttrsList,
        shaping: Shaping, tab_width: u16, direction: Option<unicode_bidi::Level>,
        resolved: Option<&[unicode_bidi::Level]>,
    ) {
        let mut spans = mem::take(&mut self.spans);

        // Cache the shape spans in reverse order so they can be popped for reuse in the same order.
        let mut cached_spans = mem::take(&mut font_system.shape_buffer.spans);
        cached_spans.clear();
        cached_spans.extend(spans.drain(..).rev());

        let mut shape_paragraph = |line_range: Range<usize>, line_rtl: bool, levels: &[unicode_bidi::Level]| {
            if line_range.is_empty() { return; }
            // Find consecutive level runs. We use this to create Spans.
            // Each span is a set of characters with equal levels.
            let mut start = line_range.start;
            let mut run_level = levels[start];
            let mut boundaries = None;
            spans.reserve(line_range.end - start + 1);

            for (i, &new_level) in levels
                .iter()
                .enumerate()
                .take(line_range.end)
                .skip(start + 1)
            {
                if new_level != run_level {
                    // End of the previous run, start of a new one.
                    let mut span = cached_spans.pop().unwrap_or_else(ShapeSpan::empty);
                    span.build(
                        font_system,
                        line,
                        attrs_list,
                        start..i,
                        line_rtl,
                        run_level,
                        shaping,
                    );
                    let breaks = boundaries.get_or_insert_with(|| css_break_data(&line[line_range.clone()], line_range.start, attrs_list));
                    span.break_before = breaks.word_breaks.binary_search(&(start - line_range.start)).is_ok();
                    spans.push(span);
                    start = i;
                    run_level = new_level;
                }
            }
            let mut span = cached_spans.pop().unwrap_or_else(ShapeSpan::empty);
            span.build(
                font_system,
                line,
                attrs_list,
                start..line_range.end,
                line_rtl,
                run_level,
                shaping,
            );
            if let Some(breaks) = boundaries {
                span.break_before = breaks.word_breaks.binary_search(&(start - line_range.start)).is_ok();
            }
            spans.push(span);
        };
        let rtl = if let Some(levels) = resolved.filter(|levels| levels.len() == line.len()) {
            let rtl = direction.is_some_and(|level| level.is_rtl());
            shape_paragraph(0..line.len(), rtl, levels);
            rtl
        } else {
            let bidi = unicode_bidi::BidiInfo::new(line, direction);
            for para in &bidi.paragraphs {
                let levels = Self::adjust_levels(&unicode_bidi::Paragraph::new(&bidi, para));
                shape_paragraph(para.range.clone(), para.level.is_rtl(), &levels);
            }
            bidi.paragraphs.first().is_some_and(|para| para.level.is_rtl())
        };
        log::trace!("Line {}: '{}'", if rtl { "RTL" } else { "LTR" }, line);

        // Adjust for tabs
        let mut x = 0.0;
        for span in spans.iter_mut() {
            for word in span.words.iter_mut() {
                for glyph in word.glyphs.iter_mut() {
                    if line.get(glyph.start..glyph.end) == Some("\t") {
                        // Tabs are shaped as spaces, so they will always have the x_advance of a space.
                        let tab_x_advance = (tab_width as f32) * glyph.x_advance;
                        let tab_stop = (math::floorf(x / tab_x_advance) + 1.0) * tab_x_advance;
                        glyph.x_advance = tab_stop - x;
                        glyph.fitted_advance = None;
                    }
                    x += glyph.x_advance;
                }
            }
        }

        self.hyphens.clear();
        for (offset, _) in line.match_indices('\u{ad}') {
            let attrs = attrs_list.get_span(offset);
            if attrs.css_line_break.is_none() { continue; }
            let marker = match &attrs.css_hyphenation {
                crate::CssHyphenation::None => continue,
                crate::CssHyphenation::Auto => "‐",
                crate::CssHyphenation::Character(s) => s.as_ref(),
            };
            if marker.is_empty() { continue; }
            let mut glyphs = Vec::new();
            shaping.run(&mut glyphs, font_system, marker, &AttrsList::new(&attrs), 0, marker.len(), rtl);
            for glyph in &mut glyphs { glyph.start = offset; glyph.end = offset + 2; }
            self.hyphens.push((offset + 2, glyphs));
        }
        self.rtl = rtl;
        self.spans = spans;
        self.css_layout = attrs_list.span_at(0).css_line_break.is_some();
        self.metrics_opt = attrs_list.defaults.metrics_opt.map(|x| x.into());

        // Return the buffer for later reuse.
        font_system.shape_buffer.spans = cached_spans;
    }

    // A modified version of first part of unicode_bidi::bidi_info::visual_run
    pub(crate) fn adjust_levels(para: &unicode_bidi::Paragraph) -> Vec<unicode_bidi::Level> {
        use unicode_bidi::BidiClass::*;
        let text = para.info.text;
        let levels = &para.info.levels;
        let original_classes = &para.info.original_classes;

        let mut levels = levels.clone();
        let line_classes = &original_classes[..];
        let line_levels = &mut levels[..];

        // Reset some whitespace chars to paragraph level.
        // <http://www.unicode.org/reports/tr9/#L1>
        let mut reset_from: Option<usize> = Some(0);
        let mut reset_to: Option<usize> = None;
        for (i, c) in text.char_indices() {
            match line_classes[i] {
                // Ignored by X9
                RLE | LRE | RLO | LRO | PDF | BN => {}
                // Segment separator, Paragraph separator
                B | S => {
                    assert_eq!(reset_to, None);
                    reset_to = Some(i + c.len_utf8());
                    if reset_from.is_none() {
                        reset_from = Some(i);
                    }
                }
                // Whitespace, isolate formatting
                WS | FSI | LRI | RLI | PDI => {
                    if reset_from.is_none() {
                        reset_from = Some(i);
                    }
                }
                _ => {
                    reset_from = None;
                }
            }
            if let (Some(from), Some(to)) = (reset_from, reset_to) {
                for level in &mut line_levels[from..to] {
                    *level = para.para.level;
                }
                reset_from = None;
                reset_to = None;
            }
        }
        if let Some(from) = reset_from {
            for level in &mut line_levels[from..] {
                *level = para.para.level;
            }
        }
        levels
    }

    // A modified version of second part of unicode_bidi::bidi_info::visual run
    fn reorder(&self, line_range: &[VlRange]) -> Vec<Range<usize>> {
        let line: Vec<unicode_bidi::Level> = line_range
            .iter()
            .map(|(span_index, _, _)| self.spans[*span_index].level)
            .collect();
        // Find consecutive level runs.
        let mut runs = Vec::new();
        let mut start = 0;
        let mut run_level = line[start];
        let mut min_level = run_level;
        let mut max_level = run_level;

        for (i, &new_level) in line.iter().enumerate().skip(start + 1) {
            if new_level != run_level {
                // End of the previous run, start of a new one.
                runs.push(start..i);
                start = i;
                run_level = new_level;
                min_level = min(run_level, min_level);
                max_level = max(run_level, max_level);
            }
        }
        runs.push(start..line.len());

        let run_count = runs.len();

        // Re-order the odd runs.
        // <http://www.unicode.org/reports/tr9/#L2>

        // Stop at the lowest *odd* level.
        min_level = min_level.new_lowest_ge_rtl().expect("Level error");

        while max_level >= min_level {
            // Look for the start of a sequence of consecutive runs of max_level or higher.
            let mut seq_start = 0;
            while seq_start < run_count {
                if line[runs[seq_start].start] < max_level {
                    seq_start += 1;
                    continue;
                }

                // Found the start of a sequence. Now find the end.
                let mut seq_end = seq_start + 1;
                while seq_end < run_count {
                    if line[runs[seq_end].start] < max_level {
                        break;
                    }
                    seq_end += 1;
                }

                // Reverse the runs within this sequence.
                runs[seq_start..seq_end].reverse();

                seq_start = seq_end;
            }
            max_level
                .lower(1)
                .expect("Lowering embedding level below zero");
        }

        runs
    }

    pub fn layout(
        &self,
        font_size: f32,
        width_opt: Option<f32>,
        wrap: Wrap,
        align: Option<Align>,
        match_mono_width: Option<f32>,
    ) -> Vec<LayoutLine> {
        let mut lines = Vec::with_capacity(1);
        self.layout_to_buffer(
            &mut ShapeBuffer::default(),
            font_size,
            width_opt,
            wrap,
            align,
            &mut lines,
            match_mono_width,
        );
        lines
    }

    pub fn layout_to_buffer(
        &self,
        scratch: &mut ShapeBuffer,
        font_size: f32,
        width_opt: Option<f32>,
        wrap: Wrap,
        align: Option<Align>,
        layout_lines: &mut Vec<LayoutLine>,
        match_mono_width: Option<f32>,
    ) {
        self.layout_to_buffer_with_line_widths(scratch, font_size, width_opt, wrap, align,
            layout_lines, match_mono_width, |_| width_opt);
    }

    /// Layout one shaped paragraph without changing its bidi or shaping context.
    pub fn layout_to_buffer_with_line_widths(
        &self,
        scratch: &mut ShapeBuffer,
        font_size: f32,
        width_opt: Option<f32>,
        wrap: Wrap,
        align: Option<Align>,
        layout_lines: &mut Vec<LayoutLine>,
        match_mono_width: Option<f32>,
        line_width_for: impl Fn(usize) -> Option<f32>,
    ) {
        self.layout_with_last_alignment(scratch, font_size, width_opt, wrap, align, None, crate::Justification::Auto, layout_lines, match_mono_width, line_width_for);
    }

    pub(crate) fn layout_with_last_alignment(&self, scratch: &mut ShapeBuffer, font_size: f32, width_opt: Option<f32>,
        wrap: Wrap, align: Option<Align>, last_align: Option<Align>, justification: crate::Justification, layout_lines: &mut Vec<LayoutLine>,
        match_mono_width: Option<f32>, line_width_for: impl Fn(usize) -> Option<f32>) {
        // For each visual line a list of  (span index,  and range of words in that span)
        // Note that a BiDi visual line could have multiple spans or parts of them
        // let mut vl_range_of_spans = Vec::with_capacity(1);
        let mut visual_lines = mem::take(&mut scratch.visual_lines);
        let mut cached_visual_lines = mem::take(&mut scratch.cached_visual_lines);
        cached_visual_lines.clear();
        cached_visual_lines.extend(visual_lines.drain(..).map(|mut l| {
            l.clear();
            l
        }));

        // Cache glyph sets in reverse order so they will ideally be reused in exactly the same lines.
        let mut cached_glyph_sets = mem::take(&mut scratch.glyph_sets);
        cached_glyph_sets.clear();
        cached_glyph_sets.extend(layout_lines.drain(..).rev().map(|mut v| {
            v.glyphs.clear();
            v.glyphs
        }));

        fn add_to_visual_line(
            vl: &mut VisualLine,
            span_index: usize,
            start: (usize, usize),
            end: (usize, usize),
            width: f32,
        ) {
            if end == start {
                return;
            }

            vl.ranges.push((span_index, start, end));
            vl.w += width;
        }

        // This would keep the maximum number of spans that would fit on a visual line
        // If one span is too large, this variable will hold the range of words inside that span
        // that fits on a line.
        // let mut current_visual_line: Vec<VlRange> = Vec::with_capacity(1);
        let mut current_visual_line = cached_visual_lines.pop().unwrap_or_default();
        let layout_advance = |width| if self.css_layout {
            math::ceilf((width - 1.0 / 4096.0) * 64.0) / 64.0
        } else {
            width
        };
        let fits = |width, index| {
            layout_advance(width) <= line_width_for(index).unwrap_or(f32::INFINITY)
        };

        let hyphen_advance = |glyphs: &[ShapeGlyph]| -> f32 {
            if self.hyphens.is_empty() { return 0.0; }
            let Some(end) = glyphs.iter().map(|glyph| glyph.end).max() else { return 0.0; };
            self.hyphens.binary_search_by_key(&end, |entry| entry.0).map_or(0.0, |i|
                self.hyphens[i].1.iter().map(|glyph| glyph.width(font_size)).sum())
        };


        if wrap == Wrap::None {
            for (span_index, span) in self.spans.iter().enumerate() {
                let mut word_range_width = 0.;
                for word in span.words.iter() {
                    let word_width = word.width(font_size);
                    word_range_width += word_width;
                }
                add_to_visual_line(
                    &mut current_visual_line,
                    span_index,
                    (0, 0),
                    (span.words.len(), 0),
                    word_range_width,
                );
            }
        } else {
            for (span_index, span) in self.spans.iter().enumerate() {
                let mut word_range_width = 0.;
                let mut width_before_last_blank = 0.;

                if span.break_before && !current_visual_line.ranges.is_empty() {
                    let first = if self.rtl == span.level.is_rtl() { span.words.first() } else { span.words.last() };
                    if first.is_some_and(|word| !word.blank && !fits(current_visual_line.w + word.width(font_size), visual_lines.len())) {
                        visual_lines.push(current_visual_line);
                        current_visual_line = cached_visual_lines.pop().unwrap_or_default();
                    }
                }

                // Create the word ranges that fits in a visual line
                if self.rtl != span.level.is_rtl() {
                    // incongruent directions
                    let mut fitting_start = (span.words.len(), 0);
                    for (i, word) in span.words.iter().enumerate().rev() {
                        let word_width = word.width(font_size);

                        // Addition in the same order used to compute the final width, so that
                        // relayouts with that width as the `line_width` will produce the same
                        // wrapping results.
                        if fits(current_visual_line.w + (word_range_width + word_width), visual_lines.len())
                            // Include one blank word over the width limit since it won't be
                            // counted in the final width
                            || (word.blank
                                && fits(current_visual_line.w + word_range_width, visual_lines.len()))
                        {
                            // fits
                            if word.blank {
                                width_before_last_blank = word_range_width;
                            }
                            word_range_width += word_width;
                            continue;
                        } else {
                            let emergency = wrap == Wrap::Glyph
                                || (matches!(
                                    wrap,
                                    Wrap::WordOrGlyph | Wrap::WordOrGlyphMinContent
                                ) && !fits(word_width, visual_lines.len()));
                            let break_indices = word.break_indices(wrap, emergency);
                            if !break_indices.is_empty() {
                            // Commit the current line so that the word starts on the next line.
                            if word_range_width > 0.
                                && word.soft_breaks.is_empty()
                                && matches!(
                                    wrap,
                                    Wrap::WordOrGlyph | Wrap::WordOrGlyphMinContent
                                )
                                && !fits(word_width, visual_lines.len())
                            {
                                add_to_visual_line(
                                    &mut current_visual_line,
                                    span_index,
                                    (i + 1, 0),
                                    fitting_start,
                                    word_range_width,
                                );

                                visual_lines.push(current_visual_line);
                                current_visual_line = cached_visual_lines.pop().unwrap_or_default();

                                word_range_width = 0.;

                                fitting_start = (i, 0);
                            }

                            let mut boundaries = Vec::with_capacity(break_indices.len() + 2);
                            boundaries.push(0);
                            boundaries.extend(break_indices);
                            boundaries.push(word.glyphs.len());
                            for chunk in boundaries.windows(2).rev() {
                                let start = chunk[0];
                                let end = chunk[1];
                                let chunk_width = word.glyphs[start..end]
                                    .iter()
                                    .map(|glyph| glyph.width(font_size))
                                    .sum::<f32>();
                                let marker = hyphen_advance(&word.glyphs[start..end]);
                                if fits(current_visual_line.w + (word_range_width + chunk_width) + marker, visual_lines.len())
                                    || (current_visual_line.ranges.is_empty()
                                        && word_range_width == 0.)
                                {
                                    word_range_width += chunk_width;
                                    continue;
                                } else {
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        (i, end),
                                        fitting_start,
                                        word_range_width,
                                    );
                                    visual_lines.push(current_visual_line);
                                    current_visual_line =
                                        cached_visual_lines.pop().unwrap_or_default();

                                    word_range_width = chunk_width;
                                    fitting_start = (i, end);
                                }
                            }
                        } else {
                            // Wrap::Word, Wrap::WordOrGlyph

                            // If we had a previous range, commit that line before the next word.
                            if word_range_width > 0. {
                                // Current word causing a wrap is not whitespace, so we ignore the
                                // previous word if it's a whitespace
                                let trailing_blank = span
                                    .words
                                    .get(i + 1)
                                    .is_some_and(|previous_word| previous_word.blank);

                                if trailing_blank {
                                    let blank = &span.words[i + 1];
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        (i + 1 + usize::from(!blank.hanging_space), 0),
                                        fitting_start,
                                        width_before_last_blank,
                                    );
                                } else {
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        (i + 1, 0),
                                        fitting_start,
                                        word_range_width,
                                    );
                                }

                                visual_lines.push(current_visual_line);
                                current_visual_line = cached_visual_lines.pop().unwrap_or_default();
                            }

                            if word.blank {
                                word_range_width = 0.;
                                fitting_start = (i, 0);
                            } else {
                                word_range_width = word_width;
                                fitting_start = (i + 1, 0);
                            }
                            }
                        }
                    }
                    add_to_visual_line(
                        &mut current_visual_line,
                        span_index,
                        (0, 0),
                        fitting_start,
                        word_range_width,
                    );
                } else {
                    // congruent direction
                    let mut fitting_start = (0, 0);
                    for (i, word) in span.words.iter().enumerate() {
                        let word_width = word.width(font_size);
                        if fits(current_visual_line.w + (word_range_width + word_width), visual_lines.len())
                            // Include one blank word over the width limit since it won't be
                            // counted in the final width.
                            || (word.blank
                                && fits(current_visual_line.w + word_range_width, visual_lines.len()))
                        {
                            // fits
                            if word.blank {
                                width_before_last_blank = word_range_width;
                            }
                            word_range_width += word_width;
                            continue;
                        } else {
                            let emergency = wrap == Wrap::Glyph
                                || (matches!(
                                    wrap,
                                    Wrap::WordOrGlyph | Wrap::WordOrGlyphMinContent
                                ) && !fits(word_width, visual_lines.len()));
                            let break_indices = word.break_indices(wrap, emergency);
                            if !break_indices.is_empty() {
                            // Commit the current line so that the word starts on the next line.
                            if word_range_width > 0.
                                && word.soft_breaks.is_empty()
                                && matches!(
                                    wrap,
                                    Wrap::WordOrGlyph | Wrap::WordOrGlyphMinContent
                                )
                                && !fits(word_width, visual_lines.len())
                            {
                                add_to_visual_line(
                                    &mut current_visual_line,
                                    span_index,
                                    fitting_start,
                                    (i, 0),
                                    word_range_width,
                                );

                                visual_lines.push(current_visual_line);
                                current_visual_line = cached_visual_lines.pop().unwrap_or_default();

                                word_range_width = 0.;

                                fitting_start = (i, 0);
                            }

                            let mut boundaries = Vec::with_capacity(break_indices.len() + 2);
                            boundaries.push(0);
                            boundaries.extend(break_indices);
                            boundaries.push(word.glyphs.len());
                            for chunk in boundaries.windows(2) {
                                let start = chunk[0];
                                let end = chunk[1];
                                let chunk_width = word.glyphs[start..end]
                                    .iter()
                                    .map(|glyph| glyph.width(font_size))
                                    .sum::<f32>();
                                let marker = hyphen_advance(&word.glyphs[start..end]);
                                if fits(current_visual_line.w + (word_range_width + chunk_width) + marker, visual_lines.len())
                                    || (current_visual_line.ranges.is_empty()
                                        && word_range_width == 0.)
                                {
                                    word_range_width += chunk_width;
                                    continue;
                                } else {
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        fitting_start,
                                        (i, start),
                                        word_range_width,
                                    );
                                    visual_lines.push(current_visual_line);
                                    current_visual_line =
                                        cached_visual_lines.pop().unwrap_or_default();

                                    word_range_width = chunk_width;
                                    fitting_start = (i, start);
                                }
                            }
                        } else {
                            // Wrap::Word, Wrap::WordOrGlyph

                            // If we had a previous range, commit that line before the next word.
                            if word_range_width > 0. {
                                // Current word causing a wrap is not whitespace, so we ignore the
                                // previous word if it's a whitespace.
                                let trailing_blank = i > 0 && span.words[i - 1].blank;

                                if trailing_blank {
                                    let blank = &span.words[i - 1];
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        fitting_start,
                                        (i - usize::from(!blank.hanging_space), 0),
                                        width_before_last_blank,
                                    );
                                } else {
                                    add_to_visual_line(
                                        &mut current_visual_line,
                                        span_index,
                                        fitting_start,
                                        (i, 0),
                                        word_range_width,
                                    );
                                }

                                visual_lines.push(current_visual_line);
                                current_visual_line = cached_visual_lines.pop().unwrap_or_default();
                            }

                            if word.blank {
                                word_range_width = 0.;
                                fitting_start = (i + 1, 0);
                            } else {
                                word_range_width = word_width;
                                fitting_start = (i, 0);
                            }
                            }
                        }
                    }
                    add_to_visual_line(
                        &mut current_visual_line,
                        span_index,
                        fitting_start,
                        (span.words.len(), 0),
                        word_range_width,
                    );
                }
            }
        }

        if !current_visual_line.ranges.is_empty() {
            visual_lines.push(current_visual_line);
        } else {
            current_visual_line.clear();
            cached_visual_lines.push(current_visual_line);
        }

        // Create the LayoutLines using the ranges inside visual lines
        let align = align.unwrap_or({
            if self.rtl {
                Align::Right
            } else {
                Align::Left
            }
        });

        let line_width = match width_opt {
            Some(width) => width,
            None => {
                let mut width: f32 = 0.0;
                for visual_line in visual_lines.iter() {
                    width = width.max(visual_line.w);
                }
                width
            }
        };

        let number_of_visual_lines = visual_lines.len();
        for (index, visual_line) in visual_lines.iter().enumerate() {
            let last = index + 1 == number_of_visual_lines;
            let align = if last { last_align.unwrap_or(align) } else { align };
            let line_width = line_width_for(index).unwrap_or(line_width);
            let start_x = if self.rtl { line_width } else { 0.0 };
            if visual_line.ranges.is_empty() {
                continue;
            }
            let new_order = self.reorder(&visual_line.ranges);
            let mut glyphs = cached_glyph_sets
                .pop()
                .unwrap_or_else(|| Vec::with_capacity(1));
            let mut x = start_x;
            let mut y = 0.;
            let mut line_extents: Option<(f32, f32)> = None;
            let mut max_ascent: f32 = 0.;
            let mut max_descent: f32 = 0.;
            // CSS aligns the line's layout-unit width while retaining its shaped advances.
            let alignment_width = layout_advance(visual_line.w);
            let free = line_width - alignment_width;
            let alignment_correction = match (align, self.rtl) {
                (Align::Left, true) => free,
                (Align::Left, false) => 0.,
                (Align::Right, true) => 0.,
                (Align::Right, false) => free,
                (Align::Center, _) if self.css_layout => math::truncf(free * 32.0) / 64.0,
                (Align::Center, _) => free / 2.0,
                (Align::End, _) => free,
                (Align::Justified, _) => 0.,
            };

            if self.rtl {
                x -= alignment_correction;
            } else {
                x += alignment_correction;
            }

            let justify = align == Align::Justified && (!last || last_align == Some(Align::Justified))
                && justification != crate::Justification::None && free > 0.0;
            let mut gaps = Vec::new();
            let mut previous = None;
            let mut process_range = |range: Range<usize>| {
                for &(span_index, (starting_word, starting_glyph), (ending_word, ending_glyph)) in
                    visual_line.ranges[range.clone()].iter()
                {
                    let span = &self.spans[span_index];
                    // If ending_glyph is not 0 we need to include glyphs from the ending_word
                    for i in starting_word..ending_word + usize::from(ending_glyph != 0) {
                        let word = &span.words[i];
                        let included_glyphs = match (i == starting_word, i == ending_word) {
                            (false, false) => &word.glyphs[..],
                            (true, false) => &word.glyphs[starting_glyph..],
                            (false, true) => &word.glyphs[..ending_glyph],
                            (true, true) => &word.glyphs[starting_glyph..ending_glyph],
                        };

                        for glyph in included_glyphs {
                            // Use overridden font size
                            let font_size = glyph.metrics_opt.map_or(font_size, |x| x.font_size);

                            let match_mono_em_width = match_mono_width.map(|w| w / font_size);

                            let glyph_font_size = match (
                                match_mono_em_width,
                                glyph.font_monospace_em_width,
                            ) {
                                (Some(match_em_width), Some(glyph_em_width))
                                    if glyph_em_width != match_em_width =>
                                {
                                    let glyph_to_match_factor = glyph_em_width / match_em_width;
                                    let glyph_font_size = math::roundf(glyph_to_match_factor)
                                        .max(1.0)
                                        / glyph_to_match_factor
                                        * font_size;
                                    log::trace!("Adjusted glyph font size ({font_size} => {glyph_font_size})");
                                    glyph_font_size
                                }
                                _ => font_size,
                            };

                            let x_advance = if glyph_font_size == font_size { glyph.width(font_size) }
                                else { glyph_font_size * glyph.x_advance };
                            if justify {
                                if let Some((start, ch)) = previous {
                                    if start != glyph.start {
                                        if let Some(edge) = opportunity(ch, glyph.character, justification) {
                                            let index = glyphs.len() - usize::from(edge == Edge::After);
                                            gaps.push((index, edge));
                                        }
                                    }
                                }
                                previous = Some((glyph.start, glyph.character));
                            }
                            if self.rtl {
                                x -= x_advance;
                            }
                            let y_advance = glyph_font_size * glyph.y_advance;
                            glyphs.push(glyph.layout(
                                glyph_font_size,
                                glyph.metrics_opt.map(|x| x.line_height),
                                x,
                                y,
                                x_advance,
                                span.level,
                            ));
                            if !self.rtl {
                                x += x_advance;
                            }
                            y += y_advance;
                            if let Some((above, below)) = glyph.line_extents {
                                let extents = line_extents.get_or_insert((above, below));
                                extents.0 = extents.0.max(above);
                                extents.1 = extents.1.max(below);
                            }
                            max_ascent = max_ascent.max(glyph_font_size * glyph.ascent);
                            max_descent = max_descent.max(glyph_font_size * glyph.descent);
                        }
                    }
                }
            };

            if self.rtl {
                for range in new_order.into_iter().rev() {
                    process_range(range);
                }
            } else {
                /* LTR */
                for range in new_order {
                    process_range(range);
                }
            }

            if !gaps.is_empty() {
                justification::distribute(&mut glyphs, &gaps, free, false, self.rtl);
                if self.rtl { x -= free; } else { x += free; }
            }
            let mut line_height_opt: Option<f32> = None;
            for glyph in glyphs.iter() {
                if let Some(glyph_line_height) = glyph.line_height_opt {
                    line_height_opt = match line_height_opt {
                        Some(line_height) => Some(line_height.max(glyph_line_height)),
                        None => Some(glyph_line_height),
                    };
                }
            }

            if let Some((above, below)) = line_extents {
                max_ascent = above;
                max_descent = below;
                line_height_opt = Some(above + below);
            }
            let mut hyphen_width = 0.0;
            if !self.hyphens.is_empty() && index + 1 < visual_lines.len() {
                if let Some(last) = glyphs.iter().max_by_key(|glyph| glyph.end) {
                    let level = last.level;
                    if let Ok(found) = self.hyphens.binary_search_by_key(&last.end, |(end, _)| *end) {
                        let mut advance = if level.is_rtl() { last.x } else { last.x + last.w };
                        for glyph in &self.hyphens[found].1 {
                            let size = glyph.metrics_opt.map_or(font_size, |m| m.font_size);
                            let w = glyph.width(size);
                            if level.is_rtl() { advance -= w; }
                            glyphs.push(glyph.layout(size, line_height_opt, advance, 0.0, w, level));
                            if !level.is_rtl() { advance += w; }
                            hyphen_width += w;
                        }
                    }
                }
            }
            layout_lines.push(LayoutLine {
                top_offset: 0.0,
                w: if align != Align::Justified {
                    visual_line.w + hyphen_width
                } else if self.rtl {
                    start_x - x
                } else {
                    x
                },
                max_ascent,
                max_descent,
                line_height_opt,
                glyphs,
            });
        }

        // This is used to create a visual line for empty lines (e.g. lines with only a <CR>)
        if layout_lines.is_empty() {
            layout_lines.push(LayoutLine {
                top_offset: 0.0,
                w: 0.0,
                max_ascent: 0.0,
                max_descent: 0.0,
                line_height_opt: self.metrics_opt.map(|x| x.line_height),
                glyphs: Default::default(),
            });
        }

        // Restore the buffer to the scratch set to prevent reallocations.
        scratch.visual_lines = visual_lines;
        scratch.visual_lines.append(&mut cached_visual_lines);
        scratch.cached_visual_lines = cached_visual_lines;
        scratch.glyph_sets = cached_glyph_sets;
    }
}

#[cfg(all(test, feature = "std", feature = "shape-run-cache"))]
mod shape_run_cache_tests {
    use super::*;
    use crate::{fontdb, Attrs, Family, FeatureTag, FontFeatures, FontVariations, VariationTag};

    fn system() -> FontSystem {
        let mut db = fontdb::Database::new();
        db.load_font_data(include_bytes!("../fonts/NotoSans-Regular.ttf").to_vec());
        db.load_font_data(include_bytes!("../fonts/NotoSansHebrew.ttf").to_vec());
        db.set_sans_serif_family("Noto Sans");
        FontSystem::new_with_locale_and_db("en-US".into(), db)
    }

    fn run(system: &mut FontSystem, line: &str, attrs: &AttrsList, start: usize, rtl: bool, cached: bool) -> String {
        let mut glyphs = Vec::new();
        if cached {
            shape_run_cached(&mut glyphs, system, line, attrs, start, line.len(), rtl);
        } else {
            shape_run(&mut glyphs, system, line, attrs, start, line.len(), rtl);
        }
        format!("{glyphs:?}")
    }

    #[test]
    fn css_wrapping_uses_the_same_snapped_advance_as_intrinsic_layout() {
        let mut shape = ShapeLine::new(&mut system(), "a a", &AttrsList::new(&Attrs::new()), Shaping::Advanced, 8);
        for word in shape.spans.iter_mut().flat_map(|span| &mut span.words) {
            for glyph in &mut word.glyphs {
                glyph.fitted_advance = Some(if word.blank { 2.0 } else { 5.0 + 1.0 / 65536.0 });
            }
        }
        let lines = |shape: &ShapeLine, width| shape.layout(16.0, Some(width), Wrap::Word, None, None).len();
        assert_eq!(lines(&shape, 12.0), 2);
        shape.css_layout = true;
        assert_eq!(lines(&shape, 12.0), 1);
        assert_eq!(lines(&shape, 12.0 - 1.0 / 64.0), 2);
    }

    #[test]
    fn shape_run_cache_matches_fresh_attributes_directions_and_rebased_offsets() {
        let mut system = system();
        system.db_mut().load_font_data(include_bytes!("../fonts/NotoSansArabic.ttf").to_vec());
        for text in ["office AV e\u{301}", "שָׁלוֹם עולם", "خالصة كلمة", "a\tb"] {
            for index in 0..10 {
                let mut attrs = Attrs::new().family(Family::Name("Noto Sans"));
                match index {
                    1 => attrs = attrs.letter_spacing(0.125),
                    2 => attrs = attrs.metadata(23),
                    3 => attrs = attrs.color(Color::rgb(23, 45, 67)),
                    4 => attrs = attrs.metrics(Metrics::new(19.0, 25.0)),
                    5 => {
                        let mut features = FontFeatures::new();
                        features.disable(FeatureTag::STANDARD_LIGATURES);
                        attrs = attrs.font_features(features);
                    }
                    6 => {
                        let mut variations = FontVariations::new();
                        variations.set(VariationTag::new(b"wght"), 635.0);
                        attrs.font_variations = variations;
                    }
                    7 => attrs = attrs.family(Family::Name("Noto Sans Hebrew")),
                    8 => attrs.font_id_opt = system.db().faces().next().map(|face| face.id),
                    9 => attrs.font_optical_size_opt = Some(crate::VariationValue(22.0)),
                    _ => {}
                }
                for prefix in ["", "prefix "] {
                    let line = format!("{prefix}{text}");
                    let mut list = AttrsList::new(&attrs);
                    let start = prefix.len();
                    let first_end = start + text.chars().next().unwrap().len_utf8();
                    list.add_span(start..first_end, &attrs.clone().metadata(97).color(Color::rgb(3, 5, 7)));
                    for rtl in [false, true, false] {
                        let expected = run(&mut system, &line, &list, start, rtl, false);
                        for _ in 0..2 {
                            assert_eq!(run(&mut system, &line, &list, start, rtl, true), expected,
                                "text={text:?} case={index} prefix={prefix:?} rtl={rtl}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shape_run_cache_invalidates_when_the_font_database_changes() {
        let mut system = system();
        let attrs = AttrsList::new(&Attrs::new().family(Family::Name("Noto Sans Arabic")));
        let text = "خالصة كلمة";
        // Deliberately exercise an LTR span so this checks invalidation rather
        // than the RTL bypass. Newly loaded glyphs must replace old fallbacks.
        let first = run(&mut system, text, &attrs, 0, false, true);
        system.db_mut().load_font_data(include_bytes!("../fonts/NotoSansArabic.ttf").to_vec());
        let fresh = run(&mut system, text, &attrs, 0, false, false);
        assert_ne!(first, fresh);
        assert_eq!(run(&mut system, text, &attrs, 0, false, true), fresh);

        let attrs = AttrsList::new(&Attrs::new().family(Family::SansSerif));
        let text = " ";
        let before = run(&mut system, text, &attrs, 0, false, true);
        system.db_mut().set_sans_serif_family("Noto Sans Hebrew");
        let after = run(&mut system, text, &attrs, 0, false, false);
        assert_ne!(before, after);
        assert_eq!(run(&mut system, text, &attrs, 0, false, true), after);
    }

    #[test]
    fn shape_run_cache_preserves_oversized_run_and_span_output() {
        let mut system = system();
        let text = "office AV ".repeat(140);
        let list = AttrsList::new(&Attrs::new());
        assert_eq!(run(&mut system, &text, &list, 0, false, true), run(&mut system, &text, &list, 0, false, false));
        let text = "abcdefghijklmnopqrstuvwxyz";
        let mut list = AttrsList::new(&Attrs::new());
        for index in 0..text.len() {
            list.add_span(index..index + 1, &Attrs::new().metadata(index + 1));
        }
        assert_eq!(run(&mut system, text, &list, 0, false, true), run(&mut system, text, &list, 0, false, false));
    }
}

#[cfg(all(test, feature = "std"))]
mod shape_plan_cache_tests {
    use super::*;
    use crate::{fontdb, Attrs, FeatureTag, FontFeatures};

    fn font(bytes: &[u8]) -> Arc<Font> {
        let mut db = fontdb::Database::new();
        db.load_font_data(bytes.to_vec());
        let id = db.faces().next().unwrap().id;
        Arc::new(Font::new(&db, id).unwrap())
    }

    fn buffer(text: &str, direction: rustybuzz::Direction, language: &str) -> rustybuzz::UnicodeBuffer {
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.set_direction(direction);
        buffer.set_language(language.parse().unwrap());
        buffer.guess_segment_properties();
        buffer
    }

    #[test]
    fn shape_plan_cache_matches_fresh_glyphs_for_all_key_properties() {
        let mut scratch = ShapeBuffer::default();
        let cases: [(&[u8], &str); 3] = [
            (include_bytes!("../fonts/NotoSans-Regular.ttf"), "office ffi e\u{301} AV"),
            (include_bytes!("../fonts/NotoSansArabic.ttf"), "خالصة كلمة"),
            (include_bytes!("../fonts/NotoSansHebrew.ttf"), "שָׁלוֹם עולם"),
        ];
        for (bytes, text) in cases {
            let font = font(bytes);
            for direction in [rustybuzz::Direction::LeftToRight, rustybuzz::Direction::RightToLeft] {
                for language in ["en", "ar", "he"] {
                    for features in [
                        Vec::new(),
                        vec!["liga=0".parse().unwrap()],
                        vec!["kern=0".parse().unwrap(), "liga=1".parse().unwrap()],
                    ] {
                        let properties = buffer(text, direction, language);
                        let fresh = rustybuzz::ShapePlan::new(
                            font.rustybuzz(), direction, Some(properties.script()),
                            properties.language().as_ref(), &features,
                        );
                        let expected = rustybuzz::shape_with_plan(font.rustybuzz(), &fresh, properties);
                        let expected = format!("{:?}|{:?}", expected.glyph_infos(), expected.glyph_positions());
                        let mut first_plan = None;
                        for _ in 0..2 {
                            let properties = buffer(text, direction, language);
                            let cached = scratch.cached_shape_plan(
                                &font, direction, properties.script(), properties.language(), &features,
                            );
                            let identity = cached as *const rustybuzz::ShapePlan;
                            if let Some(first) = first_plan { assert_eq!(first, identity); }
                            first_plan = Some(identity);
                            let actual = rustybuzz::shape_with_plan(font.rustybuzz(), cached, properties);
                            assert_eq!(expected, format!("{:?}|{:?}", actual.glyph_infos(), actual.glyph_positions()));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shape_plan_cache_bounds_entries_and_distinguishes_reused_font_ids() {
        let first = font(include_bytes!("../fonts/NotoSans-Regular.ttf"));
        let second = font(include_bytes!("../fonts/NotoSansArabic.ttf"));
        assert_eq!(first.id(), second.id(), "separate databases reuse the first font ID");
        let mut scratch = ShapeBuffer::default();
        let direction = rustybuzz::Direction::LeftToRight;
        let script = rustybuzz::script::LATIN;
        scratch.cached_shape_plan(&first, direction, script, None, &[]);
        scratch.cached_shape_plan(&second, direction, script, None, &[]);
        assert_eq!(scratch.shape_plans.len(), 2);
        scratch.cached_shape_plan(&first, direction, rustybuzz::script::ARABIC, None, &[]);
        assert_eq!(scratch.shape_plans.len(), 3, "script is part of the key for the same font");
        for index in 0..SHAPE_PLAN_CACHE_LIMIT + 5 {
            scratch.cached_shape_plan(&first, direction, script,
                Some(format!("en-x-{index}").parse().unwrap()), &[]);
            assert!(scratch.shape_plans.len() <= SHAPE_PLAN_CACHE_LIMIT);
        }
        assert_eq!(scratch.shape_plans.len(), SHAPE_PLAN_CACHE_LIMIT);
        assert!(!scratch.shape_plans.iter().any(|entry| entry.language.is_none()));
        assert_eq!(Arc::strong_count(&second), 1, "eviction releases old font ownership");
    }

    #[test]
    fn shape_plan_cache_skips_oversized_feature_lists() {
        let font = font(include_bytes!("../fonts/NotoSans-Regular.ttf"));
        let mut features = FontFeatures::new();
        for index in 0..SHAPE_PLAN_FEATURE_LIMIT + 1 {
            features.set(FeatureTag::KERNING, (index % 2) as u32);
        }
        let attrs = Attrs::new().font_features(features);
        let mut scratch = ShapeBuffer::default();
        let mut glyphs = Vec::new();
        shape_fallback(&mut scratch, &mut glyphs, &font, "AV", &AttrsList::new(&attrs), 0, 2, false, GlyphRendering::default(), None);
        assert!(!glyphs.is_empty());
        assert!(scratch.shape_plans.is_empty());
    }
}

#[cfg(all(test, feature = "std"))]
mod letter_spacing_tests {
    use super::*;
    use crate::{fontdb, Attrs, Family};

    const TRACKING_EM: f32 = 0.125;
    const EPSILON: f32 = 0.000_01;

    fn font_system() -> FontSystem {
        let mut db = fontdb::Database::new();
        db.load_font_data(include_bytes!("../fonts/NotoSans-Regular.ttf").to_vec());
        db.load_font_data(include_bytes!("../fonts/NotoSansHebrew.ttf").to_vec());
        db.load_font_data(include_bytes!("../fonts/NotoSansArabic.ttf").to_vec());
        FontSystem::new_with_locale_and_db("en-US".into(), db)
    }

    fn shape(text: &str, family: &'static str, spacing: Option<f32>) -> ShapeLine {
        let mut font_system = font_system();
        let mut attrs = Attrs::new().family(Family::Name(family));
        if let Some(spacing) = spacing {
            attrs = attrs.letter_spacing(spacing);
        }
        ShapeLine::new(
            &mut font_system,
            text,
            &AttrsList::new(&attrs),
            Shaping::Advanced,
            8,
        )
    }

    fn glyphs(line: &ShapeLine) -> Vec<&ShapeGlyph> {
        line.spans
            .iter()
            .flat_map(|span| span.words.iter())
            .flat_map(|word| word.glyphs.iter())
            .collect()
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() <= EPSILON,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_same_shaping(left: &ShapeLine, right: &ShapeLine) {
        let left = glyphs(left);
        let right = glyphs(right);
        assert_eq!(left.len(), right.len());
        for (left, right) in left.into_iter().zip(right) {
            assert_eq!(
                (left.start, left.end, left.font_id, left.glyph_id),
                (right.start, right.end, right.font_id, right.glyph_id)
            );
            assert_eq!(left.x_advance.to_bits(), right.x_advance.to_bits());
            assert_eq!(left.y_advance.to_bits(), right.y_advance.to_bits());
            assert_eq!(left.x_offset.to_bits(), right.x_offset.to_bits());
            assert_eq!(left.y_offset.to_bits(), right.y_offset.to_bits());
        }
    }

    #[test]
    fn default_and_explicit_zero_have_identical_shaping() {
        let default = shape("office x\u{301}\u{323}", "Noto Sans", None);
        let zero = shape("office x\u{301}\u{323}", "Noto Sans", Some(0.0));
        assert_same_shaping(&default, &zero);
    }

    #[test]
    fn decomposed_marks_receive_one_advance_per_rustybuzz_cluster() {
        let default = shape("x\u{301}\u{323}y", "Noto Sans", None);
        let tracked = shape("x\u{301}\u{323}y", "Noto Sans", Some(TRACKING_EM));
        assert!(!default.rtl);

        let default_glyphs = glyphs(&default);
        let tracked_glyphs = glyphs(&tracked);
        assert_eq!(default_glyphs.len(), tracked_glyphs.len());

        let mut cluster_count = 0;
        let mut found_multi_glyph_cluster = false;
        let mut start = 0;
        while start < default_glyphs.len() {
            let cluster = default_glyphs[start].start;
            let mut end = start + 1;
            while end < default_glyphs.len() && default_glyphs[end].start == cluster {
                end += 1;
            }
            cluster_count += 1;
            found_multi_glyph_cluster |= end - start > 1;

            for index in start..end - 1 {
                assert_close(
                    tracked_glyphs[index].x_advance,
                    default_glyphs[index].x_advance,
                );
            }
            assert_close(
                tracked_glyphs[end - 1].x_advance,
                default_glyphs[end - 1].x_advance + TRACKING_EM,
            );
            start = end;
        }

        assert!(
            found_multi_glyph_cluster,
            "the test font must keep at least one decomposed mark as a separate glyph"
        );
        let default_width = default.layout(32.0, None, Wrap::None, None, None)[0].w;
        let tracked_width = tracked.layout(32.0, None, Wrap::None, None, None)[0].w;
        assert_close(
            tracked_width - default_width,
            cluster_count as f32 * TRACKING_EM * 32.0,
        );
    }

    #[test]
    fn rtl_cluster_spacing_survives_visual_order_reversal() {
        let text = "ש\u{5b8}ב";
        let default = shape(text, "Noto Sans Hebrew", None);
        let tracked = shape(text, "Noto Sans Hebrew", Some(TRACKING_EM));
        assert!(default.rtl);

        let default_glyphs = glyphs(&default);
        let tracked_glyphs = glyphs(&tracked);
        assert_eq!(default_glyphs.len(), tracked_glyphs.len());

        let mut cluster_count = 0;
        let mut found_multi_glyph_cluster = false;
        let mut start = 0;
        while start < default_glyphs.len() {
            let cluster = default_glyphs[start].start;
            let mut end = start + 1;
            while end < default_glyphs.len() && default_glyphs[end].start == cluster {
                end += 1;
            }
            cluster_count += 1;
            found_multi_glyph_cluster |= end - start > 1;

            assert_close(
                tracked_glyphs[start].x_advance,
                default_glyphs[start].x_advance + TRACKING_EM,
            );
            for index in start + 1..end {
                assert_close(
                    tracked_glyphs[index].x_advance,
                    default_glyphs[index].x_advance,
                );
            }
            start = end;
        }

        assert!(
            found_multi_glyph_cluster,
            "the test font must emit a separate Hebrew mark glyph"
        );
        let default_width = default.layout(32.0, None, Wrap::None, None, None)[0].w;
        let tracked_width = tracked.layout(32.0, None, Wrap::None, None, None)[0].w;
        assert_close(
            tracked_width - default_width,
            cluster_count as f32 * TRACKING_EM * 32.0,
        );

        // With RTL layout, x is decremented before each glyph is placed. The
        // spacing-bearing glyph must therefore be first in stored visual
        // order, so every glyph in a base+mark cluster moves together.
        let default_layout = default.layout(32.0, Some(200.0), Wrap::None, None, None);
        let tracked_layout = tracked.layout(32.0, Some(200.0), Wrap::None, None, None);
        let default_layout = &default_layout[0].glyphs;
        let tracked_layout = &tracked_layout[0].glyphs;
        assert_eq!(default_layout.len(), tracked_layout.len());
        let mut start = 0;
        while start < default_layout.len() {
            let cluster = default_layout[start].start;
            let mut end = start + 1;
            while end < default_layout.len() && default_layout[end].start == cluster {
                end += 1;
            }
            let cluster_shift = tracked_layout[start].x - default_layout[start].x;
            for index in start + 1..end {
                assert_close(
                    tracked_layout[index].x - default_layout[index].x,
                    cluster_shift,
                );
            }
            start = end;
        }
    }

    #[test]
    fn cursive_arabic_joins_are_preserved_but_space_is_tracked() {
        let joined = "خالصة";
        let default_joined = shape(joined, "Noto Sans Arabic", None);
        let tracked_joined = shape(joined, "Noto Sans Arabic", Some(TRACKING_EM));
        assert_same_shaping(&default_joined, &tracked_joined);

        let text = "خالصة كلمة";
        let space_start = text.find(' ').unwrap();
        let default = shape(text, "Noto Sans Arabic", None);
        let tracked = shape(text, "Noto Sans Arabic", Some(TRACKING_EM));
        let default_glyphs = glyphs(&default);
        let tracked_glyphs = glyphs(&tracked);
        assert_eq!(default_glyphs.len(), tracked_glyphs.len());

        let mut changed = 0;
        for (default, tracked) in default_glyphs.into_iter().zip(tracked_glyphs) {
            let delta = tracked.x_advance - default.x_advance;
            if default.start == space_start {
                assert_close(delta, TRACKING_EM);
                changed += 1;
            } else {
                assert_close(delta, 0.0);
            }
        }
        assert_eq!(changed, 1, "only the actual word separator is tracked");

        let default_width = default.layout(32.0, None, Wrap::None, None, None)[0].w;
        let tracked_width = tracked.layout(32.0, None, Wrap::None, None, None)[0].w;
        assert_close(tracked_width - default_width, TRACKING_EM * 32.0);
    }
}
