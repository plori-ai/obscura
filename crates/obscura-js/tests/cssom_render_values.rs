#![cfg(feature = "render")]

use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

fn runtime(body: &str) -> ObscuraJsRuntime {
    let mut runtime = ObscuraJsRuntime::new();
    runtime.set_dom(obscura_dom::parse_html(&format!("<!doctype html><body>{body}</body>")));
    runtime.run_page_init();
    runtime
}

#[test]
fn cssom_reflects_parsed_grid_flex_and_transform_declarations() {
    let mut rt = runtime("");
    let actual = rt.evaluate(r#"(() => {
        const s = document.body.style;
        s.cssText = "grid-auto-flow:dense column;-webkit-flex-grow:2e1;grid-row:4;grid-row:0";
        s.webkitTransform = "scale(80%) skew(0)";
        s.transform = "scale(2, invalid)";
        s.perspective = "9px";
        s.perspective = "10";
        s.gridAutoFlow = "column column";
        const computed = getComputedStyle(document.body);
        const errors = [];
        for (const write of [() => computed.width = "100px", () => computed.setProperty("color", "red"),
                () => computed.removeProperty("display"), () => computed.cssText = "height:15px"]) {
            try { write(); } catch (e) { errors.push(e.name); }
        }
        return [s.gridAutoFlow, s.flexGrow, s.gridRow, s.transform, s.perspective,
            CSS.supports("-webkit-transform", "none"), Object.prototype.toString.call(CSS), errors];
    })()"#).unwrap();
    assert_eq!(actual, serde_json::json!(["column dense", "20", "4", "scale(0.8) skew(0deg)",
        "9px", true, "[object CSS]", ["NoModificationAllowedError", "NoModificationAllowedError", "NoModificationAllowedError", "NoModificationAllowedError"]]));
}


#[test]
fn individual_transform_axes_affect_geometry_and_animation() {
    let mut rt = runtime("<div id='box' style='width:80px;height:40px;rotate:y 60deg;scale:1 1 2;translate:0 0 30px'></div>");
    let value = rt.evaluate(r#"(() => {
        const el = document.getElementById('box');
        const style = getComputedStyle(el);
        const initial = [style.rotate, style.scale, style.translate, Math.round(el.getBoundingClientRect().width)];
        el.style.rotate = '1 2';
        const anim = el.animate({rotate: ['x 20deg', 'x 100deg']}, 1000);
        anim.pause(); anim.currentTime = 500;
        return [initial, el.style.rotate, style.rotate, Math.round(el.getBoundingClientRect().height)];
    })()"#).unwrap();
    assert_eq!(value, json!([["y 60deg", "1 1 2", "0px 0px 30px", 40], "y 60deg", "x 60deg", 20]));
}

#[test]
fn filter_functions_compute_typed_arguments_and_keep_currentcolor_live() {
    let mut rt = runtime("<section style='filter:drop-shadow(3px 4px currentcolor)'><div style='color:blue;filter:inherit'></div></section>");
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('div'), style = getComputedStyle(el);
        const shadow = style.filter;
        el.style.filter = 'brightness(calc(20% * 3)) blur(calc(3px * 2)) hue-rotate(calc(0.25turn))';
        return [shadow, style.filter, CSS.supports('backdrop-filter', 'contrast(calc(-2))')];
    })()"#).unwrap();
    assert_eq!(value, json!(["drop-shadow(rgb(0, 0, 255) 3px 4px 0px)",
        "brightness(0.6) blur(6px) hue-rotate(90deg)", true]));
}

#[test]
fn computed_declarations_enumerate_names_and_background_blend_layers() {
    let mut rt = runtime("<div style='background-image:linear-gradient(red,blue), linear-gradient(blue,red); background-blend-mode:screen'></div>");
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('div'), names = [...el.style];
        const computed = getComputedStyle(el);
        return [names.includes('background-blend-mode'), computed.backgroundBlendMode,
            computed[0] === computed.item(0), [...computed].includes('display'),
            getComputedStyle(el, '::invalid?').length, getComputedStyle(el, 'before').display];
    })()"#).unwrap();
    assert_eq!(value, json!([true, "screen, screen", true, true, 0, "block"]));
}

#[test]
fn absolute_grid_children_use_the_track_side_of_each_gutter() {
    let mut rt = runtime("<main style='display:grid; position:relative; padding:10px; width:200px; height:120px; grid-template-columns:40px 60px; grid-template-rows:30px 20px; gap:15px 12px'><i style='position:absolute; grid-column:2 / 3; grid-row:2 / 8; top:0; left:0; width:100%; height:100%'></i></main>");
    let value = rt.evaluate(r#"(() => {
        const child = document.querySelector('i');
        return [child.offsetLeft, child.offsetTop, child.offsetWidth, child.offsetHeight];
    })()"#).unwrap();
    assert_eq!(value, json!([62, 55, 60, 85]));
}

#[test]
fn filters_resolve_container_units_and_discrete_svg_references() {
    let mut rt = runtime("<main style='width:80px;container-type:inline-size'><div></div></main>");
    let value = rt.evaluate(r##"(() => {
        const box = document.querySelector('div'), style = getComputedStyle(box);
        box.style.filter = 'brightness(calc(2 + sign(10cqw - 10px)))';
        const first = style.filter;
        document.querySelector('main').style.width = '160px';
        const second = style.filter;
        box.style.filter = 'blur(0) url(#CaseSensitive) invert(120%)';
        const specified = box.style.filter;
        const blend = document.createElementNS('http://www.w3.org/2000/svg', 'feBlend');
        blend.mode.baseVal = SVGFEBlendElement.SVG_FEBLEND_MODE_HARD_LIGHT;
        return [first, second, specified, blend.getAttribute('mode'), blend.mode.animVal];
    })()"##).unwrap();
    assert_eq!(value, json!(["brightness(1)", "brightness(3)", "blur(0px) url(\"#CaseSensitive\") invert(100%)", "hard-light", 9]));
}

#[test]
fn relative_insets_and_grid_percent_edges_use_the_containing_box() {
    let mut rt = runtime("<main style='height:120px'><div style='position:relative;top:25%;height:10px'></div></main><section style='display:grid;width:400px;grid-template-columns:80px'><i style='padding-left:25%;margin-right:10%'></i></section>");
    let value = rt.evaluate(r#"(() => {
        const top = (selector) => document.querySelector(selector).getBoundingClientRect().top;
        const style = getComputedStyle(document.querySelector('i'));
        return [top('div') - top('main'), style.paddingLeft, style.marginRight];
    })()"#).unwrap();
    assert_eq!(value, json!([30, "20px", "8px"]));
}

#[test]
fn grid_line_order_and_transform_reference_box_survive_cascade() {
    let mut rt = runtime("<main style='width:120px;padding:10px;transform-box:content-box;transform:translateX(50%)'><i></i></main>");
    let value = rt.evaluate(r#"(() => {
        const s = document.querySelector('i').style;
        s.gridArea = 'three 2 span / label';
        const original = [s.gridRowStart, s.gridColumnStart, s.gridRowEnd, s.gridColumnEnd];
        s.gridRowEnd = 'third 4';
        const computed = getComputedStyle(document.querySelector('main'));
        return [original, s.gridRow, s.gridArea, computed.transformBox, computed.transform];
    })()"#).unwrap();
    assert_eq!(value, json!([["span 2 three", "label", "auto", "label"],
        "span 2 three / 4 third", "span 2 three / label / 4 third", "content-box", "matrix(1, 0, 0, 1, 60, 0)"]));
}

#[test]
fn accumulated_filters_use_matching_functions_before_interpolation() {
    let mut rt = runtime("<div style='backdrop-filter:brightness(0.25)'></div>");
    let value = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        const sample = (base, a, b) => {
            box.style.backdropFilter = base;
            const animation = box.animate([{backdropFilter: a, composite: 'accumulate'},
                {backdropFilter: b, composite: 'accumulate'}], 1000);
            animation.pause(); animation.currentTime = 250;
            const result = getComputedStyle(box).backdropFilter;
            animation.cancel();
            return result;
        };
        return [sample('brightness(0.25)', 'brightness(0.5)', 'brightness(1.5)'),
            sample('blur(3px)', 'blur(5px) invert(0)', 'blur(9px) invert(1)'),
            sample('blur(3px)', 'saturate(2)', 'saturate(4)')];
    })()"#).unwrap();
    assert_eq!(value, json!(["brightness(0)", "blur(9px) invert(0.25)", "saturate(2.5)"]));
}

#[test]
fn transform_effects_accumulate_origin_lengths_and_skew_angles() {
    let mut rt = runtime("<div style='transform-origin:40px 20px;transform:skewX(10deg)'></div>");
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('div');
        const effect = el.animate([
            {transformOrigin:'0px 0px', transform:'skewX(10deg)', composite:'accumulate'},
            {transformOrigin:'40px 80px 20px', transform:'skewX(50deg)', composite:'accumulate'},
        ], 1000);
        effect.pause(); effect.currentTime = 500;
        const s = getComputedStyle(el);
        el.style.transformOrigin = 'top 8px';
        return [el.style.transformOrigin, s.transformOrigin, s.transform];
    })()"#).unwrap();
    assert_eq!(value, json!(["40px 20px", "60px 60px 10px", "matrix(1, 0, 0.8391, 1, 0, 0)"]));
}

#[test]
fn definite_grid_item_sizes_contribute_to_an_auto_track_minimum() {
    let mut rt = runtime("<main style='display:grid;width:120px;grid:20px 20px / minmax(auto,0px)'><i style='width:60px;border:2px solid;margin-left:5px'></i><b></b></main>");
    let value = rt.evaluate(r#"(() => {
        const first = document.querySelector('i'), second = document.querySelector('b');
        const fixed = second.offsetWidth;
        first.style.width = 'auto'; first.style.minWidth = '70px';
        return [fixed, second.offsetWidth];
    })()"#).unwrap();
    assert_eq!(value, json!([69, 79]));
}

#[test]
fn grid_shorthands_round_trip_only_when_the_longhands_allow_it() {
    let mut rt = runtime("<div></div>");
    let value = rt.evaluate(r#"(() => {
        const s = document.querySelector('div').style;
        s.grid = 'auto-flow 20px / 40px';
        const implicit = [s.gridAutoRows, s.gridTemplateColumns, s.grid];
        s.gridTemplateRows = '10px';
        const conflict = [s.grid, s.gridTemplate];
        s.cssText = 'grid-template: [start] "a a" 30px "b c" [end] / 1fr 2fr';
        return [implicit, conflict, s.gridTemplateAreas, s.gridTemplateRows, s.gridTemplate, s.grid];
    })()"#).unwrap();
    assert_eq!(value, json!([["20px", "40px", "auto-flow 20px / 40px"], ["", "10px / 40px"],
        "\"a a\" \"b c\"", "[start] 30px auto [end]", "[start] \"a a\" 30px \"b c\" [end] / 1fr 2fr", ""]));
}

#[test]
fn boxless_nodes_do_not_split_a_run_of_floated_flex_containers() {
    let mut rt = runtime("<style>main { width:120px } main > div { float:left;display:flex;width:20px;height:30px;margin-right:3px }</style><main><div></div><div></div><!-- separator --><div></div><span hidden></span><div></div></main>");
    let value = rt.evaluate(r#"(() => {
        const boxes = [...document.querySelectorAll('main > div')].map(e => e.getBoundingClientRect());
        return boxes.map(r => [r.x - boxes[0].x, r.y - boxes[0].y]);
    })()"#).unwrap();
    assert_eq!(value, json!([[0,0], [23,0], [46,0], [69,0]]));
}

#[test]
fn filter_shadow_extrapolates_premultiplied_color_at_both_alpha_bounds() {
    let mut rt = runtime("<div></div>");
    let result = rt.evaluate(r#"(() => {
    const el = document.querySelector('div');
    const sample = (property, end, progress) => {
        const b = (8 * progress - 1) / 6;
        const effect = el.animate([{[property]:'none'}, {[property]:end}],
            {duration:1000, easing:'cubic-bezier(0,' + b + ',1,' + b + ')'});
        effect.pause();
        effect.currentTime = 500;
        const css = getComputedStyle(el)[property];
        effect.cancel();
        return css;
    };
    return ['filter','backdropFilter'].flatMap(p => [-1, 0.5, 1.5].map(t => sample(p, 'drop-shadow(20px 10px green)', t)));
})()"#).unwrap();
    let expected = ["drop-shadow(rgba(0, 0, 0, 0) -20px -10px 0px)",
        "drop-shadow(rgba(0, 128, 0, 0.5) 10px 5px 0px)",
        "drop-shadow(rgb(0, 192, 0) 30px 15px 0px)"];
    assert_eq!(result, json!(expected.repeat(2)));
}

#[test]
fn alignment_pairs_preserve_positions_priorities_and_resets() {
    let mut rt = runtime("<div style='display:grid;place-content:first baseline space-evenly;place-items:safe center legacy right'></div>");
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('div'), s = el.style;
        s.setProperty('place-self', 'last baseline unsafe end', 'important');
        s.placeSelf = 'not-an-alignment';
        const c = getComputedStyle(el);
        const values = [s.alignContent, s.justifyContent, s.alignItems, s.justifyItems,
            c.placeContent, c.placeItems, s.placeSelf, s.getPropertyPriority('justify-self')];
        s.removeProperty('place-self');
        return [...values, s.justifySelf, CSS.supports('place-content', 'normal last baseline')];
    })()"#).unwrap();
    assert_eq!(result, json!(["baseline","space-evenly","safe center","legacy right","baseline space-evenly",
        "safe center legacy right","last baseline unsafe end","important","",false]));
}

#[test]
fn intrinsic_size_pairs_size_contained_boxes_and_sample_their_axes() {
    let mut rt = runtime("<span style='display:inline-block;contain:size;contain-intrinsic-size:auto 20px 3em;font-size:10px'></span>");
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('span'), s = el.style, c = getComputedStyle(el);
        const rect = el.getBoundingClientRect();
        const values = [s.containIntrinsicWidth, s.containIntrinsicHeight, c.containIntrinsicSize, rect.width, rect.height];
        const anim = el.animate([{containIntrinsicSize:'auto 20px 30px'},{containIntrinsicSize:'auto 40px 10px'}],1000);
        anim.pause(); anim.currentTime=250;
        return [...values,getComputedStyle(el).containIntrinsicSize,CSS.supports('contain-intrinsic-size','25%')];
    })()"#).unwrap();
    assert_eq!(result,json!(["auto 20px","3em","auto 20px 30px",20,30,"auto 25px 25px",false]));
}

#[test]
fn preferred_ratios_keep_their_components_and_interpolate_logarithmically() {
    let mut rt = runtime("<body></body>");
    let value = rt.evaluate(r#"(() => {
        const e=document.createElement('div'); document.body.append(e);
        const s=e.style, c=getComputedStyle(e);
        s.aspectRatio='16/9 auto'; const pair=[s.aspectRatio,c.aspectRatio];
        s.aspectRatio='0 / 3'; pair.push(c.aspectRatio);
        const a=e.animate([{aspectRatio:'1 / 4'},{aspectRatio:'4 / 1'}],{duration:1000,fill:'both'});
        a.pause(); a.currentTime=500;
        return [...pair,c.aspectRatio,CSS.supports('aspect-ratio','auto 1 auto')];
    })()"#).unwrap();
    assert_eq!(value, json!(["auto 16 / 9", "auto 16 / 9", "0 / 3", "1 / 1", false]));
}

#[test]
fn computed_grid_initial_values_reconstruct_the_shorthand() {
    let mut rt = runtime("<body></body>");
    let value = rt.evaluate(r#"(() => {
        const e=document.createElement('div'); document.body.append(e);
        const d=e.style; d.grid='initial'; const keys=[...d], c=getComputedStyle(e);
        const values=keys.map(k=>c.getPropertyValue(k));
        d.cssText=''; keys.forEach((k,i)=>d.setProperty(k,values[i]));
        return [...values,d.grid];
    })()"#).unwrap();
    assert_eq!(value, json!(["none", "none", "none", "row", "auto", "auto", "none"]));
}

#[test]
fn explicit_track_resets_leave_no_template_tracks() {
    let mut rt = runtime("<style>main{grid-template:20px / 40px}</style><main></main>");
    let actual = rt.evaluate(r#"(() => {
        const box = document.querySelector('main');
        const style = box.style, computed = getComputedStyle(box);
        style.gridTemplateRows = 'initial';
        style.gridTemplateColumns = 'unset';
        const tracks = [computed.gridTemplateRows, computed.gridTemplateColumns];
        const specified = [style.gridTemplateRows, style.gridTemplateColumns];
        style.gridTemplateRows = tracks[0];
        style.gridTemplateColumns = tracks[1];
        style.gridTemplateAreas = 'none';
        return [tracks, specified, style.gridTemplate];
    })()"#).unwrap();
    assert_eq!(actual, json!([["none", "none"], ["initial", "unset"], "none"]));
}

#[test]
fn mismatched_skew_axes_interpolate_only_the_remaining_matrix_suffix() {
    let mut rt = runtime("<div></div>");
    let value = rt.evaluate(r#"(() => {
        const box = document.querySelector('div');
        return ['skewX', 'skewY', 'skew'].map(to => {
            const effect = box.animate({transform: ['translateX(10px) skewX(0deg) rotate(0deg)',
                'translateX(30px) ' + to + '(0deg) rotate(360deg)']}, 1000);
            effect.pause();
            effect.currentTime = 500;
            const matrix = getComputedStyle(box).transform;
            effect.cancel();
            return matrix;
        });
    })()"#).unwrap();
    assert_eq!(value, json!(["matrix(-1, 0, 0, -1, 20, 0)", "matrix(1, 0, 0, 1, 20, 0)", "matrix(1, 0, 0, 1, 20, 0)"]));
}

#[test]
fn grid_line_math_uses_the_elements_font_before_layout_and_respects_overrides() {
    let mut rt = runtime("<style>main{display:grid;grid-template:10px 15px/20px 30px 40px}i{font-size:20px;grid-row:calc(2 * sign(1em - 10px) - 1);grid-column:calc(3 - sign(1em - 10px))}b{grid-area:calc(3 - sign(1em - 1px)) / 2 / 3 / 4;grid-row-start:1}</style><main><i></i><b></b></main>");
    let value = rt.evaluate(r#"(() => {
        const item = document.querySelector('i'), main = item.parentNode;
        const before = getComputedStyle(item);
        const result = [before.gridRow, before.gridColumn,
            item.getBoundingClientRect().left - main.getBoundingClientRect().left,
            getComputedStyle(document.querySelector('b')).gridArea];
        item.style.gridColumn = 'span calc(-2) / calc(8 / 2)';
        result.push(item.style.gridColumnStart, getComputedStyle(item).gridColumn);
        item.style.fontSize = '5px';
        result.push(getComputedStyle(item).gridRow);
        return result;
    })()"#).unwrap();
    assert_eq!(value, json!(["1", "2", 20, "1 / 2 / 3 / 4", "span calc(-2)", "span 1 / 4", "-3"]));
}

#[test]
fn scrolling_absolute_alignment_extends_the_reachable_side() {
    let mut rt = runtime("<div id=c style='position:relative;overflow:scroll;scrollbar-width:none;width:100px;height:100px'><div id=i style='position:absolute;width:150px;height:150px;inset:50px'></div></div>");
    let value = rt.evaluate(r#"(() => {
        const container = document.querySelector('#c');
        const item = container.firstElementChild;
        const result = [];
        for (const mode of ['horizontal-tb', 'vertical-rl']) {
            container.style.writingMode = mode;
            container.style.direction = mode === 'vertical-rl' ? 'rtl' : 'ltr';
            for (const position of ['start', 'center', 'end']) {
                item.style.placeSelf = position;
                result.push([container.scrollWidth, container.scrollHeight]);
            }
        }
        return result;
    })()"#).unwrap();
    assert_eq!(value, json!([[200, 200], [150, 150], [150, 150], [200, 200], [150, 150], [150, 150]]));
}

#[test]
fn computed_pseudo_names_consume_the_entire_argument() {
    let mut rt = runtime("<style>div::before{content:'x';display:block;width:50px}</style><div></div>");
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('div');
        return [':before', '::before ', ':before\t', '::before,'].map(p => getComputedStyle(el, p).width);
    })()"#).unwrap();
    assert_eq!(value, json!(["50px", "", "", ""]));
}

#[test]
fn logical_corner_pairs_expand_and_follow_changes_in_writing_direction() {
    let mut rt = runtime("<main style='corner-shape:notch scoop square bevel'><div></div></main>");
    let values = rt.evaluate(r#"(() => {
        const el = document.querySelector('div'), parent = el.parentElement, style = el.style;
        style.cornerBlockStartShape = 'bevel scoop';
        style.cornerBlockStartShape = 'round square notch';
        style.cornerEndStartShape = 'inherit';
        const specified = [style.cornerStartStartShape, style.cornerStartEndShape, style.cornerBlockStartShape];
        const sample = () => {
            const s = getComputedStyle(el);
            return [s.cornerTopLeftShape, s.cornerTopRightShape, s.cornerInlineEndShape];
        };
        const first = sample();
        parent.style.direction = 'rtl';
        const rtl = sample();
        el.style.direction = 'ltr';
        parent.style.writingMode = 'vertical-rl';
        el.style.writingMode = 'horizontal-tb';
        return [specified, first, rtl, getComputedStyle(el).cornerEndStartShape];
    })()"#).unwrap();
    assert_eq!(values, json!([["bevel", "scoop", "bevel scoop"],
        ["superellipse(0)", "superellipse(-1)", "superellipse(-1) superellipse(1)"],
        ["superellipse(-1)", "superellipse(0)", "superellipse(-1) superellipse(1)"], "superellipse(0)"]));
}
