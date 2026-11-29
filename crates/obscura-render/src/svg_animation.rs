mod motion;

use obscura_dom::{
    DomTree,
    tree::{Node, NodeId},
};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub struct SvgTimeline {
    document_loaded: bool,
    clocks: HashMap<NodeId, (u64, f64, bool)>,
    pending_targets: HashMap<NodeId, (u64, NodeId, f64)>,
    instances: HashMap<NodeId, (u64, Vec<f64>, Vec<f64>)>,
}

fn finite(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn clock(value: &str) -> Option<f64> {
    let value = value.trim();
    if value == "indefinite" {
        return Some(f64::INFINITY);
    }
    if value.contains(':') {
        // SMIL Timing: Full-clock-value and Partial-clock-value; minutes and seconds are two digits from 00 to 59.
        let mut parts: Vec<&str> = value.split(':').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let seconds = parts.pop()?;
        let (whole, fraction) = seconds.split_once('.').map_or((seconds, None), |(w, f)| (w, Some(f)));
        let two_digits = |s: &str| (s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<f64>().ok()).flatten()
            .filter(|v| *v < 60.);
        let mut total = two_digits(whole)?;
        if let Some(fraction) = fraction {
            if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            total += format!("0.{fraction}").parse::<f64>().ok()?;
        }
        total += two_digits(parts.pop()?)? * 60.;
        if let Some(hours) = parts.pop() {
            if hours.is_empty() || !hours.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            total += hours.parse::<f64>().ok()? * 3600.;
        }
        return total.is_finite().then_some(total);
    }
    for (suffix, scale) in [("min", 60.), ("ms", 0.001), ("s", 1.), ("h", 3600.)] {
        if let Some(number) = value.strip_suffix(suffix) {
            return finite(number).map(|v| v * scale);
        }
    }
    finite(value)
}

pub(crate) fn is_animation_element(node: &Node) -> bool {
    node.as_element().is_some_and(|tag| {
        tag.ns.as_ref() == "http://www.w3.org/2000/svg"
            && matches!(
                tag.local.as_ref(),
                "animate" | "set" | "animateTransform" | "animateMotion"
            )
    })
}

fn root(tree: &DomTree, id: NodeId) -> Option<NodeId> {
    let mut current = Some(id);
    let mut svg = None;
    while let Some(id) = current {
        let node = tree.borrow_node(id)?;
        let Some(name) = node.as_element() else { break };
        if name.ns.as_ref() != "http://www.w3.org/2000/svg" {
            break;
        }
        if name.local.as_ref() == "svg" {
            svg = Some(id);
        }
        current = node.parent;
    }
    svg
}

fn duration(node: &Node) -> Option<f64> {
    clock(node.get_attribute("dur").unwrap_or("indefinite")).filter(|d| *d > 0.)
}

impl SvgTimeline {
    pub(crate) fn retain_nodes(&mut self, keep: &mut impl FnMut(NodeId) -> bool) {
        self.clocks.retain(|id, _| keep(*id));
        self.instances.retain(|id, _| keep(*id));
        self.pending_targets.retain(|id, _| keep(*id));
    }

    pub fn target_changed(&mut self, tree: &DomTree, id: NodeId, namespaced: bool, now: f64) {
        let Some(node) = tree.borrow_node(id) else { return };
        if !is_animation_element(&node) || (namespaced && node.get_attribute_ns("", "href").is_some()) { return; }
        let Some(root) = root(tree, id) else { return };
        let Some(generation) = tree.node_allocation_generation(id) else { return };
        let (time, _) = self.time(tree, root, now);
        self.pending_targets.insert(id, (generation, root, time));
    }

    /// SMIL: the document time container begins at the document's load (or when a frame clock starts); until then its time is zero.
    pub fn set_document_loaded(&mut self, loaded: bool) {
        self.document_loaded = loaded;
    }

    fn time(&self, tree: &DomTree, root: NodeId, now: f64) -> (f64, bool) {
        if let Some(&(generation, offset, paused)) = self.clocks.get(&root) {
            if tree.node_allocation_generation(root) == Some(generation) {
                return (if paused { offset } else { now + offset }, paused);
            }
        }
        (if self.document_loaded { now } else { 0. }, false)
    }

    pub fn control(&mut self, tree: &DomTree, id: NodeId, action: &str, arg: f64, now: f64) -> f64 {
        let Some(root) = root(tree, id) else {
            return f64::NAN;
        };
        let (time, paused) = self.time(tree, root, now);
        match action {
            "time" => return time,
            "paused" => return if paused { 1. } else { 0. },
            "phase" => {
                return self
                    .interval(tree, id, time, &mut 64)
                    .filter(|(_, end, _)| time < *end)
                    .map_or(-1., |(begin, _, dur)| ((time - begin) / dur).floor());
            }
            "next" => {
                if paused {
                    return f64::INFINITY;
                }
                let Some(node) = tree.borrow_node(id) else {
                    return f64::INFINITY;
                };
                let future = node
                    .get_attribute("begin")
                    .unwrap_or("0")
                    .split(';')
                    .filter_map(|s| self.spec_time(tree, s, time, &mut 64))
                    .filter(|v| *v > time)
                    .chain(
                        self.instances
                            .get(&id)
                            .into_iter()
                            .flat_map(|s| s.1.iter().copied())
                            .filter(|v| *v > time),
                    )
                    .fold(f64::INFINITY, f64::min);
                let boundary = self
                    .interval(tree, id, time, &mut 64)
                    .filter(|(_, end, _)| *end > time)
                    .map_or(future, |(begin, end, dur)| {
                        future
                            .min(end)
                            .min(begin + (((time - begin) / dur).floor() + 1.) * dur)
                    });
                return boundary - time;
            }
            "duration" => {
                return tree
                    .borrow_node(id)
                    .and_then(|node| duration(&node))
                    .unwrap_or(f64::NAN);
            }
            "start" => {
                return self
                    .interval(tree, id, time, &mut 64)
                    .map_or(f64::NAN, |(begin, _, _)| begin);
            }
            "pause" | "unpause" | "seek" => {
                let time = if action == "seek" { arg.max(0.) } else { time };
                let paused = action == "pause" || (action == "seek" && paused);
                if action == "seek" || action == "unpause" { self.pending_targets.retain(|_, entry| entry.1 != root); }
                self.clocks.insert(
                    root,
                    (
                        tree.node_allocation_generation(root).unwrap_or(0),
                        if paused { time } else { time - now },
                        paused,
                    ),
                );
            }
            "begin" | "end" => {
                let generation = tree.node_allocation_generation(id).unwrap_or(0);
                let entry = self.instances.entry(id).or_default();
                if generation != entry.0 {
                    *entry = (generation, Vec::new(), Vec::new());
                }
                let times = if action == "begin" {
                    &mut entry.1
                } else {
                    &mut entry.2
                };
                let value = time + arg;
                if let Err(index) = times.binary_search_by(|t| t.total_cmp(&value)) {
                    times.insert(index, value);
                }
            }
            _ => return f64::NAN,
        }
        time
    }

    fn spec_time(&self, tree: &DomTree, spec: &str, time: f64, budget: &mut usize) -> Option<f64> {
        if let Some(v) = clock(spec) {
            return Some(v);
        }
        let (id, event) = spec.trim().rsplit_once('.')?;
        let (end, offset) = if let Some(offset) = event.strip_prefix("begin") {
            (false, offset)
        } else {
            (true, event.strip_prefix("end")?)
        };
        let offset = if offset.trim().is_empty() {
            0.
        } else {
            clock(offset.trim())?
        };
        let id = tree.get_element_by_id(&id.replace("\\.", "."))?;
        let (begin, finish, _) = self.interval(tree, id, time, budget)?;
        Some(if end { finish } else { begin } + offset)
    }

    fn interval(
        &self,
        tree: &DomTree,
        id: NodeId,
        time: f64,
        budget: &mut usize,
    ) -> Option<(f64, f64, f64)> {
        *budget = budget.checked_sub(1)?;
        let node = tree.borrow_node(id)?;
        let dur = duration(&node)?;
        let instance = self
            .instances
            .get(&id)
            .filter(|s| Some(s.0) == tree.node_allocation_generation(id));
        let specs = node.get_attribute("begin").unwrap_or("0");
        let self_end = |s: &str| {
            s.trim()
                .strip_suffix(".end")
                .is_some_and(|source| node.get_attribute("id") == Some(source))
        };
        let mut begin = specs
            .split(';')
            .filter(|s| !self_end(s))
            .filter_map(|s| self.spec_time(tree, s, time, budget))
            .chain(instance.into_iter().flat_map(|s| s.1.iter().copied()))
            .filter(|v| *v <= time)
            .max_by(f64::total_cmp)?;
        let repeats = match node.get_attribute("repeatCount") {
            Some("indefinite") => f64::INFINITY,
            Some(value) => finite(value).filter(|v| *v > 0.)?,
            None => 1.,
        };
        let length = dur * repeats;
        if length.is_finite() && length > 0. && specs.split(';').any(self_end) {
            begin += ((time - begin) / length).floor() * length;
        }
        let end = node
            .get_attribute("end")
            .into_iter()
            .flat_map(|v| v.split(';'))
            .filter_map(|s| self.spec_time(tree, s, time, budget))
            .chain(instance.into_iter().flat_map(|s| s.2.iter().copied()))
            .filter(|v| *v >= begin)
            .fold(begin + dur * repeats, f64::min);
        Some((begin, end, dur))
    }

    fn visit(
        &self,
        tree: &DomTree,
        id: NodeId,
        now: f64,
        only: Option<&str>,
        mut apply: impl FnMut(&str, String),
    ) -> bool {
        let Some(target) = tree.borrow_node(id) else {
            return false;
        };
        let mut clock = None;
        let mut active = false;
        let mut values = BTreeMap::new();
        let mut children = std::iter::successors(target.first_child, |&id| tree.borrow_node(id)?.next_sibling)
            .take(tree.len()).filter(|&id| tree.with_node(id, |n| is_animation_element(n) && n.svg_animation_href().is_none()).unwrap_or(false));
        let linked = tree.linked_svg_animations(id);
        let mut ordered;
        let iter: &mut dyn Iterator<Item = NodeId> = if linked.is_empty() {
            &mut children
        } else {
            let mut nodes: Vec<_> = children.chain(linked).collect();
            if nodes.len() > 1 {
                nodes.sort_by_cached_key(|&id| {
                    let mut chain = tree.ancestors(id);
                    chain.reverse();
                    chain.push(id);
                    chain.windows(2).map(|pair| tree.children(pair[0]).iter().position(|&id| id == pair[1]).unwrap_or(0)).collect::<Vec<_>>()
                });
            }
            ordered = nodes.into_iter();
            &mut ordered
        };
        let mut contributions = Vec::new();
        for id in iter {
            let Some(node) = tree.borrow_node(id) else { continue; };
            let Some(tag) = node.as_element() else { continue; };
            let moving = tag.local.as_ref() == "animateMotion";
            let Some(name) = (if moving {
                Some("#motion")
            } else {
                node.get_attribute("attributeName")
            }) else {
                continue;
            };
            if only.is_some_and(|key| key != name) || (!moving && !animatable(name)) {
                continue;
            }
            let (time, paused) = *clock.get_or_insert_with(|| {
                root(tree, id).map_or((now, false), |root| self.time(tree, root, now))
            });
            if self.pending_targets.get(&id).is_some_and(|(generation, _, pending_time)|
                tree.node_allocation_generation(id) == Some(*generation) && *pending_time == time) {
                active |= !paused;
                continue;
            }
            let Some((begin, end, dur)) = self.interval(tree, id, time, &mut 64) else {
                active |= !paused && node.get_attribute("begin") != Some("indefinite");
                continue;
            };
            active |= !paused && time < end;
            if time >= end && node.get_attribute("fill") != Some("freeze") {
                continue;
            }
            let local = (time.min(end) - begin) / dur;
            let finished = time >= end && local > 0. && local.fract() == 0.;
            let progress = if finished { 1. } else { local.fract() };
            let iteration = if finished { local - 1. } else { local.floor() };
            contributions.push((begin, id, name.to_owned(), moving, progress, iteration));
        }
        // SMIL sandwich: a later begin has higher priority, and document order breaks ties (the sort is stable).
        contributions.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id, name, moving, progress, iteration) in contributions {
            let Some(node) = tree.borrow_node(id) else { continue; };
            let name = name.as_str();
            let base = values
                .get(name)
                .map(String::as_str)
                .or_else(|| target.get_attribute(name))
                .unwrap_or("0");
            let value = if moving {
                motion::sample(tree, &node, progress, iteration).map(|v| {
                    if base != "0" && node.get_attribute("additive") == Some("sum") {
                        format!("{base} {v}")
                    } else {
                        v
                    }
                })
            } else {
                sample(&node, name, base, progress, iteration)
            };
            if let Some(value) = value {
                values.insert(name.to_owned(), value);
            }
        }
        for (name, value) in values {
            apply(&name, value);
        }
        active
    }

    pub fn animated_value(
        &self,
        tree: &DomTree,
        id: NodeId,
        name: &str,
        now: f64,
    ) -> Option<String> {
        let mut value = None;
        self.visit(tree, id, now, Some(name), |_, v| value = Some(v));
        value
    }

    pub(crate) fn sample_style(
        &self,
        tree: &DomTree,
        id: NodeId,
        now: f64,
        style: &mut crate::LayoutStyle,
    ) -> bool {
        let mut motion = None;
        let active = self.visit(tree, id, now, None, |name, value| {
            if name == "#motion" {
                motion = Some(value);
                return;
            }
            style
                .svg_animated
                .get_or_insert_with(Default::default)
                .insert(name.to_owned(), value);
        });
        if let Some(motion) = motion {
            let values = style.svg_animated.get_or_insert_with(Default::default);
            let authored = tree.borrow_node(id);
            let base = values
                .get("transform")
                .map(String::as_str)
                .or_else(|| authored.as_ref()?.get_attribute("transform"))
                .unwrap_or("");
            values.insert("transform".into(), format!("{base} {motion}"));
        }
        active
    }
}

pub(crate) fn apply_sampled_properties(style: &mut crate::LayoutStyle) {
    if let Some(values) = style.svg_animated.take() {
        for (name, value) in values.iter() {
            if name == "d" {
                if let Some(css) = crate::svg_style::path_property(value) {
                    style.svg_paint.get_or_insert_with(Default::default).insert("d", css);
                }
            } else if let Some(&name) = crate::svg_style::GEOMETRY.iter().find(|g| **g == name.as_str()) {
                match crate::svg_style::GeometryLength::parse(value) {
                    Some(length) => crate::svg_style::set_geometry(style, name, length),
                    None => { style.svg_paint.get_or_insert_with(Default::default).insert(name, value.clone()); }
                }
            } else if crate::style::svg_css_presentation_attribute(name) {
                crate::style::apply_value(style, name, value);
            }
        }
        style.svg_animated = Some(values);
    }
}

fn animatable(name: &str) -> bool {
    crate::style::svg_css_presentation_attribute(name)
        || crate::svg_style::GEOMETRY.contains(&name)
        || matches!(
            name,
            "d" | "transform"
                | "viewBox"
                | "points"
                | "x1"
                | "x2"
                | "y1"
                | "y2"
                | "width"
                | "height"
                | "offset"
                | "stdDeviation"
                | "pathLength"
                | "startOffset"
                | "baseFrequency"
                | "radius"
                | "scale"
                | "dx"
                | "dy"
                | "textLength"
                | "orient" | "kernelUnitLength" | "kernelMatrix" | "order" | "targetX" | "targetY"
                | "divisor" | "bias" | "preserveAlpha" | "preserveAspectRatio" | "result" | "filterUnits"
                | "lengthAdjust"
                | "xChannelSelector"
                | "yChannelSelector"
                | "edgeMode"
                | "gradientTransform" | "patternTransform" | "spreadMethod" | "gradientUnits" | "patternUnits"
                | "patternContentUnits" | "clipPathUnits" | "maskUnits" | "maskContentUnits" | "primitiveUnits"
                | "markerUnits" | "markerWidth" | "markerHeight" | "refX" | "refY" | "fx" | "fy" | "fr"
                | "method" | "spacing" | "rotate" | "target" | "operator" | "type" | "stitchTiles" | "numOctaves"
                | "seed" | "in" | "in2" | "mode" | "k1" | "k2" | "k3" | "k4" | "values" | "tableValues" | "slope"
                | "intercept" | "amplitude" | "exponent" | "surfaceScale" | "diffuseConstant" | "specularConstant"
                | "specularExponent" | "azimuth" | "elevation" | "limitingConeAngle" | "pointsAtX" | "pointsAtY"
                | "pointsAtZ" | "z"
        )
}

/// A SMIL semicolon-separated list; whitespace around items and one trailing semicolon are allowed.
pub(super) fn value_list(value: &str) -> Vec<&str> {
    let value = value.trim();
    value.strip_suffix(';').unwrap_or(value).split(';').map(str::trim).collect()
}

fn numbers(value: &str) -> Option<Vec<f64>> {
    let values: Vec<_> = value
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .map(finite)
        .collect::<Option<_>>()?;
    (!values.is_empty()).then_some(values)
}

/// One animated number: a sum of unit components, interpolated per component so
/// percentages and font-relative units resolve later in the target's context.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Length {
    number: f64,
    percent: f64,
    em: f64,
    ex: f64,
}

impl Length {
    fn mix(self, other: Self, x: f64, y: f64) -> Self {
        let weigh = |a: f64, b: f64| weighted(a, b, x, y);
        Self {
            number: weigh(self.number, other.number),
            percent: weigh(self.percent, other.percent),
            em: weigh(self.em, other.em),
            ex: weigh(self.ex, other.ex),
        }
    }

    fn is_finite(self) -> bool {
        [self.number, self.percent, self.em, self.ex].iter().all(|v| v.is_finite())
    }

    fn distance(self, other: Self) -> f64 {
        let d = self.mix(other, 1., -1.);
        d.number * d.number + d.percent * d.percent + d.em * d.em + d.ex * d.ex
    }

    fn css(self) -> String {
        let parts: Vec<_> = [(self.percent, "%"), (self.number, ""), (self.em, "em"), (self.ex, "ex")]
            .into_iter()
            .filter(|(v, _)| *v != 0.)
            .collect();
        match parts.as_slice() {
            [] => "0".into(),
            [(v, unit)] => format!("{v}{unit}"),
            [(first, unit), rest @ ..] => {
                let mut out = format!("calc({first}{}", if unit.is_empty() { "px" } else { unit });
                for (v, unit) in rest {
                    out.push_str(if *v < 0. { " - " } else { " + " });
                    out.push_str(&format!("{}{}", v.abs(), if unit.is_empty() { "px" } else { unit }));
                }
                out.push(')');
                out
            }
        }
    }
}

/// `a * x + b * y`; an interpolation (weights summing to one) is computed as `a + (b - a) * y`, exact for equal ends.
fn weighted(a: f64, b: f64, x: f64, y: f64) -> f64 {
    if (x + y - 1.).abs() < 1e-12 { a + (b - a) * y } else { a * x + b * y }
}

fn is_length(name: &str) -> bool {
    matches!(
        name,
        "x" | "y"
            | "cx"
            | "cy"
            | "r"
            | "rx"
            | "ry"
            | "x1"
            | "x2"
            | "y1"
            | "y2"
            | "width"
            | "height"
            | "dx"
            | "dy"
            | "textLength"
            | "startOffset"
            | "stroke-width"
    )
}

fn coordinates(name: &str, value: &str) -> Option<Vec<Length>> {
    if name == "orient" {
        let angle = value.parse::<svgtypes::Angle>().ok()?.to_degrees();
        return angle.is_finite().then(|| vec![Length { number: angle, ..Length::default() }]);
    }
    if !is_length(name) {
        return numbers(value).map(|v| v.into_iter().map(|number| Length { number, ..Length::default() }).collect());
    }
    if let Some(length) = math_length(value) {
        return Some(vec![length]);
    }
    use svgtypes::LengthUnit;
    let values: Vec<_> = svgtypes::LengthListParser::from(value)
        .map(|length| {
            let length = length.ok()?;
            let n = length.number;
            let mut value = Length::default();
            match length.unit {
                LengthUnit::None | LengthUnit::Px => value.number = n,
                LengthUnit::In => value.number = n * 96.,
                LengthUnit::Cm => value.number = n * 96. / 2.54,
                LengthUnit::Mm => value.number = n * 96. / 25.4,
                LengthUnit::Pt => value.number = n * 96. / 72.,
                LengthUnit::Pc => value.number = n * 16.,
                LengthUnit::Percent => value.percent = n,
                LengthUnit::Em => value.em = n,
                LengthUnit::Ex => value.ex = n,
            }
            value.is_finite().then_some(value)
        })
        .collect::<Option<_>>()?;
    (!values.is_empty()).then_some(values)
}

/// A CSS math function in an SVG length (SVG 2 lengths are CSS lengths), split into its number, percentage
/// and em parts; it must be linear in each, which `min()` or `max()` over mixed units is not.
fn math_length(value: &str) -> Option<Length> {
    let value = value.trim();
    if !value.ends_with(')') || !value.contains('(') {
        return None;
    }
    let at = |em: f32, basis: f32| crate::style::resolve_contextual_length(value, em, 16., 0., 0., basis).map(f64::from);
    let number = at(0., 0.)?;
    let length = Length { number, percent: at(0., 100.)? - number, em: at(1., 0.)? - number, ex: 0. };
    let check = at(2., 300.)?;
    ((check - (number + 2. * length.em + 3. * length.percent)).abs() <= 1e-3 * check.abs().max(1.) && length.is_finite())
        .then_some(length)
}

fn combine(
    name: &str,
    a: &str,
    b: &str,
    pair: bool,
    x: f64,
    y: f64,
) -> Option<String> {
    let transform = |a: f64, b: f64| weighted(a, b, x, y);
    if matches!(name, "color" | "fill" | "stroke" | "stop-color" | "flood-color") {
        let rgba = |value: &str| crate::color::CssColor::parse(value, false, crate::color::BLACK).map(|color| color.to_rgba8());
        let (a, b) = (rgba(a)?, rgba(b)?);
        let channels = std::array::from_fn(|i| transform(a[i] as f64, b[i] as f64).round().clamp(0., 255.) as u8);
        return Some(crate::color::CssColor::Rgba(channels).to_css());
    }
    if name == "d" {
        use crate::style::shape_commands::CommandPath;
        let a = CommandPath::from_svg(a, false)?;
        let b = CommandPath::from_svg(b, false)?;
        let px = |s: &str| finite(s.strip_suffix("px").unwrap_or(s));
        let path = a.combine(&b, x as f32, y as f32, |a, b| {
            Some(format!("{}px", transform(px(a)?, px(b)?)))
        })?;
        return path.svg(0., 0., |s, _| px(s).map(|n| n as f32));
    }
    let (mut a, mut b) = (coordinates(name, a)?, coordinates(name, b)?);
    if pair && a.len().max(b.len()) == 2 {
        if a.len() == 1 {
            a.push(a[0]);
        }
        if b.len() == 1 {
            b.push(b[0]);
        }
    }
    if a.len() != b.len() {
        return None;
    }
    a.into_iter()
        .zip(b)
        .map(|(a, b)| {
            let n = a.mix(b, x, y);
            n.is_finite().then(|| n.css())
        })
        .collect::<Option<Vec<_>>>()
        .map(|v| v.join(" "))
}

fn sample_color(from: &str, to: &str, fraction: f32) -> Option<String> {
    use crate::color::{BLACK, ColorSpace, CssColor, HueDirection};

    fn endpoint(css: &str) -> Option<(CssColor, u8)> {
        let mut color = CssColor::parse(css, false, BLACK)?;
        let alpha = color.to_rgba8()[3];
        match &mut color {
            CssColor::Rgba(bytes) => bytes[3] = 255,
            CssColor::Legacy(value) | CssColor::Space(value) | CssColor::LinearDisplayP3(value) => {
                value.components[3] = 1.;
            }
        }
        Some((color, alpha))
    }

    let (from, a) = endpoint(from)?;
    let (to, b) = endpoint(to)?;
    let mut rgba = from
        .interpolate(to, ColorSpace::Srgb, HueDirection::Shorter, fraction)
        .to_rgba8();
    rgba[3] = (f32::from(a) + (f32::from(b) - f32::from(a)) * fraction).round() as u8;
    Some(CssColor::Rgba(rgba).to_css())
}

/// Whether `value` parses as a value of the attribute or property `name` (lengths, numbers, colours and paints,
/// path data and the SVG presentation properties); other attributes take any string.
fn valid_value(name: &str, value: &str) -> bool {
    let value = value.trim();
    if value.eq_ignore_ascii_case("inherit") && crate::style::svg_css_presentation_attribute(name) {
        return true;
    }
    if is_length(name) {
        return coordinates(name, value).is_some();
    }
    let color = |v: &str| v.eq_ignore_ascii_case("currentcolor") || crate::color::CssColor::parse(v, false, crate::color::BLACK).is_some();
    match name {
        "fill" | "stroke" => value.eq_ignore_ascii_case("none") || value.starts_with("url(") || color(value),
        "color" | "stop-color" | "flood-color" | "lighting-color" => color(value),
        "offset" => value.strip_suffix('%').unwrap_or(value).trim().parse::<f64>().is_ok_and(f64::is_finite),
        "d" => crate::style::shape_commands::CommandPath::from_svg(value, false).is_some(),
        "transform" | "gradientTransform" | "patternTransform" | "viewBox" | "points" | "rotate" | "values" | "tableValues"
        | "kernelMatrix" | "k1" | "k2" | "k3" | "k4" | "slope" | "intercept" | "amplitude" | "exponent" | "stdDeviation"
        | "baseFrequency" | "radius" | "scale" | "order" | "targetX" | "targetY" | "divisor" | "bias" | "numOctaves" | "seed"
        | "surfaceScale" | "diffuseConstant" | "specularConstant" | "specularExponent" | "azimuth" | "elevation"
        | "limitingConeAngle" | "pointsAtX" | "pointsAtY" | "pointsAtZ" | "z" | "pathLength" | "kernelUnitLength"
        | "markerWidth" | "markerHeight" | "refX" | "refY" | "fx" | "fy" | "fr" => numbers(value).is_some(),
        _ => crate::svg_style::property(name).is_none_or(|property| property.parse(value).is_some()),
    }
}

fn sample(node: &Node, name: &str, base: &str, progress: f64, iteration: f64) -> Option<String> {
    // SVG Animations: an animation with a value that does not parse for the attribute has no effect.
    let authored = node.get_attribute("values").map_or_else(Vec::new, value_list).into_iter()
        .chain(["from", "to", "by"].into_iter().filter_map(|key| node.get_attribute(key)));
    if node.as_element()?.local.as_ref() != "animateTransform" && authored.into_iter().any(|v| !valid_value(name, v)) {
        return None;
    }
    if node.as_element()?.local.as_ref() == "set" {
        return node.get_attribute("to").map(str::to_owned);
    }
    let from = node.get_attribute("from");
    let by = node.get_attribute("by");
    let pair = matches!(name, "stdDeviation" | "baseFrequency" | "radius" | "kernelUnitLength" | "order");
    let by_transform = node.as_element()?.local.as_ref() == "animateTransform" && from.is_none() && by.is_some()
        && node.get_attribute("to").is_none() && node.get_attribute("values").is_none();
    let zero;

    let added;
    let values: Vec<_> = if let Some(values) = node.get_attribute("values") {
        value_list(values)
    } else if let Some(to) = node.get_attribute("to") {
        vec![from.unwrap_or(base), to]
    } else {
        let start = if by_transform {
            zero = numbers(by?)?.iter().map(|_| "0").collect::<Vec<_>>().join(" ");
            zero.as_str()
        } else { from.unwrap_or(base) };
        added = combine(name, start, by?, pair, 1., 1.)?;
        vec![start, added.as_str()]
    };
    if values.iter().any(|v| v.is_empty()) {
        return None;
    }
    let mode = node.get_attribute("calcMode").unwrap_or("linear");
    let numeric = values.iter().all(|v| coordinates(name, v).is_some());
    if !numeric
        && matches!(
            name,
            "x" | "y"
                | "cx"
                | "cy"
                | "r"
                | "rx"
                | "ry"
                | "width"
                | "height"
                | "transform"
                | "viewBox"
                | "stdDeviation"
                | "dx"
                | "dy"
                | "kernelMatrix"
        )
    {
        return None;
    }
    let colors = matches!(
        name,
        "color" | "fill" | "stroke" | "stop-color" | "flood-color"
    );
    let discrete = mode == "discrete" || (!numeric && !colors && name != "d");
    let paced = if mode == "paced" && numeric && values.len() > 1 {
        let mut distances = vec![0.];
        for pair in values.windows(2) {
            let (a, b) = (coordinates(name, pair[0])?, coordinates(name, pair[1])?);
            if a.len() != b.len() {
                return None;
            }
            distances.push(
                distances.last()?
                    + a.into_iter()
                        .zip(b)
                        .map(|(x, y)| x.distance(y))
                        .sum::<f64>()
                        .sqrt(),
            );
        }
        let total = *distances.last()?;
        if total > 0. {
            distances.iter_mut().for_each(|v| *v /= total);
            Some(distances)
        } else {
            None
        }
    } else {
        None
    };
    let (i, fraction) = key_interval(node, paced, values.len(), progress, discrete, mode == "spline")?;
    let mut value = values[i].to_owned();
    if !discrete && i + 1 < values.len() {
        if colors {
            value = sample_color(values[i], values[i + 1], fraction as f32)?;
        } else {
            value = combine(name, values[i], values[i + 1], pair, 1. - fraction, fraction)?;
        }
    }
    if node.get_attribute("accumulate") == Some("sum") && iteration > 0. {
        value = combine(name, &value, values.last()?, pair, 1., iteration)?;
    }
    if node.as_element()?.local.as_ref() == "animateTransform" {
        let kind = node.get_attribute("type").unwrap_or("translate");
        if !matches!(kind, "scale" | "rotate" | "translate" | "skewX" | "skewY") {
            return None;
        }
        value = format!("{kind}({value})");
        if (by_transform || node.get_attribute("additive") == Some("sum")) && base != "0" {
            value = format!("{base} {value}");
        }
    } else if node.get_attribute("additive") == Some("sum")
        && (from.is_some() || node.get_attribute("values").is_some())
    {
        value = combine(name, base, &value, pair, 1., 1.)?;
    }
    if matches!(name, "order" | "targetX" | "targetY") {
        return Some(numbers(&value)?.into_iter().map(|n| n.round().to_string()).collect::<Vec<_>>().join(" "));
    }
    Some(value)
}

/// The value interval at `progress` and the eased fraction through it (SMIL `keyTimes` and `keySplines`).
pub(super) fn key_interval(node: &Node, paced: Option<Vec<f64>>, count: usize, progress: f64, discrete: bool,
    spline: bool) -> Option<(usize, f64)> {
    let times = if let Some(paced) = paced {
        paced
    } else {
        match node.get_attribute("keyTimes") {
            Some(raw) => {
                let v: Vec<_> = value_list(raw).into_iter().map(finite).collect::<Option<_>>()?;
                if v.len() != count
                    || v.first() != Some(&0.)
                    || v.windows(2).any(|w| w[0] > w[1])
                    || v.last()? > &1.
                    || (!discrete && v.last() != Some(&1.))
                {
                    return None;
                }
                v
            }
            None => (0..count)
                .map(|i| i as f64 / (count - usize::from(!discrete)).max(1) as f64)
                .collect(),
        }
    };
    let i = times.partition_point(|&t| t <= progress).saturating_sub(1);
    if discrete || i + 1 >= count {
        return Some((i, 0.));
    }
    let mut fraction = (progress - times[i]) / (times[i + 1] - times[i]);
    if spline {
        let points = numbers(value_list(node.get_attribute("keySplines")?).get(i)?)?;
        if points.len() != 4 || points.iter().any(|v| !(0. ..=1.).contains(v)) {
            return None;
        }
        fraction = crate::css::sample_cubic_bezier(
            [points[0] as f32, points[1] as f32, points[2] as f32, points[3] as f32],
            fraction as f32,
        ) as f64;
    }
    Some((i, fraction))
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_values_follow_the_smil_grammar() {
        for (value, seconds) in [
            ("00:30:01", 1801.), ("00:59:59", 3599.), ("00:00:01.50", 1.5), ("00:01.50", 1.5),
            ("101:00:01", 363601.), ("02:03", 123.), ("1.5s", 1.5), ("250ms", 0.25), ("2min", 120.), ("3", 3.),
        ] {
            assert_eq!(super::clock(value), Some(seconds), "{value}");
        }
        for value in ["01:99:01", "99:01", "01:30:99", "30:99", "00:59:59.", "00:59:9.9", "00:59:.9", "00:59:009",
            ":30:01", "01::01", "5:30", "1:2:3:4"] {
            assert_eq!(super::clock(value), None, "{value}");
        }
    }

    #[test]
    fn css_math_lengths_split_into_linear_unit_parts() {
        let parts = |v: &str| super::coordinates("width", v).map(|l| l.iter().map(|l| [l.number, l.percent, l.em]).collect::<Vec<_>>());
        assert_eq!(parts("calc(5% + 2px)"), Some(vec![[2., 5., 0.]]));
        assert_eq!(parts("calc(2em - 10%)"), Some(vec![[0., -10., 2.]]));
        assert_eq!(super::combine("width", "calc(5% + 2px)", "10px", false, 0.5, 0.5).as_deref(), Some("calc(2.5% + 6px)"));
        assert_eq!(parts("min(5%, 10px)"), None);
    }
}
