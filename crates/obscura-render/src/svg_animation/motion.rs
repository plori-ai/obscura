use super::{finite, numbers};
use kurbo::{BezPath, Point};
use obscura_dom::svg_path::PathMetrics;
use obscura_dom::{DomTree, tree::Node};
use std::rc::Rc;

fn point(value: &str) -> Option<Point> {
    let values = numbers(value)?;
    if let [x, y] = values[..] {
        Some(Point::new(x, y))
    } else {
        None
    }
}

fn path(tree: &DomTree, node: &Node) -> Option<(Rc<PathMetrics>, bool)> {
    if let Some(mpath) = tree.find_child(node.id, |n| {
        n.as_element().is_some_and(|e| e.local.as_ref() == "mpath")
    }) {
        let mpath = tree.borrow_node(mpath)?;
        let href = mpath
            .get_attribute("href")
            .or_else(|| mpath.get_attribute("xlink:href"))?;
        let target = tree.borrow_node(tree.get_element_by_id(href.strip_prefix('#')?)?)?;
        return Some((PathMetrics::of(target.get_attribute("d")?)?, false));
    }
    if let Some(data) = node.get_attribute("path") {
        return Some((PathMetrics::of(data)?, false));
    }
    let mut path = BezPath::new();
    if let Some(values) = node.get_attribute("values") {
        for (i, value) in super::value_list(values).into_iter().enumerate() {
            let p = point(value)?;
            if i == 0 {
                path.move_to(p);
            } else {
                path.line_to(p);
            }
        }
    } else {
        let start = point(node.get_attribute("from").unwrap_or("0,0"))?;
        let end = if let Some(to) = node.get_attribute("to") {
            point(to)?
        } else {
            start + point(node.get_attribute("by")?)?.to_vec2()
        };
        path.move_to(start);
        path.line_to(end);
    }
    let first = match path.elements().first()? {
        kurbo::PathEl::MoveTo(p) => *p,
        _ => return None,
    };
    Some((Rc::new(PathMetrics::new(&path, first)?), true))
}

pub(super) fn sample(tree: &DomTree, node: &Node, progress: f64, iteration: f64) -> Option<String> {
    let (path, values) = path(tree, node)?;
    let mode = node.get_attribute("calcMode").unwrap_or("paced");
    let (discrete, spline) = (mode == "discrete", mode == "spline");
    let vertices = path.vertices();
    let (mut p, angle) = match node.get_attribute("keyPoints") {
        Some(raw) => {
            let points: Vec<_> = super::value_list(raw).into_iter().map(finite).collect::<Option<_>>()?;
            if points.iter().any(|v| !(0. ..=1.).contains(v)) {
                return None;
            }
            node.get_attribute("keyTimes")?;
            let (i, f) = super::key_interval(node, None, points.len(), progress, discrete, spline)?;
            let fraction = points.get(i + 1).map_or(points[i], |next| points[i] + (next - points[i]) * f);
            path.at(path.total() * fraction)
        }
        None if discrete => {
            let (i, _) = super::key_interval(node, None, vertices.len(), progress, true, false)?;
            (vertices[i], 0.)
        }
        None if values && vertices.len() > 1 && mode != "paced" => {
            let (i, f) = super::key_interval(node, None, vertices.len(), progress, false, spline)?;
            let (from, to) = (vertices[i], vertices.get(i + 1).copied().unwrap_or(vertices[i]));
            (from.lerp(to, f), (to - from).atan2().to_degrees())
        }
        None => path.at(path.total() * progress),
    };
    if node.get_attribute("accumulate") == Some("sum") && iteration > 0. {
        p += path.end().to_vec2() * iteration;
    }
    let angle = match node.get_attribute("rotate") {
        Some("auto") => angle,
        Some("auto-reverse") => angle + 180.,
        Some(value) => finite(value).unwrap_or(0.),
        None => 0.,
    };
    Some(format!("translate({} {}) rotate({angle})", p.x, p.y))
}

