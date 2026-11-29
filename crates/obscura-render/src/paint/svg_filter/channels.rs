use crate::color::ColorSpace;
use obscura_dom::tree::{DomTree, Node, NodeId};

fn numbers(node: &Node, attribute: &str) -> Option<Vec<f32>> {
    svgtypes::NumberListParser::from(node.get_attribute(attribute)?)
        .map(|value| value.ok().map(|n| n as f32).filter(|n| n.is_finite()))
        .collect()
}

pub(super) fn matrix(node: &Node, linear: bool) -> Option<Kernel> {
    let values = numbers(node, "values")?;
    Some(Kernel::Matrix(values.try_into().ok()?, linear))
}

pub(super) fn transfer(tree: &DomTree, id: NodeId, linear: bool) -> Option<Kernel> {
    let identity = std::array::from_fn(|i| i as u8);
    let conversion = |from: ColorSpace, to: ColorSpace| -> [u8; 256] {
        if !linear { return identity; }
        std::array::from_fn(|i| (from.convert(to, [i as f32 / 255.; 3])[0] * 255.).round() as u8)
    };
    let to_working = conversion(ColorSpace::Srgb, ColorSpace::LinearSrgb);
    let to_output = conversion(ColorSpace::LinearSrgb, ColorSpace::Srgb);
    let mut channels = [std::array::from_fn(|i| to_output[usize::from(to_working[i])]); 4];
    channels[3] = identity;
    for child in tree.children(id) {
        let node = tree.borrow_node(child)?;
        let Some(element) = node.as_element() else { continue };
        let channel = match element.local.as_ref() {
            "feFuncR" => 0, "feFuncG" => 1, "feFuncB" => 2, "feFuncA" => 3, _ => continue,
        };
        let kind = node.get_attribute("type").unwrap_or("identity");
        let table = numbers(&node, "tableValues").unwrap_or_default();
        let parameter = |key, default| node.get_attribute(key).map_or(Some(default), |s| s.parse::<f32>().ok().filter(|n| n.is_finite()));
        let (slope, intercept) = (parameter("slope",1.)?, parameter("intercept",0.)?);
        let (amplitude, exponent, offset) = (parameter("amplitude",1.)?, parameter("exponent",1.)?, parameter("offset",0.)?);
        channels[channel] = std::array::from_fn(|i| {
            let value = if channel == 3 { i as f32 } else { f32::from(to_working[i]) } / 255.;
            let result = match kind {
                "linear" => slope * value + intercept,
                "gamma" => amplitude * value.powf(exponent) + offset,
                "table" if !table.is_empty() => {
                    let p = (table.len() - 1) as f32 * value;
                    let j = (p as usize).min(table.len()-1);
                    table[j] + p.fract() * (table[(j+1).min(table.len()-1)] - table[j])
                }
                "discrete" if !table.is_empty() => table[((value * table.len() as f32) as usize).min(table.len()-1)],
                _ => value,
            }.clamp(0.,1.);
            let byte = (result * 255.) as u8;
            if channel == 3 { byte } else { to_output[usize::from(byte)] }
        });
    }
    Some(Kernel::Transfer(Box::new(channels)))
}

pub(in crate::paint) enum Kernel {
    Matrix([f32; 20], bool),
    Transfer(Box<[[u8; 256]; 4]>),
}

impl Kernel {
    pub(in crate::paint) fn apply(&self, pixels: &mut tiny_skia::Pixmap) {
        match self {
            Self::Matrix(matrix, linear) => apply(pixels, |rgba| matrix_pixel(matrix, *linear, rgba)),
            Self::Transfer(table) => apply(pixels, |rgba| std::array::from_fn(|i| table[i][usize::from(rgba[i])])),
        }
    }
}

fn apply(pixmap: &mut tiny_skia::Pixmap, mut operation: impl FnMut([u8;4]) -> [u8;4]) {
    for pixel in pixmap.pixels_mut() {
        let color = pixel.demultiply();
        let [r,g,b,a] = operation([color.red(), color.green(), color.blue(), color.alpha()]);
        *pixel = tiny_skia::ColorU8::from_rgba(r,g,b,a).premultiply();
    }
}

fn matrix_pixel(matrix: &[f32;20], linear: bool, rgba: [u8;4]) -> [u8;4] {
    let [r,g,b,a] = rgba.map(|v| f32::from(v)/255.);
    let rgb = if linear { ColorSpace::Srgb.convert(ColorSpace::LinearSrgb,[r,g,b]) } else { [r,g,b] };
    let [r,g,b,a] = std::array::from_fn(|i| {
        let m = &matrix[i*5..i*5+5];
        (m[0]*rgb[0]+m[1]*rgb[1]+m[2]*rgb[2]+m[3]*a+m[4]).clamp(0.,1.)
    });
    let [r,g,b] = if linear { ColorSpace::LinearSrgb.convert(ColorSpace::Srgb,[r,g,b]) } else { [r,g,b] };
    [r,g,b,a].map(|v| (v * 255.).round() as u8)
}
