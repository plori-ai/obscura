pub(super) mod channels;
use super::DomTree;
use crate::{Dimension, FilterOperation as Filter, LayoutStyle, TextShadow};
use obscura_dom::tree::NodeId;
use std::borrow::Cow;
use std::collections::HashMap;

fn primitives(tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>, reference: &str) -> Option<Pipeline<'static>> {
    let fragment = crate::style::image_values::url_fragment(reference)?;
    let id = tree.get_element_by_id(&fragment)?;
    let filter = tree.borrow_node(id)?;
    if !filter.as_element().is_some_and(|el| el.local.as_ref() == "filter" && el.ns.as_ref() == "http://www.w3.org/2000/svg")
        || filter.get_attribute("primitiveUnits") == Some("objectBoundingBox") { return None; }
    let rendered = std::iter::once(id).chain(tree.ancestors(id)).all(|n| {
        styles.get(&n).is_none_or(|s| s.display != crate::Display::None && !s.ancestor_display_none)
    });
    let filter_space = if rendered {
        std::iter::once(id).chain(tree.ancestors(id)).find_map(|n| {
            styles.get(&n)?.svg_paint.as_ref()?.get("color-interpolation-filters").map(String::as_str)
        }).unwrap_or("linearRGB")
    } else {
        filter.get_attribute("color-interpolation-filters").unwrap_or("auto")
    };
    let mut list = Vec::new();
    let mut steps = Vec::new();
    let mut previous = None;
    for child in tree.children(id) {
        let node = tree.borrow_node(child)?;
        let Some(element) = node.as_element() else { continue; };
        let name = element.local.as_ref();
        if matches!(name, "title" | "desc" | "metadata") { continue; }
        if let Some(input) = node.get_attribute("in") {
            if input == "SourceGraphic" { list.clear(); steps.clear(); }
            else if Some(input) != previous.as_deref() { return None; }
        }
        let number = |key, default| node.get_attribute(key).map_or(Some(default), |v| v.parse::<f32>().ok().filter(|v| v.is_finite()));
        let sigma = |default| {
            let Some(v) = node.get_attribute("stdDeviation") else { return Some([default; 2]); };
            let mut values = v.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|v| !v.is_empty());
            let first = values.next()?.parse::<f32>().ok().filter(|v| v.is_finite())?;
            let second = values.next().map_or(Some(first), |v| v.parse().ok().filter(|v: &f32| v.is_finite()))?;
            values.next().is_none().then_some([first, second])
        };
        let space = if rendered {
            styles.get(&child).and_then(|s| s.svg_paint.as_deref())
                .and_then(|values| values.get("color-interpolation-filters")).map(String::as_str)
        } else { node.get_attribute("color-interpolation-filters") };
        let linear = space.unwrap_or(filter_space).eq_ignore_ascii_case("linearRGB");
        previous = node.get_attribute("result").map(String::from);
        let step = match name {
            "feColorMatrix" if node.get_attribute("type").unwrap_or("matrix") == "matrix" => Some(Step::Color(channels::matrix(&node, linear)?)),
            "feComponentTransfer" => Some(Step::Color(channels::transfer(tree, child, linear)?)),
            "feGaussianBlur" => match used_sigma(sigma(0.)?) {
                None => continue,
                Some([x, y]) if x == y => { list.push(Filter::Blur(Dimension::Px(x))); continue; }
                Some(sigma) => Some(Step::Blur(sigma)),
            },
            _ => None,
        };
        if let Some(step) = step {
            steps.push((list.len(), step));
            continue;
        }
        let operation = match name {
            "feDropShadow" => {
                let property = |key| styles.get(&child).and_then(|s| s.svg_paint.as_ref())
                    .and_then(|m| m.get(key)).map(String::as_str).or_else(|| node.get_attribute(key));
                let mut color = property("flood-color").and_then(crate::style::parse_color).unwrap_or([0, 0, 0, 255]);
                let opacity = property("flood-opacity").and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.);
                color[3] = (f32::from(color[3]) * opacity.clamp(0., 1.)).round() as u8;
                let offset = [number("dx", 2.)?, number("dy", 2.)?];
                match used_sigma(sigma(2.)?).unwrap_or([0.; 2]) {
                    [x, y] if x == y => Filter::DropShadow(TextShadow { offset_x: Dimension::Px(offset[0]),
                        offset_y: Dimension::Px(offset[1]), blur: Dimension::Px(x), color: Some(crate::color::CssColor::Rgba(color)) }),
                    sigma => {
                        steps.push((list.len(), Step::Shadow { offset, sigma, color }));
                        continue;
                    }
                }
            }
            "feColorMatrix" if node.get_attribute("type") == Some("saturate") => Filter::Saturate(number("values", 1.)?),
            "feColorMatrix" if node.get_attribute("type") == Some("hueRotate") => Filter::HueRotate(number("values", 0.)?),
            _ => return None,
        };
        list.push(operation);
    }
    Some(Pipeline { css: Cow::Owned(list), steps })
}

/// The used deviations of a blur: a negative axis does not blur, and `None` when neither axis blurs (as in Chrome).
fn used_sigma(sigma: [f32; 2]) -> Option<[f32; 2]> {
    let sigma = sigma.map(|s| s.max(0.));
    sigma.iter().any(|s| *s > 0.).then_some(sigma)
}

enum Step {
    Color(channels::Kernel),
    Blur([f32; 2]),
    Shadow { offset: [f32; 2], sigma: [f32; 2], color: [u8; 4] },
}

/// One filter operation; blur deviations and shadow offsets are in CSS pixels.
pub(super) enum Pass<'a> {
    Css(&'a Filter),
    Color(&'a channels::Kernel),
    Blur([f32; 2]),
    Shadow { offset: [f32; 2], sigma: [f32; 2], color: [u8; 4] },
}

pub(super) struct Pipeline<'a> {
    pub(super) css: Cow<'a, [Filter]>,
    steps: Vec<(usize, Step)>,
}

impl Pipeline<'_> {
    pub(super) fn into_owned(self) -> Pipeline<'static> {
        Pipeline { css: Cow::Owned(self.css.into_owned()), steps: self.steps }
    }

    /// The extent, in CSS pixels, that the blurs and shadows outside `css` can add around the source.
    pub(super) fn margin(&self) -> f32 {
        self.steps.iter().map(|(_, step)| match step {
            Step::Color(_) => 0.,
            Step::Blur(sigma) => 3. * sigma[0].max(sigma[1]),
            Step::Shadow { offset, sigma, .. } => 3. * sigma[0].max(sigma[1]) + offset[0].abs().max(offset[1].abs()),
        }).sum()
    }

    pub(super) fn passes(&self) -> impl Iterator<Item = Pass<'_>> {
        let mut i = 0;
        let mut steps = self.steps.iter().peekable();
        std::iter::from_fn(move || {
            if let Some((_, step)) = steps.next_if(|(offset, _)| *offset == i) {
                return Some(match step {
                    Step::Color(kernel) => Pass::Color(kernel),
                    Step::Blur(sigma) => Pass::Blur(*sigma),
                    Step::Shadow { offset, sigma, color } => Pass::Shadow { offset: *offset, sigma: *sigma, color: *color },
                });
            }
            let op = self.css.get(i)?;
            i += 1;
            Some(Pass::Css(crate::style::filter_math::used(op)))
        })
    }
}

pub(super) fn expand<'a>(ops: &'a [Filter], tree: &DomTree, styles: &HashMap<NodeId, LayoutStyle>) -> Pipeline<'a> {
    if !ops.iter().any(|op| matches!(op, Filter::Url(_))) { return Pipeline { css: Cow::Borrowed(ops), steps: Vec::new() }; }
    let mut list = Vec::new();
    let mut steps = Vec::new();
    for op in ops {
        if let Filter::Url(reference) = op {
            let Some(reference) = primitives(tree, styles, reference) else { return Pipeline { css: Cow::Borrowed(&[]), steps: Vec::new() }; };
            steps.extend(reference.steps.into_iter().map(|(i, step)| (list.len() + i, step)));
            list.extend(reference.css.into_owned());
        } else {
            list.push(op.clone());
        }
    }
    Pipeline { css: Cow::Owned(list), steps }
}

#[cfg(test)]
mod tests {
    use obscura_dom::tree_sink::parse_html;

    fn render(filter: &str, css: &str) -> tiny_skia::Pixmap {
        let page = format!(
            r#"<body style="margin:0;background:white"><svg width="0" height="0"><filter id="f" x="-100%" y="-100%" width="300%" height="300%">{filter}</filter></svg><div style="position:absolute;left:20px;top:20px;width:20px;height:20px;background:black;filter:{css}"></div></body>"#
        );
        super::super::paint_dom(&parse_html(&page), (60., 60.), None).unwrap()
    }

    fn red(p: &tiny_skia::Pixmap, x: u32, y: u32) -> u8 {
        p.pixel(x, y).unwrap().demultiply().red()
    }

    #[test]
    fn blur_deviations_apply_per_axis() {
        let horizontal = render(r#"<feGaussianBlur stdDeviation="4 0"/>"#, "url(#f)");
        let vertical = render(r#"<feGaussianBlur stdDeviation="0,4"/>"#, "url(#f)");
        assert!(red(&horizontal, 17, 30) < 250 && red(&horizontal, 30, 17) == 255);
        for y in 0..60 {
            for x in 0..60 {
                assert_eq!(red(&horizontal, x, y), red(&vertical, y, x), "{x},{y}");
            }
        }
        let negative = render(r#"<feGaussianBlur stdDeviation="-2 3"/>"#, "url(#f)");
        assert!(negative.data() == render(r#"<feGaussianBlur stdDeviation="0 3"/>"#, "url(#f)").data());
        assert!(render(r#"<feGaussianBlur stdDeviation="3 3"/>"#, "url(#f)").data() == render("", "blur(3px)").data());
        assert!(render(r#"<feGaussianBlur stdDeviation="0 -1"/>"#, "url(#f)").data() == render("", "none").data());
    }

    #[test]
    fn drop_shadow_deviations_apply_per_axis() {
        let shadow = render(r#"<feDropShadow dx="0" dy="0" stdDeviation="0 3" flood-color="black"/>"#, "url(#f)");
        assert!(red(&shadow, 30, 17) < 250 && red(&shadow, 17, 30) == 255);
        let unblurred = render(r#"<feDropShadow dx="8" dy="0" stdDeviation="-1" flood-color="black"/>"#, "url(#f)");
        assert_eq!((red(&unblurred, 45, 30), red(&unblurred, 49, 30)), (0, 255));
    }
}
