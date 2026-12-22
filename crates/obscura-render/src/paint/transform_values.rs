use crate::{Dimension, LayoutStyle, Rect, TransformLength, TransformOp};
use super::{css_number, PreparedRender};

impl PreparedRender {
    /// `filtered` skips ancestors outside the element's ancestor trees, open or closed, as Chrome's offsetParent does.
    pub fn offset_parent(&self, tree: &obscura_dom::DomTree, element: obscura_dom::NodeId, filtered: bool) -> Option<obscura_dom::NodeId> {
        let style = self.layout.styles.get(&element)?;
        if style.display_contents || !self.layout.rects.contains_key(&element) { return None; }
        let html_name = |id| tree.with_node(id, |node| node.as_element().and_then(|name|
            (name.ns.as_ref() == "http://www.w3.org/1999/xhtml").then(|| name.local.clone()))).flatten();
        if html_name(element).is_some_and(|name| matches!(name.as_ref(), "html" | "body")) { return None; }
        let mut fixed = style.position_fixed;
        let mut ancestor = crate::dom::rendered_parent(tree, element);
        while let Some(id) = ancestor {
            ancestor = crate::dom::rendered_parent(tree, id);
            let Some(parent) = self.layout.styles.get(&id) else { continue };
            if parent.display_contents { continue; }
            if filtered && tree.has_shadow_roots() && outside_ancestor_trees(tree, id, element) {
                if parent.position_fixed && self.viewport_fixed.contains(&id) { return None; }
                if fixed && parent.establishes_positioning_containing_block() { fixed = false; }
                continue;
            }
            let foreign_object = tree.with_node(id, |node| node.as_element().is_some_and(|name|
                name.ns.as_ref() == "http://www.w3.org/2000/svg" && name.local.as_ref() == "foreignObject")).unwrap_or(false);
            if foreign_object || parent.establishes_positioning_containing_block() { return Some(id); }
            if !fixed {
                let name = html_name(id);
                if parent.position.is_some() || name.as_ref().is_some_and(|n| n.as_ref() == "body")
                    || style.position.is_none() && name.is_some_and(|n| matches!(n.as_ref(), "td" | "th" | "table")) {
                    return Some(id);
                }
            }
        }
        None
    }

    pub fn computed_transform_list(&self, id: obscura_dom::tree::NodeId) -> Option<String> {
        let style = self.layout.styles.get(&id)?;
        if style.transform_ops.is_empty() { return Some("none".into()); }
        let rect = self.layout.rects.get(&id).copied().unwrap_or_default();
        style.transform_ops.iter().map(|op| function(op, style, &rect, self.root_font_size, self.viewport))
            .collect::<Option<Vec<_>>>().map(|list| list.join(" "))
    }
}

fn outside_ancestor_trees(tree: &obscura_dom::DomTree, ancestor: obscura_dom::NodeId, element: obscura_dom::NodeId) -> bool {
    tree.containing_shadow_root(ancestor).is_some_and(|root| !tree.is_host_including_inclusive_ancestor(root, element))
}

fn function(op: &TransformOp, style: &LayoutStyle, rect: &Rect, root: f32, viewport: (f32,f32)) -> Option<String> {
    use TransformOp::*;
    let length = |v: &TransformLength| {
        if let Some(expr) = &v.expression {
            return crate::style::computed_animation_length(expr, style, root, viewport).unwrap_or_else(|| expr.clone());
        }
        match v.value.resolve(style.font_size.unwrap_or(16.), root, viewport.0/100., viewport.1/100.) {
            Dimension::Percent(p) => format!("{}%", crate::style::math::numeric_text(f64::from(p) * 100.)),
            Dimension::Px(px) => format!("{}px", crate::style::math::numeric_text(f64::from(px))),
            dimension => crate::css::dimension_to_css(dimension),
        }
    };
    let deg = |angle| format!("{}deg", crate::style::math::numeric_text(angle));
    let matrix3d = |m: crate::Matrix4| format!("matrix3d({})", m.0.map(css_number).join(", "));
    Some(match op {
        TranslateAxis(axis,v) => format!("translate{}({})", axis.suffix(), length(v)),
        RotateAxis(axis,v) => format!("rotate{}({})", axis.suffix(), deg(f64::from(*v))),
        ScaleAxis(axis,v) => format!("scale{}({})", axis.suffix(), css_number(*v)),
        Translate(x,y) => {
            let (x,y) = (length(x), length(y));
            if y == "0px" { format!("translate({x})") } else { format!("translate({x}, {y})") }
        }
        Translate3d([x,y,z]) => format!("translate3d({}, {}, {})", length(x), length(y), length(z)),
        Scale(x,y) if x == y => format!("scale({})", css_number(*x)),
        Scale(x,y) => format!("scale({}, {})", css_number(*x), css_number(*y)),
        Scale3d(v) => format!("scale3d({})", v.map(css_number).join(", ")),
        Rotate(a) => format!("rotate({})", deg(f64::from(*a))),
        Rotate3d(axis,a) => format!("rotate3d({}, {})", axis.map(css_number).join(", "), deg(f64::from(*a))),
        SkewX(a) => format!("skewX({})", deg(*a)),
        SkewY(a) => format!("skewY({})", deg(*a)),
        Skew(x,y) if *y == 0. => format!("skew({})", deg(*x)),
        Skew(x,y) => format!("skew({}, {})", deg(*x), deg(*y)),
        Matrix(m) => format!("matrix({})", [m.a,m.b,m.c,m.d,m.e,m.f].map(css_number).join(", ")),
        Matrix3d(m) => matrix3d(*m),
        Perspective(v) if v.value == Dimension::Px(f32::INFINITY) => "perspective(none)".into(),
        Perspective(v) => format!("perspective({})", length(v)),
        AccumulatedMatrix { .. } | InterpolatedMatrix { .. } => {
            let matrix = crate::css::transform_interpolation::matrix(std::slice::from_ref(op), &|v,axis|
                Some(crate::dom::resolve_transform_length(v,axis,style,rect,root,viewport)))?;
            if let Some(m) = matrix.planar_affine().filter(|m| crate::Matrix4::from(*m) == matrix) {
                return function(&Matrix(m), style, rect, root, viewport);
            }
            matrix3d(matrix)
        }
    })
}
