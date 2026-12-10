use super::*;
use crate::style::longhands;
use crate::css::view_pseudos::{Capture, Subject, ViewRole, ViewSelector};

struct Layer {
    name: String,
    rect: crate::Rect,
    image: Option<Pixmap>,
    classes: Vec<String>,
    captured: Vec<(&'static str, String)>,
    element: NodeId,
}

const CAPTURED_GROUP_PROPERTIES: [&str; 5] =
    ["writing-mode", "text-orientation", "mix-blend-mode", "backdrop-filter", "color-scheme"];

pub struct ViewSnapshot {
    layers: Vec<Layer>,
    by_name: HashMap<String, usize>,
    viewport: (f32, f32),
    images: HashMap<String, SnapshotPair>,
    canvas: Option<Layer>,
    pub bytes: usize,
}

impl ViewSnapshot {
    pub fn capture(tree: &DomTree, prepared: &mut PreparedRender, resources: &mut RenderResourceCache,
        scroll: &ResolvedScrollState, canvas: &dyn CanvasSurfaceSource, scope: NodeId, document: bool,
        budget: usize) -> Option<Self> {
        let viewport = prepared.viewport;
        let view = crate::Rect { x: 0., y: 0., width: viewport.0, height: viewport.1 };
        let style = prepared.layout.styles.get(&scope)?;
        if style.display == crate::Display::None || style.display_contents ||
            !document && crate::is_inline_level_box(style) && !style.is_inline_block && !style.is_replaced_box { return None; }
        let scope_rect = if document { view } else { prepared.viewport_rect_with_scroll(scope, scroll)? };
        let scope_paint = if document { tree.document() } else { scope };
        let mut names = HashSet::new();
        let mut nodes = Vec::new();
        let mut scope_name = longhands::raw(style, "view-transition-name").to_string();
        if document && !style.longhands.as_ref().is_some_and(|map| map.contains_key("view-transition-name")) {
            scope_name = "root".into();
        }
        if scope_name == "match-element" || scope_name == "auto" { scope_name = format!("-ua-vt-{}", scope.raw()); }
        if scope_name != "none" { names.insert(scope_name.clone()); }
        nodes.push((scope_paint, String::new(), scope_rect));
        let mut named_nodes = HashSet::new();
        let mut excluded = HashSet::new();
        for node in tree.descendants(scope) {
            let Some(style) = prepared.layout.styles.get(&node) else { continue };
            if crate::dom::rendered_parent(tree, node).is_some_and(|id| excluded.contains(&id)) ||
                longhands::raw(style, "view-transition-scope") == "all" || style.display == crate::Display::None {
                excluded.insert(node);
                continue;
            }
            if style.display_contents { continue; }
            let name = longhands::raw(style, "view-transition-name");
            if name == "none" { continue; }
            let name = if name == "match-element" || name == "auto" { format!("-ua-vt-{}", node.raw()) } else { name.to_string() };
            if !names.insert(name.clone()) { return None; }
            let Some(rect) = prepared.viewport_rect_with_scroll(node, scroll) else { continue };
            named_nodes.insert(node);
            nodes.push((node, name, rect));
        }
        let mut order = PaintOrder::for_scope(tree, &prepared.layout, Some(scope_paint));
        for steps in order.groups.values_mut() {
            steps.retain(|(_, step)| !matches!(step, PaintStep::Group(id) if named_nodes.contains(id)));
        }
        let mut layers = Vec::new();
        let mut bytes: usize = 0;
        let root_scroll = scroll.root_offset();
        for (node, mut name, rect) in nodes {
            let region = CaptureRegion::new(rect.x, rect.y, rect.width.ceil().max(1.), rect.height.ceil().max(1.), 1.);
            let (w, h, _, _) = checked_capture_dimensions(region, true).ok()?;
            bytes = bytes.checked_add((w as usize).checked_mul(h as usize)?.checked_mul(4)?)?;
            if bytes > budget { return None; }
            let page = document && node == scope_paint;
            let background = page.then(|| canvas_background_source(tree, &prepared.layout)).flatten();
            resources.text_fills.begin_paint();
            let blends = page && order.blend_backdrops.contains(&tree.document());
            let (pixels, beneath) = if page { root_surface(w, h, [255; 4], &prepared.layout, background, 1., blends, None)? } else { (Pixmap::new(w, h)?, None) };
            let image = paint_laid_dom_scrolled(tree, viewport, prepared.base_url.as_deref(), root_scroll, Some(scroll),
                None, pixels, resources, &prepared.selected_images, canvas, &prepared.svg_fonts, prepared.content_size,
                &prepared.viewport_fixed, &prepared.sticky, &prepared.scroll_tree, &order, &mut prepared.layout,
                (!page).then_some(node), None, None, None, None, Some((rect.width, rect.height)), (-rect.x, -rect.y), 1., false, background)
                .and_then(|image| composite_beneath(image, beneath))?;
            if node == scope_paint && scope_name != "none" { name = scope_name.clone(); }
            let class_source = if node == scope_paint { scope } else { node };
            let classes = prepared.layout.styles.get(&class_source).map(|style|
                crate::css::view_pseudos::class_list(longhands::raw(style, "view-transition-class"))).unwrap_or_default();
            let captured = prepared.layout.styles.get(&class_source).map(|style| {
                let mut values = prepared.computed_style_values(style, None);
                CAPTURED_GROUP_PROPERTIES.iter().filter_map(|&name| Some((name, values.remove(name)?))).collect()
            }).unwrap_or_default();
            layers.push(Layer { name, rect, image: Some(image), classes, captured, element: class_source });
        }
        let by_name = layers.iter().enumerate().map(|(i, layer)| (layer.name.clone(), i)).collect();
        let canvas = if document {
            let region = CaptureRegion::new(0., 0., view.width.ceil().max(1.), view.height.ceil().max(1.), 1.);
            let (w, h, _, _) = checked_capture_dimensions(region, true).ok()?;
            bytes = bytes.checked_add((w as usize).checked_mul(h as usize)?.checked_mul(4)?)?;
            if bytes > budget { return None; }
            let mut image = Pixmap::new(w, h)?;
            let layout = &prepared.layout;
            if let Some(background) = canvas_background_source(tree, layout) {
                if let (Some(style), Some(root_style), Some(root_rect)) = (layout.styles.get(&background.source),
                    layout.styles.get(&background.root), layout.rects.get(&background.root).copied()) {
                    let base = layout.translates.get(&background.root).copied().unwrap_or((0., 0.));
                    let movement = scroll.movement_for(background.root);
                    let origin = crate::Rect { x: root_rect.x + base.0 + movement.0, y: root_rect.y + base.1 + movement.1, ..root_rect };
                    let surface = paint_surface_rect(&image, 1.);
                    paint_canvas_background(&mut image, style, root_style, &origin, &surface, prepared.root_font_size,
                        viewport, prepared.base_url.as_deref(), resources, 1.);
                }
            }
            Some(Layer { name: String::new(), rect: view, image: Some(image), classes: Vec::new(), captured: Vec::new(), element: scope })
        } else { None };
        Some(Self { layers, by_name, viewport, bytes, images: HashMap::new(), canvas })
    }

    pub fn captured_elements(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.layers.iter().filter(|layer| !layer.name.is_empty()).map(|layer| layer.element)
    }

    pub fn groups(&self) -> impl Iterator<Item = (&str, crate::Rect)> + '_ {
        self.layers.iter().filter(|layer| !layer.name.is_empty()).map(|layer| (layer.name.as_str(), layer.rect))
    }

    pub fn release_superseded_pixels(&mut self) {
        if let Some(image) = self.canvas.take().and_then(|layer| layer.image) {
            self.bytes -= image.data().len();
        }
        if let Some(image) = self.by_name.get("").and_then(|&i| self.layers[i].image.take()) {
            self.bytes -= image.data().len();
        }
    }

    pub fn same_viewport(&self, other: &Self) -> bool { self.viewport == other.viewport }

    pub fn sample(&mut self, new: &Self, prepared: &PreparedRender, tree: &DomTree, scope: NodeId,
        cache: &mut crate::css::StylesheetCache, timeline: &crate::AnimationTimelineState, media: crate::CssMediaType) -> Option<()> {
        let mut images = std::mem::take(&mut self.images);
        images.clear();
        let mut cascade = ViewCascade::new(prepared, tree, scope, media, cache, timeline)?;
        let (overlay, names) = cascade.tree(self, new)?;
        let mut viewport = crate::LayoutNode::leaf(crate::LayoutStyle {
            width:crate::Dimension::Px(prepared.viewport.0), height:crate::Dimension::Px(prepared.viewport.1),
            font_size:Some(prepared.root_font_size), ..Default::default()
        });
        viewport.children.push(overlay);
        let layout = crate::layout(&viewport, prepared.viewport);
        let overlay = &viewport.children[0];
        let layout = &layout.children[0];
        let root_box = SnapshotBox::default().child(&cascade, &overlay.style, layout.border_box);
        for ((name,group),bounds) in names.into_iter().zip(&overlay.children).zip(&layout.children) {
            let pair = &group.children[0];
            let pair_rect = &bounds.children[0];
            let parent = root_box.child(&cascade,&group.style,bounds.border_box)
                .child(&cascade,&pair.style,pair_rect.border_box);
            let mut children = pair.children.iter().zip(&pair_rect.children);
            let mut image = |layer: &Layer| {
                let (node,rect) = children.next()?;
                let area = parent.child(&cascade,&node.style,rect.border_box);
                (area.visible && !node.style.visibility_hidden.unwrap_or(false)).then_some(SnapshotImage {
                    matrix:area.matrix.then(crate::Matrix4::scale(rect.border_box.width/layer.image.as_ref()?.width() as f32,
                        rect.border_box.height/layer.image.as_ref()?.height() as f32,1.)),
                    opacity:node.style.opacity.unwrap_or(1.), blend:pixmap_blend_mode(node.style.mix_blend_mode),
                })
            };
            let old_image = self.by_name.get(name).and_then(|&i| image(&self.layers[i]));
            let new_image = new.by_name.get(name).and_then(|&i| image(&new.layers[i]));
            images.insert(name.to_owned(), SnapshotPair {old_image, new_image, opacity:parent.opacity,
                blend:pixmap_blend_mode(group.style.mix_blend_mode)});
        }
        self.images = images;
        Some(())
    }

    pub fn composite(&self, next: Option<&Self>, surface: &mut Pixmap, region: CaptureRegion, scroll: (f32,f32), background: Option<[u8;4]>) {
        let to_surface = crate::Matrix4::scale(surface.width() as f32/region.width, surface.height() as f32/region.height, 1.)
            .then(crate::Matrix4::translate(scroll.0-region.x, scroll.1-region.y, 0.));
        let target = crate::Rect { width: surface.width() as f32, height: surface.height() as f32, ..Default::default() };
        if let Some([r,g,b,a]) = background {
            let color = tiny_skia::Color::from_rgba8(r,g,b,a);
            surface.fill(color);
            crate::recording::clear(surface, color);
            if let Some(canvas) = next.unwrap_or(self).canvas.as_ref() {
                SnapshotImage::at(canvas.rect).draw(canvas, surface, target, to_surface);
            }
        }
        if let Some(next) = next {
            for name in self.layers.iter().map(|l| &l.name).chain(next.layers.iter().filter(|l| !self.by_name.contains_key(&l.name)).map(|l| &l.name)) {
                let new = next.by_name.get(name).map(|&i| &next.layers[i]);
                if name.is_empty() {
                    if let Some(layer) = new { SnapshotImage::at(layer.rect).draw(layer, surface, target, to_surface); }
                    continue;
                }
                let Some(pair) = self.images.get(name) else { continue };
                pair.draw(self.by_name.get(name).map(|&i| &self.layers[i]), new, surface, target, to_surface);
            }
        } else {
            for layer in &self.layers { SnapshotImage::at(layer.rect).draw(layer, surface, target, to_surface); }
        }
    }
}

#[derive(Clone, Copy)]
struct SnapshotBox {
    matrix: crate::Matrix4,
    opacity: f32,
    visible: bool,
}

impl Default for SnapshotBox {
    fn default() -> Self { Self { matrix:crate::Matrix4::IDENTITY, opacity:1., visible:true } }
}

impl SnapshotBox {
    fn child(self, cascade: &ViewCascade, style: &crate::LayoutStyle, rect: crate::Rect) -> Self {
        let prepared = cascade.prepared;
        let (x,y) = (rect.x,rect.y);
        let rect = crate::Rect { x:0., y:0., ..rect };
        let transform = crate::dom::resolved_element_transform(cascade.tree, cascade.scope, style, &rect,
            &prepared.layout.rects, &prepared.layout.styles, prepared.root_font_size, prepared.viewport);
        Self { matrix:self.matrix.then(crate::Matrix4::translate(x,y,0.)).then(transform),
            opacity:self.opacity*style.opacity.unwrap_or(1.), visible:self.visible && style.display != crate::Display::None }
    }
}

#[derive(Clone, Copy)]
struct SnapshotImage {
    matrix: crate::Matrix4,
    opacity: f32,
    blend: tiny_skia::BlendMode,
}

impl SnapshotImage {
    fn at(rect: crate::Rect) -> Self {
        Self { matrix:crate::Matrix4::translate(rect.x,rect.y,0.).then(crate::Matrix4::scale(
            rect.width/rect.width.ceil().max(1.), rect.height/rect.height.ceil().max(1.),1.)),
            opacity:1., blend:tiny_skia::BlendMode::SourceOver }
    }

    fn draw(self, layer: &Layer, dest: &mut Pixmap, target: crate::Rect, projection: crate::Matrix4) {
        let Some(image) = layer.image.as_ref() else { return };
        let matrix = projection.then(self.matrix);
        let paint = tiny_skia::PixmapPaint { opacity:self.opacity, blend_mode:self.blend,
            quality:tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        if let Some(m) = matrix.planar_affine() {
            dest.draw_pixmap(0,0,image.as_ref(),&paint,Transform::from_row(m.a,m.b,m.c,m.d,m.e,m.f),None);
        } else if let Some((image,x,y)) = projected_layer::project(image,matrix,target) {
            dest.draw_pixmap(x,y,image.as_ref(),&paint,Transform::identity(),None);
        }
    }
}

struct SnapshotPair {
    old_image: Option<SnapshotImage>,
    new_image: Option<SnapshotImage>,
    opacity: f32,
    blend: tiny_skia::BlendMode,
}

impl SnapshotPair {
    fn draw(&self, old: Option<&Layer>, new: Option<&Layer>, dest: &mut Pixmap, target: crate::Rect, projection: crate::Matrix4) {
        let images = [old.zip(self.old_image), new.zip(self.new_image)];
        let mut visible = images.into_iter().flatten().filter_map(|(layer,image)| {
            let area = projection.then(image.matrix).visible_bounds(crate::Rect {
                width:layer.image.as_ref()?.width() as f32, height:layer.image.as_ref()?.height() as f32, ..Default::default() });
            target.intersect(&area)
        });
        let Some(bounds) = visible.next() else { return };
        let bounds = visible.fold(bounds, |a,b| a.union(&b));
        let (x,y) = (bounds.x.floor(), bounds.y.floor());
        let (w,h) = (((bounds.x+bounds.width).ceil()-x) as u32, ((bounds.y+bounds.height).ceil()-y) as u32);
        let Some(mut group) = Pixmap::new(w,h) else { return };
        let group_projection = crate::Matrix4::translate(-x,-y,0.).then(projection);
        for (layer,image) in images.into_iter().flatten() {
            image.draw(layer,&mut group,crate::Rect { width:w as f32, height:h as f32, ..Default::default() },group_projection);
        }
        let paint = tiny_skia::PixmapPaint { opacity:self.opacity, blend_mode:self.blend, ..Default::default() };
        dest.draw_pixmap(x as i32,y as i32,group.as_ref(),&paint,Transform::identity(),None);
    }
}

struct ViewCascade<'a> {
    prepared: &'a PreparedRender,
    tree: &'a DomTree,
    scope: NodeId,
    sheet: Arc<crate::css::Stylesheet>,
    matcher: obscura_dom::selector::Matcher,
    vars: &'a HashMap<String, String>,
    timeline: &'a crate::AnimationTimelineState,
    sample_effects: bool,
}

impl<'a> ViewCascade<'a> {
    fn new(prepared: &'a PreparedRender, tree: &'a DomTree, scope: NodeId, media: crate::CssMediaType,
        cache: &mut crate::css::StylesheetCache, timeline: &'a crate::AnimationTimelineState) -> Option<Self> {
        let vars = prepared.layout.custom_properties.get(&scope)?;
        let sources = crate::dom::document_stylesheet_sources(tree, prepared.viewport, media);
        let (sheet, _) = cache.get_or_parse(tree, &sources, prepared.viewport, media);
        Some(Self { prepared, tree, scope, sheet, matcher: tree.matcher(), vars, timeline, sample_effects: true })
    }

    fn tree<'s>(&mut self, old: &'s ViewSnapshot, new: &'s ViewSnapshot) -> Option<(crate::LayoutNode, Vec<&'s String>)> {
        let prepared = self.prepared;
        let host = prepared.layout.styles.get(&self.scope)?;
        let root = self.style(ViewRole::Root, None, &Capture::default(), host)?;
        let mut overlay = crate::LayoutNode::leaf(root);
        let names: Vec<_> = old.layers.iter().map(|l| &l.name)
            .chain(new.layers.iter().filter(|l| !old.by_name.contains_key(&l.name)).map(|l| &l.name))
            .filter(|name| !name.is_empty()).collect();
        for &name in &names {
            let capture = capture_info(Some((old, new)), Some(name));
            let group = self.style(ViewRole::Group, Some(name), &capture, &overlay.style)?;
            let mut pair = crate::LayoutNode::leaf(self.style(ViewRole::Pair, Some(name), &capture, &group)?);
            for (role, rect) in [(ViewRole::Old, capture.old), (ViewRole::New, capture.new)] {
                let Some(rect) = rect else { continue };
                let mut style = self.style(role, Some(name), &capture, &pair.style)?;
                let intrinsic = crate::ReplacedIntrinsic::from_dimensions(rect.width,rect.height);
                style.has_replaced_sizing = true;
                if style.aspect_ratio.is_none() || style.preferred_ratio.auto { style.aspect_ratio = intrinsic.ratio; }
                if style.width == crate::Dimension::Auto && style.height == crate::Dimension::Auto {
                    style.width = crate::Dimension::Px(rect.width);
                }
                pair.children.push(crate::LayoutNode::leaf(style));
            }
            overlay.children.push(crate::LayoutNode { style:group, text:None, children:vec![pair] });
        }
        Some((overlay, names))
    }

    fn style(&mut self, role: ViewRole, name: Option<&str>, capture: &Capture, parent: &crate::LayoutStyle) -> Option<crate::LayoutStyle> {
        let subject = Subject {
            role, name: if role == ViewRole::Root { None } else { name }, classes: capture.classes,
            only_child: match role {
                ViewRole::Root => false, ViewRole::Group => capture.only_group,
                ViewRole::Pair => capture.old.is_some() || capture.new.is_some(),
                ViewRole::Old => capture.old.is_some() && capture.new.is_none(),
                ViewRole::New => capture.new.is_some() && capture.old.is_none(),
            }, capture, timeline:self.sample_effects.then_some(self.timeline), sample:self.prepared.animation_sample,
        };
        let (style, _, _) = self.sheet.pseudo_styles_internal(self.tree, &mut self.matcher, self.scope, self.vars, parent, None,
            Some(crate::css::pseudo_style::Query::View(&subject)));
        let mut style = style?;
        crate::style::inherit_layout_properties(&mut style, Some(parent));
        crate::style::inherit_filters(&mut style, Some(parent));
        if style.inherit_animation != 0 { crate::css::animation_controls::inherit(&mut style, parent); }
        if style.position == Some(taffy::Position::Absolute) { crate::blockify_outer_display(&mut style); }
        Some(style)
    }
}

fn capture_info<'a>(snapshots: Option<(&'a ViewSnapshot, &'a ViewSnapshot)>, name: Option<&str>) -> Capture<'a> {
    let Some((old, new)) = snapshots else { return Capture::default() };
    let before = name.and_then(|name| old.by_name.get(name)).map(|&i| &old.layers[i]);
    let after = name.and_then(|name| new.by_name.get(name)).map(|&i| &new.layers[i]);
    let only_group = name.is_some_and(|name| old.groups().chain(new.groups()).all(|(other, _)| other == name));
    Capture { old: before.map(|l| l.rect), new: after.map(|l| l.rect), only_group,
        classes: after.or(before).map_or(&[], |l| l.classes.as_slice()),
        styles: after.or(before).map_or(&[], |l| l.captured.as_slice()) }
}

impl PreparedRender {
    fn view_pseudo_style(&self, tree: &DomTree, id: NodeId, pseudo: &str, media: crate::CssMediaType,
        cache: &mut crate::css::StylesheetCache, timeline: &crate::AnimationTimelineState,
        snapshots: Option<(&ViewSnapshot, &ViewSnapshot)>) -> Option<(crate::LayoutStyle, bool)> {
        let query = ViewSelector::from_cssom(pseudo, false)?;
        let name = query.name.as_deref();
        let capture = capture_info(snapshots, name);
        let host = self.layout.styles.get(&id)?;
        let mut cascade = ViewCascade::new(self, tree, id, media, cache, timeline)?;
        let mut displayed = host.display != crate::Display::None;
        let mut parent = None;
        for role in [ViewRole::Root, ViewRole::Group, ViewRole::Pair, query.role] {
            let style = cascade.style(role, name, &capture, parent.as_ref().unwrap_or(host))?;
            displayed &= style.display != crate::Display::None;
            if role == query.role { return Some((style, displayed)); }
            parent = Some(style);
        }
        None
    }

    pub fn computed_view_pseudo_style(&self, tree: &DomTree, id: NodeId, pseudo: &str, media: crate::CssMediaType,
        cache: &mut crate::css::StylesheetCache, timeline: &crate::AnimationTimelineState,
        snapshots: Option<(&ViewSnapshot, &ViewSnapshot)>) -> Option<HashMap<String, String>> {
        let (style, _) = self.view_pseudo_style(tree, id, pseudo, media, cache, timeline, snapshots)?;
        let mut computed = self.computed_style_values(&style, None);
        for name in crate::css::animation_controls::CONTROLS {
            if let Some(value) = crate::css::animation_controls::computed(&style, name) {
                computed.insert(name, value);
            }
        }
        for (index, name) in ["top", "right", "bottom", "left"].into_iter().enumerate() {
            computed.insert(name, self.computed_inset(&style, index));
        }
        let insets = ["top", "right", "bottom", "left"].map(|name| computed[name].as_str()).join(" ");
        if let Some(value) = crate::style::cssom::specified_value("inset", &insets) {
            computed.insert("inset", value);
        }
        let mut result: HashMap<_, _> = computed.into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        result.extend(self.computed_custom_properties(id).unwrap_or_default());
        Some(result)
    }

    pub fn view_pseudo_animations(&self, tree: &DomTree, id: NodeId, media: crate::CssMediaType,
        cache: &mut crate::css::StylesheetCache, timeline: &crate::AnimationTimelineState,
        snapshots: (&ViewSnapshot, &ViewSnapshot)) -> Option<Vec<(String, Vec<(usize, String, crate::AnimationTiming, String)>)>> {
        let mut cascade = ViewCascade::new(self, tree, id, media, cache, timeline)?;
        cascade.sample_effects = false;
        let (old, new) = snapshots;
        let (overlay, names) = cascade.tree(old, new)?;
        let mut result = Vec::new();
        let mut add = |role: ViewRole, name: Option<&str>, style: &crate::LayoutStyle, displayed: bool| {
            let displayed = displayed && style.display != crate::Display::None;
            if displayed && (style.animation_name.is_some() || style.animation_lists.is_some()) {
                let entries = view_animation_list(style);
                if !entries.is_empty() { result.push((role.css_name(name), entries)); }
            }
            displayed
        };
        let displayed = add(ViewRole::Root, None, &overlay.style, self.layout.styles.get(&id)?.display != crate::Display::None);
        for (name, group) in names.into_iter().zip(&overlay.children) {
            let group_display = add(ViewRole::Group, Some(name), &group.style, displayed);
            let pair = &group.children[0];
            let pair_display = add(ViewRole::Pair, Some(name), &pair.style, group_display);
            let roles = [ViewRole::Old, ViewRole::New].into_iter().zip([old,new]).filter(|(_,snap)| snap.by_name.contains_key(name));
            for ((role,_), image) in roles.zip(&pair.children) {
                add(role, Some(name), &image.style, pair_display);
            }
        }
        Some(result)
    }
}

fn view_animation_list(style: &crate::LayoutStyle) -> Vec<(usize, String, crate::AnimationTiming, String)> {
    let lists = style.animation_lists.as_deref();
    let names = lists.map_or(std::slice::from_ref(&style.animation_name), |l| l.names.as_slice());
    names.iter().enumerate().filter_map(|(slot, name)| {
        let name = name.clone()?;
        let timing = lists.map_or(style.animation_timing, |l| l.timing(slot));
        let easing = lists.map_or(style.animation_curve_text.as_deref(), |l| l.curves[slot % l.curves.len()].1.as_deref());
        Some((slot, name, timing, easing.unwrap_or("ease").to_owned()))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(scope_name: &str, canvas: bool) -> ViewSnapshot {
        let view = crate::Rect { x: 0., y: 0., width: 19., height: 11. };
        let layer = |name: &str, width, height, color| {
            let mut image = Pixmap::new(width, height).unwrap();
            image.fill(color);
            Layer { name: name.into(), rect: crate::Rect { width: width as f32, height: height as f32, ..view },
                image: Some(image), classes: vec![], captured: vec![], element: NodeId::new(1) }
        };
        let layers = vec![layer(scope_name, 19, 11, Color::WHITE), layer("badge", 4, 7, Color::BLACK)];
        let by_name = layers.iter().enumerate().map(|(i, l)| (l.name.clone(), i)).collect();
        let canvas = canvas.then(|| layer("", 19, 11, Color::WHITE));
        let bytes = layers.iter().chain(&canvas).map(|l| l.image.as_ref().unwrap().data().len()).sum();
        ViewSnapshot { layers, by_name, viewport: (19., 11.), images: HashMap::new(), canvas, bytes }
    }

    #[test]
    fn a_paired_snapshot_keeps_named_images_and_the_original_group_order() {
        for name in ["", "root"] {
            for canvas in [false, true] {
                let mut old = snapshot(name, canvas);
                let new = snapshot("", canvas);
                let draw = |old: &ViewSnapshot| {
                    let mut surface = Pixmap::new(19, 11).unwrap();
                    old.composite(Some(&new), &mut surface, CaptureRegion::new(0., 0., 19., 11., 1.), (0., 0.), Some([113; 4]));
                    surface
                };
                let before = draw(&old);
                let group_order = old.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
                old.release_superseded_pixels();
                assert_eq!(old.bytes, 4 * 7 * 4 + if name.is_empty() { 0 } else { 19 * 11 * 4 });
                assert_eq!(old.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), group_order);
                assert_eq!(draw(&old), before);
            }
        }
    }
}
