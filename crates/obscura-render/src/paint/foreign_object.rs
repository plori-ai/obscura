use super::*;

pub(super) struct Image {
    pub(super) url: String,
    pub(super) bytes: Arc<[u8]>,
    pub(super) width: f32,
    pub(super) height: f32,
}

pub(super) fn rasterize(
    tree: &DomTree,
    svg: NodeId,
    objects: &mut HashMap<NodeId, Box<crate::DomLayout>>,
    base_url: Option<&str>,
    resources: &mut RenderResourceCache,
    selected: &HashMap<NodeId, SelectedImage>,
    canvas: &dyn CanvasSurfaceSource,
    fonts: &Option<Arc<usvg::fontdb::Database>>,
) -> HashMap<NodeId, Image> {
    let mut images = HashMap::new();
    for (&root, layout) in objects {
        if !tree.ancestors(root).contains(&svg) {
            continue;
        }
        let Some(area) = layout.rects.get(&root).copied() else {
            continue;
        };
        let viewport = (area.width, area.height);
        let (w, h) = (area.width.ceil() as u32, area.height.ceil() as u32);
        if w > MAX_CAPTURE_DIMENSION
            || h > MAX_CAPTURE_DIMENSION
            || u64::from(w) * u64::from(h) > MAX_CAPTURE_PIXELS
        {
            continue;
        }
        let Some(surface) = Pixmap::new(w, h) else {
            continue;
        };
        let state = layout.derived_layout_state(tree, viewport);
        let order = PaintOrder::from_root(tree, layout, Some(root), root);
        let painted = paint_laid_dom_scrolled(
            tree,
            viewport,
            base_url,
            (0., 0.),
            None,
            None,
            surface,
            resources,
            selected,
            canvas,
            fonts,
            state.content_size,
            &state.viewport_fixed,
            &state.sticky,
            &state.scroll_tree,
            &order,
            layout,
            Some(root),
            Some(root),
            Some(root),
            Some(root),
            Some(root),
            Some(viewport),
            (-area.x, -area.y),
            1.,
            false,
            None,
        );
        if let Some(png) = painted.and_then(|pixmap| pixmap.encode_png_fast().ok()) {
            let url = format!("urn:obscura:foreign-object:{}", root.raw());
            images.insert(
                root,
                Image {
                    url,
                    bytes: png.into(),
                    width: area.width,
                    height: area.height,
                },
            );
        }
    }
    images
}

pub(super) fn image_document(bytes: &[u8], width: u32, height: u32) -> Option<Pixmap> {
    thread_local! { static DEPTH: std::cell::Cell<u8> = const { std::cell::Cell::new(0) }; }
    struct Level<'a>(&'a std::cell::Cell<u8>);
    impl Drop for Level<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }
    DEPTH.with(|depth| {
        if depth.get() >= 8
            || width > MAX_CAPTURE_DIMENSION
            || height > MAX_CAPTURE_DIMENSION
            || u64::from(width) * u64::from(height) > MAX_CAPTURE_PIXELS
        {
            return None;
        }
        depth.set(depth.get() + 1);
        let _level = Level(depth);
        let svg = svg_with_root_viewport(bytes, width as f32, height as f32, true)?;
        let tree = obscura_dom::xml::parse_xml(std::str::from_utf8(&svg).ok()?).ok()?;
        let mut resources = RenderResourceCache::with_loader(|_: &str| None);
        resources.set_sync_loading_enabled(false);
        paint_dom_scrolled_at_animation_time_with_surface_color_and_resources(
            &tree,
            (width as f32, height as f32),
            None,
            (0., 0.),
            Default::default(),
            [0; 4],
            &mut resources,
        )
    })
}
