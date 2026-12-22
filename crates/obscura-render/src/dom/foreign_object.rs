use super::{layout_cascaded, DomLayout, DomTree, NodeId, ReplacedIntrinsicMap};
use crate::{Affine2, Dimension, Display, Matrix4, Rect};
use std::collections::{HashMap, HashSet};

impl DomLayout {
    pub(crate) fn prepare_foreign_objects(
        &mut self,
        tree: &DomTree,
        viewport: (f32, f32),
        intrinsic: &ReplacedIntrinsicMap,
        make_text_engine: &mut super::LayoutTextEngine<'_>,
        shape_images: &mut super::ShapeImages,
        forced: Option<NodeId>,
    ) {
        let mut completed = HashMap::new();
        let mut nodes = std::mem::take(&mut self.foreign_nodes);
        nodes.sort_by_cached_key(|&id| std::cmp::Reverse(tree.ancestors(id).len()));
        for id in nodes {
            let Some((_, area)) = self.foreign_viewport(tree, id, viewport) else {
                continue;
            };
            let mut styles = HashMap::new();
            let mut props = HashMap::new();
            let mut inner = HashMap::new();
            for child in std::iter::once(id).chain(tree.descendants(id)) {
                if let Some(style) = self.styles.get(&child) {
                    styles.insert(child, style.clone());
                }
                if let Some(value) = self.custom_properties.get(&child) {
                    props.insert(child, value.clone());
                }
                if let Some(layout) = completed.remove(&child) {
                    inner.insert(child, layout);
                }
            }
            let Some(style) = styles.get_mut(&id) else {
                continue;
            };
            if style.svg_transform_reference.as_deref().is_some_and(|reference| reference.matrix.is_some()) {
                style.transform_ops.clear();
                style.individual_translate = None;
                style.individual_rotate = None;
                style.individual_scale = None;
            }
            style.display = Display::Block;
            style.is_inline_block = false;
            style.flow_root = true;
            style.position = Some(taffy::Position::Relative);
            style.containing_block_triggers |= crate::CB_TRIGGER_TRANSFORM;
            style.width = Dimension::Px(area.width);
            style.height = Dimension::Px(area.height);
            style.size_expressions = Default::default();
            style.margin = Default::default();
            style.margin_percent = Default::default();
            style.margin_relative = Default::default();
            style.margin_expressions = Default::default();
            let local_target = forced.filter(|target| styles.contains_key(target));
            let mut local = layout_cascaded(
                tree,
                (area.width, area.height),
                intrinsic,
                make_text_engine,
                styles,
                props,
                Some(HashSet::new()),
                Some(id),
                None,
                Some(shape_images),
                local_target,
            );
            local.install_foreign_layouts(tree, viewport, inner);
            completed.insert(id, Box::new(local));
        }
        self.install_foreign_layouts(tree, viewport, completed);
    }

    fn install_foreign_layouts(
        &mut self,
        tree: &DomTree,
        viewport: (f32, f32),
        objects: HashMap<NodeId, Box<DomLayout>>,
    ) {
        for (&id, local) in &objects {
            let Some((_, area)) = self.foreign_viewport(tree, id, viewport) else {
                continue;
            };
            let Some((_, origin, mut matrix)) = self.svg_user_to_document(tree, id, viewport) else { continue; };
            let (x, y) = (origin.x + area.x, origin.y + area.y);
            matrix = matrix.then(Matrix4::translate(area.x, area.y, 0.));
            for (&child, rect) in &local.rects {
                self.rects.insert(
                    child,
                    Rect {
                        x: rect.x + x,
                        y: rect.y + y,
                        ..*rect
                    },
                );
                let child_matrix = matrix
                    .then(local.transforms.get(&child).copied().unwrap_or_default())
                    .then(Matrix4::translate(-x, -y, 0.));
                if child_matrix == Matrix4::IDENTITY {
                    self.transforms.remove(&child);
                } else {
                    self.transforms.insert(child, child_matrix);
                }
                if let Some(t) = child_matrix.planar_affine().filter(|t| t.is_translation()) {
                    self.translates.insert(child, (t.e, t.f));
                } else {
                    self.translates.remove(&child);
                }
            }
        }
        self.foreign_objects = objects;
    }

    pub(crate) fn svg_user_to_document(&self, tree: &DomTree, id: NodeId, viewport: (f32, f32)) -> Option<(NodeId, Rect, Matrix4)> {
        let chain: Vec<_> = tree
            .ancestors(id)
            .into_iter()
            .take_while(|&id| {
                tree.with_node(id, |node| {
                    node.as_element().is_some_and(|el| {
                        el.ns.as_ref() == "http://www.w3.org/2000/svg"
                            && el.local.as_ref() != "foreignObject"
                    })
                })
                .unwrap_or(false)
            })
            .collect();
        let &svg = chain.last()?;
        let origin = *self.rects.get(&svg)?;
        let content = crate::style::transform_box::content_rect(self.styles.get(&svg)?, &origin);
        let mut size = (content.width, content.height);
        let mut matrix = self
            .transforms
            .get(&svg)
            .copied()
            .unwrap_or_default()
            .then(Matrix4::translate(content.x, content.y, 0.));
        for node_id in chain.iter().rev().copied().chain(std::iter::once(id)) {
            let Some(node) = tree.borrow_node(node_id) else {
                continue;
            };
            let value = |key| {
                self.styles
                    .get(&node_id)
                    .and_then(|style| style.svg_animated.as_deref())
                    .and_then(|attrs| attrs.get(key))
                    .map(String::as_str)
                    .or_else(|| node.get_attribute(key))
            };
            if node_id != svg {
                let css = self.styles.get(&node_id).and_then(|s| s.svg_transform_reference.as_deref())
                    .and_then(|reference| reference.matrix);
                if let Some(css) = css {
                    matrix = matrix.then(css.into());
                } else if let Some(t) =
                    value("transform").and_then(|v| v.parse::<svgtypes::Transform>().ok())
                {
                    matrix = matrix.then(
                        Affine2 {
                            a: t.a as f32,
                            b: t.b as f32,
                            c: t.c as f32,
                            d: t.d as f32,
                            e: t.e as f32,
                            f: t.f as f32,
                        }
                        .into(),
                    );
                }
            }
            if !node
                .as_element()
                .is_some_and(|el| el.local.as_ref() == "svg")
            {
                continue;
            }
            if node_id == svg {
                let scale = tree.svg_view_scale(svg);
                if scale != 1. { matrix = matrix.then(Affine2::scale(scale, scale).into()); }
            }
            if node_id != svg {
                let length = |key, basis, default| {
                    value(key)
                        .and_then(|v| {
                            crate::style::resolve_contextual_length(
                                v,
                                16.,
                                16.,
                                viewport.0 / 100.,
                                viewport.1 / 100.,
                                basis,
                            )
                            .or_else(|| v.parse().ok())
                        })
                        .unwrap_or(default)
                };
                matrix = matrix.then(Matrix4::translate(
                    length("x", size.0, 0.),
                    length("y", size.1, 0.),
                    0.,
                ));
                size = (
                    length("width", size.0, size.0),
                    length("height", size.1, size.1),
                );
            }
            if let Some(v) = value("viewBox").and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
            {
                if v.w <= 0. || v.h <= 0. {
                    continue;
                }
                let aspect = value("preserveAspectRatio")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or_default();
                matrix = matrix.then(view_box_transform(size, v, aspect));
                size = (v.w as f32, v.h as f32);
            }
        }
        Some((svg, origin, matrix))
    }

    pub(crate) fn foreign_viewport(
        &self,
        tree: &DomTree,
        id: NodeId,
        viewport: (f32, f32),
    ) -> Option<(NodeId, Rect)> {
        let root = tree.ancestors(id).into_iter().find(|&id| {
            tree.with_node(id, |node| {
                node.as_element()
                    .is_some_and(|el| el.local.as_ref() == "svg")
            })
            .unwrap_or(false)
        })?;
        let svg = tree.borrow_node(root)?;
        let (w, h) = svg
            .get_attribute("viewBox")
            .and_then(|v| v.parse::<svgtypes::ViewBox>().ok())
            .map(|v| (v.w as f32, v.h as f32))
            .or_else(|| self.rects.get(&root).map(|r| (r.width, r.height)))?;
        let node = tree.borrow_node(id)?;
        let style = self.styles.get(&id)?;
        let value = |name: &str, basis| {
            let token = style
                .svg_paint
                .as_ref()
                .and_then(|p| p.get(name))
                .map(String::as_str)
                .or_else(|| node.get_attribute(name))
                .unwrap_or("0");
            token
                .parse::<f32>()
                .ok()
                .or_else(|| {
                    crate::style::resolve_contextual_length(
                        token,
                        style.font_size.unwrap_or(16.),
                        16.,
                        viewport.0 / 100.,
                        viewport.1 / 100.,
                        basis,
                    )
                })
                .unwrap_or(0.)
        };
        let size = |dim: Dimension, basis| {
            crate::dom::resolve_translate(
                dim.resolve(
                    style.font_size.unwrap_or(16.),
                    16.,
                    viewport.0 / 100.,
                    viewport.1 / 100.,
                ),
                basis,
            )
        };
        let area = Rect {
            x: value("x", w),
            y: value("y", h),
            width: size(style.width, w),
            height: size(style.height, h),
        };
        (area.width > 0. && area.height > 0.).then_some((root, area))
    }
}

fn view_box_transform(
    size: (f32, f32),
    view: svgtypes::ViewBox,
    aspect: svgtypes::AspectRatio,
) -> Matrix4 {
    use svgtypes::Align::*;
    let (mut sx, mut sy) = (size.0 / view.w as f32, size.1 / view.h as f32);
    let (mut dx, mut dy) = (0., 0.);
    if aspect.align != None {
        sx = if aspect.slice { sx.max(sy) } else { sx.min(sy) };
        sy = sx;
        let (w, h) = (size.0 - sx * view.w as f32, size.1 - sy * view.h as f32);
        dx = match aspect.align {
            XMidYMin | XMidYMid | XMidYMax => w / 2.,
            XMaxYMin | XMaxYMid | XMaxYMax => w,
            _ => 0.,
        };
        dy = match aspect.align {
            XMinYMid | XMidYMid | XMaxYMid => h / 2.,
            XMinYMax | XMidYMax | XMaxYMax => h,
            _ => 0.,
        };
    }
    Matrix4::translate(dx - view.x as f32 * sx, dy - view.y as f32 * sy, 0.)
        .then(Matrix4::scale(sx, sy, 1.))
}
