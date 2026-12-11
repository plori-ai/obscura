use super::{Matrix4, Rect};

type Point = [f64; 2];
pub(crate) type Line = [f64; 3];

pub(crate) struct Part<T> {
    pub item: T,
    pub cuts: Vec<Line>,
}

struct Polygon<T> {
    part: Part<T>,
    depth: Line,
    world: Matrix4,
    vertices: Vec<Point>,
}

pub(crate) fn map_line(line: Line, matrix: Matrix4) -> Line {
    [0,4,12].map(|column| {
        let m = &matrix.0[column..column+4];
        line[0]*f64::from(m[0]) + line[1]*f64::from(m[1]) + line[2]*f64::from(m[3])
    })
}

fn evaluate([a,b,c]: Line, [x,y]: Point) -> f64 { a*x + b*y + c }

pub(crate) fn clip(vertices: &[Point], line: Line) -> Vec<Point> {
    let Some(&last) = vertices.last() else { return Vec::new(); };
    let mut previous = last;
    let mut start = evaluate(line, previous);
    let mut out = Vec::with_capacity(vertices.len()+1);
    for &current in vertices {
        let end = evaluate(line, current);
        if start.signum() != end.signum() && start != 0. && end != 0. {
            let t = start / (start-end);
            out.push([previous[0] + t*(current[0]-previous[0]), previous[1] + t*(current[1]-previous[1])]);
        }
        if end >= 0. { out.push(current); }
        previous = current;
        start = end;
    }
    out
}

impl<T: Copy> Polygon<T> {
    fn split(self, pivot: Line, behind: &mut Vec<Self>, coplanar: &mut Vec<Part<T>>, ahead: &mut Vec<Self>) {
        let delta = std::array::from_fn(|i| self.depth[i] - pivot[i]);
        let line = map_line(delta, self.world);
        let mut negative = false;
        let mut positive = false;
        for &point in &self.vertices {
            let d = evaluate(line, point);
            negative |= d < 0.;
            positive |= d > 0.;
        }
        match (negative, positive) {
            (true,true) => {
                let opposite = line.map(|v| -v);
                let mut cuts = self.part.cuts.clone();
                cuts.push(opposite);
                behind.push(Self {
                    part: Part {item:self.part.item, cuts}, depth:self.depth, world:self.world,
                    vertices:clip(&self.vertices, opposite),
                });
                let vertices = clip(&self.vertices, line);
                let mut front = self;
                front.vertices = vertices;
                front.part.cuts.push(line);
                ahead.push(front);
            }
            (true,false) => behind.push(self),
            (false,true) => ahead.push(self),
            (false,false) => coplanar.push(self.part),
        }
    }
}

pub(crate) fn partition<T: Copy>(
    items: &[T], geometry: impl Fn(T) -> (Matrix4, Rect), split_budget: usize,
) -> Option<Vec<Part<T>>> {
    enum Visit<T> { Partition(Vec<Polygon<T>>), Emit(Vec<Part<T>>) }
    let input = items.iter().map(|&item| {
        let (world, r) = geometry(item);
        let left = f64::from(r.x);
        let top = f64::from(r.y);
        let right = left + f64::from(r.width);
        let bottom = top + f64::from(r.height);
        let vertices = clip(&[[left,top],[right,top],[right,bottom],[left,bottom]], map_line([0.,0.,1.],world));
        Polygon { part:Part {item, cuts:Vec::new()}, depth:world.depth_equation().map(f64::from), world, vertices }
    }).collect();
    let mut pending = vec![Visit::Partition(input)];
    let mut output = Vec::new();
    let mut splits = 0usize;
    while let Some(visit) = pending.pop() {
        let polygons = match visit {
            Visit::Emit(parts) => { output.extend(parts); continue; }
            Visit::Partition(polygons) => polygons,
        };
        let count = polygons.len();
        let mut iter = polygons.into_iter();
        let Some(pivot) = iter.next() else { continue; };
        let depth = pivot.depth;
        let mut equal = vec![pivot.part];
        let mut behind = Vec::new();
        let mut ahead = Vec::new();
        for polygon in iter { polygon.split(depth,&mut behind,&mut equal,&mut ahead); }
        splits += behind.len() + ahead.len() + equal.len() - count;
        if splits > split_budget { return None; }
        if !ahead.is_empty() { pending.push(Visit::Partition(ahead)); }
        pending.push(Visit::Emit(equal));
        if !behind.is_empty() { pending.push(Visit::Partition(behind)); }
    }
    Some(output)
}
