use super::setup_runtime;
use serde_json::json;

#[test]
fn clipped_paths_retain_the_transform_at_construction() {
    let mut rt = setup_runtime("<canvas width='12' height='8'></canvas>");
    let actual = rt
        .evaluate(
            r#"(() => {
        const ctx = document.querySelector('canvas').getContext('2d');
        ctx.translate(4, 0);
        ctx.rect(0, 0, 3, 8);
        ctx.save();
        ctx.clip();
        ctx.resetTransform();
        ctx.fillStyle = 'rgba(255,0,0,0.5)';
        ctx.fillRect(0, 0, 12, 8);
        ctx.restore();
        ctx.fillStyle = 'blue';
        ctx.fillRect(4, 0, 1, 1);
        const pixel = x => [...ctx.getImageData(x, 0, 1, 1).data];
        return [pixel(0), pixel(5), pixel(8), ctx.getTransform().e];
    })()"#,
        )
        .unwrap();
    assert_eq!(
        actual,
        json!([[0, 0, 0, 0], [255, 0, 0, 128], [0, 0, 255, 255], 4])
    );
}

#[test]
fn canvas_image_overloads_apply_the_source_rectangle_before_transforming() {
    let mut rt = setup_runtime("<canvas id='a' width='2' height='1'></canvas><canvas id='b' width='10' height='4'></canvas>");
    assert_eq!(
        rt.evaluate(
            r#"(() => {
        const a=document.getElementById('a'), b=document.getElementById('b').getContext('2d');
        const s=a.getContext('2d');
        s.fillStyle='red'; s.fillRect(0,0,1,1);
        s.fillStyle='blue'; s.fillRect(1,0,1,1);
        b.imageSmoothingEnabled=false;
        b.translate(1,1);
        b.drawImage(a,0,0);
        b.drawImage(a,2,0,4,1);
        b.drawImage(a,1,0,1,1,6,0,2,1);
        return Array.from({length:8},(_,i)=>[...b.getImageData(i+1,1,1,1).data].slice(0,3));
    })()"#
        )
        .unwrap(),
        json!([
            [255, 0, 0],
            [0, 0, 255],
            [255, 0, 0],
            [255, 0, 0],
            [0, 0, 255],
            [0, 0, 255],
            [0, 0, 255],
            [0, 0, 255]
        ])
    );
}

#[test]
fn canvas_text_uses_glyph_advances_and_ink_extents() {
    if super::font_config::rerun(
        "runtime::tests::graphics_tests::canvas_text_uses_glyph_advances_and_ink_extents",
        &["hintfull.conf"],
    ) { return; }
    let mut rt = setup_runtime("<canvas width='120' height='40'></canvas>");
    assert_eq!(
        rt.evaluate(
            r#"(() => {
        const ctx=document.querySelector('canvas').getContext('2d');
        ctx.font='24px sans-serif';
        const a=ctx.measureText('WWW'), b=ctx.measureText('iii');
        ctx.fillText('WWW',3,30);
        let pixels=ctx.getImageData(3,0,110,40).data;
        return [a.width>2*b.width, a.actualBoundingBoxRight>40, a.actualBoundingBoxAscent>12,
          pixels.some((v,i)=>i%4===3 && v>0 && v<255)];
    })()"#
        )
        .unwrap(),
        json!([true, true, true, true])
    );
}

#[test]
fn svg_numbers_remain_live_and_group_bounds_include_transformed_paths() {
    let mut rt = setup_runtime(
        r#"<svg width="120" height="70"><g id="group"><path d="M2 8 L8 8" transform="translate(20 5)"/></g><filter><feGaussianBlur id="blur" stdDeviation="3 5"/></filter></svg>"#,
    );
    assert_eq!(
        rt.evaluate(
            r#"(() => {
        const blur=document.getElementById('blur'), y=blur.stdDeviationY;
        y.baseVal=7;
        const box=document.getElementById('group').getBBox();
        const pair=[blur.stdDeviationX.animVal,y.animVal];
        blur.removeAttribute('stdDeviation');
        return [pair, y===blur.stdDeviationY, y.baseVal, box.x, box.y, box.width, box.height];
    })()"#
        )
        .unwrap(),
        json!([[3, 7], true, 0, 22, 13, 6, 0])
    );
}

#[test]
fn client_rects_are_typed_and_offsets_ignore_scroller_position() {
    let mut rt = setup_runtime("<div id='parent' style='position:relative;width:80px;height:40px;overflow:scroll'><div style='height:120px'></div><div id='child' style='height:20px'></div></div>");
    assert_eq!(rt.evaluate(r#"(() => {
        const p=document.getElementById('parent'), child=document.getElementById('child');
        const list=child.getClientRects(), rect=list.item(0);
        p.scrollTop=40;
        return [Object.prototype.toString.call(list), rect instanceof DOMRect, child.offsetTop, p.scrollTop];
    })()"#).unwrap(),json!(["[object DOMRectList]",true,120,40]));
}

#[test]
fn svg_href_prefers_the_unqualified_attribute_in_either_insertion_order() {
    let mut rt = setup_runtime("<svg></svg>");
    assert_eq!(
        rt.evaluate(
            r##"(() => {
        const el=document.createElementNS("http://www.w3.org/2000/svg","use");
        const xlink="http://www.w3.org/1999/xlink";
        el.setAttributeNS(xlink,"href","#first");
        el.href.baseVal="#legacy";
        el.setAttributeNS(null,"href","#second");
        return [el.href.animVal,el.getAttributeNS(xlink,"href")];
    })()"##
        )
        .unwrap(),
        json!(["#second", "#legacy"])
    );
}

#[test]
fn sticky_offsets_include_the_scroll_time_translation() {
    let mut rt = setup_runtime("<!doctype html><style>body{height:2000px}#s{position:sticky;top:40px}</style><div id='s'>label</div>");
    assert_eq!(
        rt.evaluate(
            r##"(() => {
        scrollTo(0,300);
        return document.querySelector("#s").offsetTop;
    })()"##
        )
        .unwrap()
        .as_f64(),
        Some(340.0)
    );
}

#[test]
fn patterns_snapshot_the_source_and_filters_apply_to_the_drawn_pixels() {
    let mut rt = setup_runtime("<canvas width='4' height='1'></canvas>");
    assert_eq!(
        rt.evaluate(
            r##"(() => {
        const ctx=document.querySelector('canvas').getContext('2d');
        const tile=document.createElement('canvas');
        tile.width=1; tile.height=1;
        const source=tile.getContext('2d');
        source.fillStyle='red'; source.fillRect(0,0,1,1);
        const pattern=ctx.createPattern(tile,'repeat');
        source.fillStyle='blue'; source.fillRect(0,0,1,1);
        ctx.fillStyle=pattern; ctx.filter='opacity(50%)'; ctx.fillRect(0,0,4,1);
        return [...ctx.getImageData(3,0,1,1).data];
    })()"##
        )
        .unwrap(),
        json!([255, 0, 0, 128])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn canvas_uses_the_loaded_local_image_until_its_bytes_are_replaced() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let document = url::Url::from_file_path(root.join("index.html")).unwrap();
    let image = document.join("assets/icon.png").unwrap();
    let client = std::sync::Arc::new(obscura_net::ObscuraHttpClient::new());
    client.set_allow_file_access(true);
    let mut rt = setup_runtime("<canvas width='16' height='16'></canvas>");
    rt.set_http_client(client);
    rt.set_url(document.as_str());
    let first = rt
        .evaluate_for_cdp_with_timeout(
            r#"(async () => {
        const img = new Image();
        document.body.appendChild(img);
        img.src = "assets/icon.png";
        await img.decode();
        const ctx = document.querySelector("canvas").getContext("2d");
        globalThis.probeImage = () => {
            ctx.clearRect(0, 0, 16, 16);
            ctx.drawImage(img, 0, 0, 16, 16);
            return ctx.getImageData(0, 0, 16, 16).data.some((v, i) => i % 4 === 3 && v > 0);
        };
        return probeImage();
    })()"#,
            true,
            true,
            2000,
        )
        .await
        .unwrap();
    assert_eq!(first.value, Some(json!(true)));
    rt.seed_render_resource(
        image.to_string(),
        Some(include_bytes!("../../../assets/icon.png").to_vec()),
    );
    assert_eq!(rt.evaluate("probeImage()").unwrap(), json!(false));
}

#[test]
fn canvas_retains_srgb_mix_precision_until_rasterization() {
    let mut rt = setup_runtime("<canvas width='1' height='1'></canvas>");
    let actual = rt
        .evaluate(
            r#"(() => {
        const ctx = document.querySelector("canvas").getContext("2d");
        ctx.fillStyle = "color-mix(in srgb, 25% red, color(srgb 0 0 1))";
        ctx.fillRect(0, 0, 1, 1);
        return [ctx.fillStyle, [...ctx.getImageData(0, 0, 1, 1).data]];
    })()"#,
        )
        .unwrap();
    assert_eq!(
        actual,
        json!(["color(srgb 0.25 0 0.75)", [64, 0, 191, 255]])
    );
}

#[test]
fn svg_paint_uses_the_author_cascade_for_cssom_and_inheritance() {
    let mut rt = setup_runtime(include_str!(
        "../../../render-repros/svg-paint-cascade.html"
    ));
    let result = rt
        .evaluate(
            r#"(() => {
        const line = document.getElementById("line");
        const style = getComputedStyle(line);
        const before = [style.strokeLinecap, style.strokeOpacity, style.fillRule];
        line.parentNode.setAttribute("fill-rule", "nonzero");
        return [before, style.fillRule, getComputedStyle(document.querySelector("stop")).stopColor,
            CSS.supports("stroke-linejoin", "round"), CSS.supports("stroke-linejoin", "curved")];
    })()"#,
        )
        .unwrap();
    assert_eq!(
        result,
        json!([
            ["round", "0.75", "evenodd"],
            "nonzero",
            "rgb(0, 128, 128)",
            true,
            false
        ])
    );
}

#[test]
fn canvas_samples_rotated_conic_stops_and_hits_only_stroked_dashes() {
    let mut rt = setup_runtime("<canvas width='20' height='20'></canvas>");
    let result = rt.evaluate(r#"(() => {
        const ctx = document.querySelector("canvas").getContext("2d");
        const g = ctx.createConicGradient(Math.PI / 2, 10, 10);
        for (const [stop, color] of [[0, "red"], [0.25, "red"], [0.5, "blue"], [1, "blue"]])
            g.addColorStop(stop, color);
        ctx.fillStyle = g;
        ctx.fillRect(0, 0, 20, 20);
        const line = new Path2D("M0 2L9 2");
        ctx.scale(2, 2);
        ctx.setLineDash([2, 2]);
        const pixel = (x,y) => [...ctx.getImageData(x,y,1,1).data];
        return [pixel(8,15), pixel(15,8), ctx.isPointInStroke(line,2,4), ctx.isPointInStroke(line,6,4)];
    })()"#).unwrap();
    assert_eq!(
        result,
        json!([[255, 0, 0, 255], [0, 0, 255, 255], true, false])
    );
}

#[test]
fn reverse_full_turns_draw_the_ellipse_in_both_directions() {
    let mut rt = setup_runtime("<canvas></canvas>");
    let result = rt.evaluate(r#"(() => {
        const ctx = document.querySelector("canvas").getContext("2d");
        const contains = (start, end, reverse) => {
            ctx.beginPath();
            ctx.ellipse(20, 20, 10, 5, 0, start, end, reverse);
            return ctx.isPointInPath(20, 20);
        };
        const turn = 2*Math.PI;
        const arcs = [contains(turn, 0, false), contains(0, turn, true), contains(0, 0, true)];
        ctx.beginPath(); ctx.moveTo(10, 10); ctx.lineTo(20, 10);
        return [...arcs, ctx.isPointInStroke(20, 10), ctx.isPointInStroke(20.01, 10)];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,false,true,false]));
}

#[test]
fn html_target_reflection_preserves_objects_on_ordinary_elements() {
    let mut rt = setup_runtime("<body></body>");
    let value = rt.evaluate(r#"(() => {
        const div = document.createElement('div');
        const target = document.createElement('span');
        div.target = target;
        return [div.target === target, div.hasAttribute('target'), ...['a', 'area', 'base', 'form'].map(tag => {
            const el = document.createElement(tag);
            el.target = 'chart';
            el.setAttribute('target', el.getAttribute('target') + '-frame');
            return el.target;
        })];
    })()"#).unwrap();
    assert_eq!(value, serde_json::json!([true, false, "chart-frame", "chart-frame", "chart-frame", "chart-frame"]));
}

#[test]
fn composed_svg_geometry_uses_the_cascade_at_both_endpoints() {
    let mut rt = setup_runtime(include_str!("../../../render-repros/svg-geometry-keyframes.html"));
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('circle');
        const a = el.animate([{r:'2px', composite:'add'}, {r:'20px', composite:'replace'}],
            {duration:1000, easing:'steps(4, end)'});
        a.pause();
        a.currentTime = 625;
        const radius = () => getComputedStyle(el).getPropertyValue('r');
        const sample = radius();
        a.cancel();
        return [sample, radius(), el.getAttribute('r')];
    })()"#).unwrap();
    assert_eq!(result, json!(["15px", "8px", "2"]));
}

#[test]
fn svg_projection_uses_the_css_box_matrix_for_bounds_and_hits() {
    let mut rt = setup_runtime("<style>*{margin:0}svg{transform:scale(2) rotateY(30deg);transform-origin:0 0;display:block}</style><svg width='100' height='80' viewBox='0 0 100 80'><rect id='box' x='10' y='10' width='20' height='20'/></svg>");
    let result = rt.evaluate(r#"(() => {
        const box = document.querySelector('#box'), svg = document.querySelector('svg');
        const matrix = box.getScreenCTM(), p = matrix.transformPoint({x:20,y:20});
        const hits = document.elementsFromPoint(p.x/p.w, p.y/p.w);
        const m = new DOMMatrix('translate3d(2px, 3px, 4px) rotateY(25deg)');
        const start = new DOMPoint(2, 3, 5, 0.75);
        const end = m.inverse().transformPoint(start.matrixTransform(m));
        return [Math.abs(svg.getBoundingClientRect().width - 200*Math.cos(Math.PI/6)) < 0.01,
            Math.abs(p.z + 10) < 0.01, hits[0] === box, document.elementFromPoint(p.x,p.y) === box,
            ['x','y','z','w'].every(k => Math.abs(end[k]-start[k]) < 1e-10)];
    })()"#).unwrap();
    assert_eq!(result, json!([true, true, true, true, true]));
}

#[test]
fn sideways_scrollports_start_at_the_right_and_report_signed_offsets() {
    let mut rt = setup_runtime("<style>*{margin:0}#port{width:100px;height:50px;overflow:auto;writing-mode:vertical-rl}#content{width:300px;height:50px}</style><div id=port><div id=content></div></div>");
    let result = rt.evaluate(r#"(() => {
        const port = document.querySelector('#port'), content = port.firstElementChild;
        const sample = () => [port.scrollLeft, content.getBoundingClientRect().right];
        const before = sample();
        port.scrollLeft = -75;
        const after = sample();
        port.scrollLeft = -1000;
        return [before, after, sample()];
    })()"#).unwrap();
    assert_eq!(result, json!([[0,100],[-75,175],[-200,300]]));
}

#[test]
fn breaks_contribute_a_fragment_on_each_forced_line() {
    let mut rt = setup_runtime("<style>*{margin:0}div{line-height:24px}</style><div>A<br><br>B</div>");
    let result = rt.evaluate(r#"(() => {
        const [first, second] = Array.from(document.querySelectorAll('br'), br => br.getClientRects()[0]);
        return [first.width, second.width, first.x > second.x, second.y - first.y];
    })()"#).unwrap();
    assert_eq!(result, json!([0,0,true,24]));
}

#[tokio::test(flavor = "current_thread")]
async fn embedded_media_queries_use_the_frame_content_box() {
    let mut rt = setup_runtime("<body></body>");
    rt.evaluate(r#"(() => {
        const frame = document.createElement('iframe');
        frame.width = '151';
        frame.height = '80';
        document.body.appendChild(frame);
        const query = frame.contentWindow.matchMedia('(width: 151px)');
        window.sample = [frame.getAttribute('width'), query.matches];
        query.addEventListener('change', event => sample.push(event.matches));
        frame.width = '182';
    })()"#).unwrap();
    rt.run_event_loop_bounded(120).await.unwrap();
    assert_eq!(rt.evaluate("sample").unwrap(), json!(["151",true,false]));
}

#[tokio::test(flavor = "current_thread")]
async fn frame_viewport_follows_layout_on_read_and_reports_before_animation_frames() {
    let mut rt = setup_runtime("<body></body>");
    rt.evaluate(r#"(() => {
        const frame = document.createElement('iframe');
        frame.style.cssText = 'width: 100px; height: 100px';
        document.body.appendChild(frame);
        const child = frame.contentWindow, query = child.matchMedia('(max-width: 150px)');
        window.sample = [query.matches];
        child.addEventListener('resize', () => sample.push('resize'));
        query.addEventListener('change', () => sample.push('change'));
        frame.style.width = '200px';
        sample.push(query.matches, child.innerWidth, sample.length);
        requestAnimationFrame(() => sample.push('frame'));
    })()"#).unwrap();
    rt.run_event_loop_bounded(120).await.unwrap();
    assert_eq!(rt.evaluate("sample").unwrap(), json!([true, false, 200, 1, "resize", "change", "frame"]));
}

#[test]
fn scroll_alignment_includes_margins_when_the_target_is_nested() {
    let mut rt = setup_runtime("<!doctype html><style>*{margin:0}section{overflow:auto;width:100px;height:100px}main{width:400px;height:400px}i{display:block;position:relative;top:200px;left:150px;scroll-margin:5px 7px 11px 13px}</style><section><main><i></i></main></section>");
    let value = rt.evaluate(r#"(() => {
        const scroller = document.querySelector('section'), target = document.querySelector('i');
        target.scrollIntoView({block:'start', inline:'start'});
        return [scroller.scrollLeft, scroller.scrollTop];
    })()"#).unwrap();
    assert_eq!(value, json!([137,195]));
}

#[test]
fn svg_hints_resolve_unitless_text_lengths_below_author_rules() {
    let mut rt = setup_runtime(r#"<style>#label {font-size: 12px}</style><svg>
      <text id="label" font-size="24" word-spacing="3" font-style="italic">word</text>
      <linearGradient id="gradient"/></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const t = document.getElementById('label'), g = document.getElementById('gradient');
        const before = getComputedStyle(t).fontSize, display = getComputedStyle(g).display;
        t.removeAttribute('id');
        g.setAttribute('display', 'block');
        const css = getComputedStyle(t);
        return [before, css.fontSize, css.wordSpacing, css.fontStyle, display, getComputedStyle(g).display];
    })()"#).unwrap();
    assert_eq!(result, json!(["12px","24px","3px","italic","inline","block"]));
}

#[test]
fn svg_smil_seeks_both_directions_without_changing_content_attributes() {
    let mut rt = setup_runtime(include_str!("../../../render-repros/svg-smil-clock.html"));
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg'), rect = svg.querySelector('rect');
        const length = rect.x.animVal;
        svg.pauseAnimations();
        const sample = time => {
            svg.setCurrentTime(time);
            return [length.value, getComputedStyle(rect).x, rect.x.baseVal.value, rect.getAttribute('x')];
        };
        return [2, 1, 4, 1].map(sample);
    })()"#).unwrap();
    assert_eq!(result, json!([[256,"256px",16,"16"],[136,"136px",16,"16"],
                              [16,"16px",16,"16"],[136,"136px",16,"16"]]));
}

#[test]
fn svg_smil_adds_optional_number_pairs_and_resolves_syncbase_end_times() {
    let mut rt = setup_runtime(r#"<svg><filter><feGaussianBlur stdDeviation="2 4">
      <animate id="grow" attributeName="stdDeviation" begin="indefinite" by="8" dur="2s" fill="freeze"/>
      </feGaussianBlur></filter><circle r="3"><set attributeName="r" to="17" begin="grow.end" dur="1s"/></circle></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg'), grow = document.getElementById('grow');
        const r = document.querySelector('circle').r;
        const blur = grow.parentElement;
        svg.pauseAnimations();
        svg.setCurrentTime(0);
        grow.beginElementAt(1);
        svg.setCurrentTime(2);
        const mid = [blur.stdDeviationX.animVal, blur.stdDeviationY.animVal, r.animVal.value];
        svg.setCurrentTime(3);
        const boundary = r.animVal.value;
        svg.setCurrentTime(1);
        return [...mid, boundary, r.animVal.value, r.baseVal.value, grow.getSimpleDuration()];
    })()"#).unwrap();
    assert_eq!(result, json!([6,8,3,17,3,3,2]));
}

#[test]
fn svg_smil_motion_and_transform_lists_have_separate_coordinate_systems() {
    let mut rt = setup_runtime(r#"<svg><path id="route" d="M10 0H110V100"/>
       <rect width="10" height="10" transform="translate(4)"><animateMotion dur="2s" fill="freeze">
       <mpath href='#route'/></animateMotion></rect></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg'), rect = document.querySelector('rect');
        svg.pauseAnimations();
        svg.setCurrentTime(1.5);
        const m = rect.getCTM(), list = rect.transform.baseVal;
        const t = svg.createSVGTransform();
        t.setScale(2, 2);
        list.appendItem(t);
        return [m.e, m.f, list.getItem(0).matrix.e, list.getItem(1).type,
            rect.transform.animVal.numberOfItems, list.consolidate().matrix.a];
    })()"#).unwrap();
    assert_eq!(result, json!([114,50,4,3,2,2]));
}

#[test]
fn svg_smil_text_lengths_and_viewbox_have_live_animated_lists() {
    let mut rt = setup_runtime(r#"<svg viewBox="0 0 100 80">
      <animate attributeName="viewBox" dur="4s" from="0 0 100 80" by="20 10 100 40"/>
      <text x="5 15"><animate attributeName="x" dur="4s" from="5px 15" to="25 35px"/>AB</text></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg'), x = document.querySelector('text').x;
        svg.pauseAnimations();
        const rect = svg.viewBox.animVal;
        svg.setCurrentTime(2);
        const values = Array.from(x.animVal, v => v.value);
        x.baseVal.getItem(1).value = 30;
        return [rect.x, rect.height, svg.viewBox.baseVal.width, ...values, x.baseVal.getItem(1).value];
    })()"#).unwrap();
    assert_eq!(result, json!([10,100,100,15,25,30]));
}

#[test]
fn svg_smil_tracks_follow_the_frame_clock_with_no_scripted_seek() {
    let mut rt = setup_runtime(r#"<style>*{margin:0}svg{display:block}</style><svg width="120" height="20"><rect width="10" height="10" fill="blue">
        <animate attributeName="x" from="0" to="100" dur="4s" fill="freeze"/></rect></svg>"#);
    rt.set_viewport(120., 20.);
    for (index, (time, expected)) in [(0.,0), (2000.,50), (4000.,100), (1000.,25)].into_iter().enumerate() {
        rt.set_video_clock(time, index == 0).unwrap();
        rt.set_animation_sample(obscura_render::AnimationSample::document(time as f32));
        let result = rt.evaluate("document.querySelector('rect').x.animVal.value").unwrap();
        assert_eq!(result.as_f64(), Some(f64::from(expected)), "frame at {time} ms");
        let region = obscura_render::CaptureRegion::new(0., 0., 120., 20., 1.);
        let (_, _, rgba) = rt.screenshot_prepared_region_raster_with_surface_color(region, [255; 4]).unwrap();
        let offset = (5 * 120 + expected as usize + 3) * 4;
        assert_eq!(&rgba[offset..offset+4], &[0,0,255,255]);
    }
}

#[test]
fn svg_smil_preserves_author_important_geometry_and_paint() {
    let mut rt = setup_runtime(r#"<svg><style>rect {x: 120px !important; fill: blue !important}</style>
      <rect width="20" height="20"><set attributeName="fill" to="red" dur="4s"/>
      <animate attributeName="x" from="0" to="100" dur="2s"/></rect></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg'), rect = document.querySelector('rect');
        svg.pauseAnimations();
        svg.setCurrentTime(1);
        const css = getComputedStyle(rect);
        return [css.x, css.fill, rect.x.animVal.value];
    })()"#).unwrap();
    assert_eq!(result, json!(["120px", "rgb(0, 0, 255)", 50]));
}

#[test]
fn svg_text_queries_use_shaped_character_positions_inside_tspans() {
    let mut rt = setup_runtime(r#"<svg width="200" height="100"><text font-size="20">
      <tspan x="50" y="40">Wi</tspan></text></svg>"#);
    let result = rt.evaluate(r#"(() => {
        const span = document.querySelector('tspan');
        const first = span.getStartPositionOfChar(0), second = span.getStartPositionOfChar(1);
        const wide = span.getSubStringLength(0,1), narrow = span.getSubStringLength(1,1);
        const index = span.getCharNumAtPosition({x:second.x + narrow/2,y:39});
        return [span.getNumberOfChars(), Math.round(first.x), Math.round(first.y),
            second.x > first.x, wide > narrow, index, span.getCharNumAtPosition({x:3,y:9})];
    })()"#).unwrap();
    assert_eq!(result, json!([2,50,40,true,true,1,-1]));
}

#[test]
fn svg_smil_samples_color_channels_independently_of_opacity() {
    let mut rt = setup_runtime(r#"<svg>
      <rect><animate attributeName="fill" values="rgba(255,0,0,0.5);blue" dur="2s"/></rect>
      <rect><animate attributeName="fill" values="color(display-p3 1 0 0);color(display-p3 0 0 1)" dur="2s"/></rect>
      </svg>"#);
    let result = rt.evaluate(r#"(() => {
        const svg = document.querySelector('svg');
        svg.pauseAnimations();
        svg.setCurrentTime(1);
        return Array.from(svg.querySelectorAll('rect'), rect => getComputedStyle(rect).fill);
    })()"#).unwrap();
    assert_eq!(result, json!(["rgba(128, 0, 128, 0.753)", "rgb(139, 0, 114)"]));
}

#[test]
fn inherited_transforms_use_parent_lengths_and_child_reference_boxes() {
    let mut rt = setup_runtime(include_str!("../../../render-repros/transform-inheritance.html"));
    let result = rt.evaluate(include_str!("../tests/inherited_transforms.js")).unwrap();
    assert_eq!(result, json!(true));
}

#[test]
fn computed_transform_functions_survive_interpolation_and_commit() {
    let mut rt = setup_runtime("<body></body>");
    let result = rt.evaluate(include_str!("../tests/computed_transform_list.js")).unwrap();
    assert_eq!(result, json!(true));
}

#[test]
fn animated_perspective_clamps_extrapolated_lengths() {
    let mut rt = setup_runtime("<body></body>");
    let result = rt.evaluate(include_str!("../tests/perspective_animation_range.js")).unwrap();
    assert_eq!(result, json!(true));
}

#[test]
fn perspective_origin_resolves_four_value_positions_in_the_current_box() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/perspective_origin_edges.js")).unwrap(), json!(true));
}

#[test]
fn grouping_properties_flatten_transformed_descendants() {
    let mut rt = setup_runtime(include_str!("../../../render-repros/transform-grouping.html"));
    assert_eq!(rt.evaluate(include_str!("../tests/transform_grouping.js")).unwrap(), json!(true));
}

#[test]
fn discrete_transform_transitions_use_computed_endpoints() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transform_discrete_transition.js")).unwrap(), json!(true));
}

#[test]
fn transform_endpoints_resolve_element_values_and_pad_identity_functions() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transform_endpoints.js")).unwrap(), json!(true));
}

#[test]
fn individual_transform_values_serialize_css_numbers() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transform_numeric_serialization.js")).unwrap(), json!(true));
}

#[test]
fn animated_skew_retains_angle_precision_until_projection() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/skew_precision.js")).unwrap(), json!(true));
}

#[test]
fn css_matrix_construction_preserves_absolute_values_in_double_precision() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/matrix_css_precision.js")).unwrap(), json!(true));
}

#[test]
fn matrices_built_from_identity_keep_single_precision_until_they_need_a_full_matrix() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/matrix_storage_precision.js")).unwrap(), json!(true));
}

#[test]
fn resolved_matrices_print_six_significant_digits_with_exponents_outside_the_fixed_range() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/resolved_matrix_numbers.js")).unwrap(), json!(true));
}

#[test]
fn transformed_hit_order_respects_flattened_groups_and_shared_depth() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transformed_hit_order.js")).unwrap(), json!(true));
}

#[test]
fn scaled_hit_boxes_exclude_their_right_and_bottom_edges() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/scaled_hit_edges.js")).unwrap(), json!(true));
}

#[test]
fn transformed_boxes_are_hit_tested_at_the_point_floored_to_the_layout_unit() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/hit_point_layout_unit.js")).unwrap(), json!(true));
}

#[test]
fn transformed_containing_blocks_are_offset_parents_in_untransformed_coordinates() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transform_offset_parent.js")).unwrap(), json!(true));
}

#[test]
fn transformed_table_bands_contain_fixed_and_absolute_percentage_boxes() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transformed_table_containment.js")).unwrap(), json!(true));
}

#[test]
fn computed_translation_resolves_lengths_and_retains_the_percentage_basis() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/contextual_translation.js")).unwrap(), json!(true));
}

#[test]
fn scrollable_area_uses_the_scrollports_coordinates_and_the_childs_transform() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transformed_scroll_area.js")).unwrap(), json!(true));
}

#[test]
fn generated_transforms_expand_the_hosts_scrollable_area() {
    let mut rt = setup_runtime("<head></head><body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/generated_transform_scroll_area.js")).unwrap(), json!(true));
}

#[test]
fn transform_lengths_use_the_selected_face_and_computed_line_height() {
    if super::font_config::rerun(
        "runtime::tests::graphics_tests::transform_lengths_use_the_selected_face_and_computed_line_height",
        &["hintfull.conf", "hintslight.conf"],
    ) { return; }
    let mut rt = setup_runtime("<head></head><body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/transform_font_metrics.js")).unwrap(), json!(true));
}

#[test]
fn translate_interpolation_with_a_zero_endpoint_takes_the_other_endpoint_unit() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/translate_zero_blend.js")).unwrap(), json!(true));
}

#[test]
fn escaped_units_stay_whole_in_space_separated_values() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/escaped_space_separated_units.js")).unwrap(), json!(true));
}

#[test]
fn svg_matrices_compose_in_double_precision_from_their_creation() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/svg_matrix_precision.js")).unwrap(), json!(true));
}

#[test]
fn offset_parents_skip_shadow_trees_that_do_not_contain_the_element() {
    let mut rt = setup_runtime("<body></body>");
    assert_eq!(rt.evaluate(include_str!("../tests/shadow_offset_parent.js")).unwrap(), json!(true));
}
