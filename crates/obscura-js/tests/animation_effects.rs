#![cfg(feature = "render")]

use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

fn runtime() -> ObscuraJsRuntime {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<div id=parent><i id=child></i></div>"));
    rt.run_page_init();
    rt
}

#[test]
fn keyframe_names_and_animation_lists_obey_the_css_grammar() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync('@keyframes none {} @keyframes "none" {} @keyframes 9dots {}');
        const style = document.body.style;
        style.animationFillMode = 'both, forwards';
        style.animationFillMode = 'both, inherit';
        style.animationIterationCount = '2, infinite';
        style.animationIterationCount = '-1';
        return [sheet.cssRules.length, sheet.cssRules[0].name, style.animationFillMode, style.animationIterationCount];
    })()"#).unwrap();
    assert_eq!(value, json!([1, "none", "both, forwards", "2, infinite"]));
}

#[test]
fn keyframes_distribute_each_property_then_compute_missing_offsets() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const effect = new KeyframeEffect(null, {
            left: ['0px', '10px', '20px'], opacity: [0, 1], easing: ['ease-in', 'ease-out']
        });
        return effect.getKeyframes().map(f => [f.offset, f.computedOffset, f.left, f.opacity ?? null, f.easing]);
    })()"#).unwrap();
    assert_eq!(value, json!([[null,0,"0px","0","ease-in"],[null,0.5,"10px",null,"ease-out"],[null,1,"20px","1","ease-in"]]));
}

#[test]
fn keyframe_effect_retargets_without_changing_authored_styles() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const a = document.querySelector('#parent'), b = a.firstElementChild;
        const animation = a.animate({marginLeft:['10px','50px']}, 100);
        animation.pause();
        animation.currentTime = 50;
        const before = getComputedStyle(a).marginLeft;
        animation.effect.target = b;
        return [before, getComputedStyle(a).marginLeft, getComputedStyle(b).marginLeft, b.style.marginLeft,
            a.getAnimations({subtree:true})[0] === animation];
    })()"#).unwrap();
    assert_eq!(value, json!(["30px","0px","30px","",true]));
}

#[test]
fn empty_effects_remain_queryable_and_use_iteration_local_progress() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('i');
        const a = el.animate(null, {duration:100, iterations:3, iterationStart:0.5, delay:25,
            endDelay:-10, direction:'alternate'});
        a.pause();
        a.currentTime = 125;
        const t = a.effect.getComputedTiming();
        const listed = document.getAnimations().includes(a);
        a.effect.updateTiming({duration:50});
        return [listed,t.endTime,t.activeDuration,t.progress,t.currentIteration,a.effect.getComputedTiming().endTime];
    })()"#).unwrap();
    assert_eq!(value, json!([true,315,300,0.5,1,165]));
}

#[test]
fn css_animation_objects_control_native_samples() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = '@keyframes grow {from{width:20px}to{width:100px}} #parent{animation:grow 1s linear both}';
        document.head.appendChild(sheet);
        const el = document.querySelector('#parent');
        const animation = el.getAnimations()[0];
        animation.pause();
        animation.currentTime = 250;
        return [animation instanceof CSSAnimation, animation.animationName,
            document.getAnimations().includes(animation), getComputedStyle(el).width];
    })()"#).unwrap();
    assert_eq!(result, json!([true, "grow", true, "40px"]));
}

#[test]
fn box_shadow_transitions_require_compatible_insets_unless_discrete_is_allowed() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const test = (behavior, end) => {
            const el = document.body.appendChild(document.createElement('div'));
            el.style.cssText = 'box-shadow:2px 4px red;transition:box-shadow 2s linear ' + behavior;
            getComputedStyle(el).boxShadow;
            el.style.boxShadow = end;
            return el.getAnimations().map(a => a.transitionProperty);
        };
        return [test('normal', 'inset 4px 8px blue'),
                test('allow-discrete', 'inset 4px 8px blue'),
                test('normal', '4px 8px blue, inset 3px 7px gray')];
    })()"#).unwrap();
    assert_eq!(result, json!([[], ["box-shadow"], ["box-shadow"]]));
}

#[test]
fn composite_keyframes_resolve_against_the_underlying_filter_and_length() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        el.style.cssText = 'width:40px;filter:blur(4px)';
        const a = el.animate({width:['10px','30px'], filter:['blur(2px)','blur(8px)']},
            {duration:100, composite:'accumulate'});
        a.pause();
        a.currentTime = 50;
        const style = getComputedStyle(el);
        const result = [style.width, style.filter];
        a.effect.composite = 'add';
        return [...result, style.filter];
    })()"#).unwrap();
    assert_eq!(result, json!(["60px","blur(9px)","blur(4px) blur(5px)"]));
}

#[test]
fn generated_boxes_keep_their_own_keyframe_effects() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = '#parent::before{content:"x";margin-left:8px}';
        document.head.appendChild(sheet);
        const el = document.querySelector('#parent');
        const a = el.animate({marginLeft:['10px','50px']}, {duration:100, pseudoElement:'::before'});
        a.pause();
        a.currentTime = 50;
        const result = [getComputedStyle(el).marginLeft, getComputedStyle(el,'::before').marginLeft];
        a.effect.pseudoElement = null;
        return [...result,getComputedStyle(el,'::before').marginLeft,getComputedStyle(el).marginLeft];
    })()"#).unwrap();
    assert_eq!(result, json!(["0px","30px","8px","30px"]));
}

#[test]
fn transition_objects_seek_the_rendered_property() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        el.style.cssText = 'width:20px;transition:width 1s linear';
        el.getBoundingClientRect();
        el.style.width = '100px';
        const a = el.getAnimations()[0];
        a.pause();
        a.currentTime = 250;
        return [a instanceof CSSTransition, a.transitionProperty, getComputedStyle(el).width];
    })()"#).unwrap();
    assert_eq!(result, json!([true, "width", "40px"]));
}

#[test]
fn mismatched_transform_functions_interpolate_their_matrix_components() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        const a = el.animate({transform:['scale(1)','matrix(0, 1, -1, 0, 100, 0)']}, 100);
        a.pause();
        a.currentTime = 50;
        const matrix = getComputedStyle(el).transform.slice(7,-1).split(',').map(Number);
        return matrix.length === 6 && Math.abs(matrix[0] - Math.SQRT1_2) < 0.0001
            && Math.abs(matrix[1] - Math.SQRT1_2) < 0.0001 && matrix[4] === 50;
    })()"#).unwrap();
    assert_eq!(result, json!(true));
}

#[test]
fn attachment_ranges_expand_and_preserve_each_named_boundary() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        el.style.fontSize = '10px';
        el.style.animationRange = 'entry 1em exit 100%, contain 0% contain 100%';
        el.style.animationRangeStart = '3s';
        return [el.style.animationRangeStart,el.style.animationRangeEnd,
            getComputedStyle(el).getPropertyValue('animation-range-start')];
    })()"#).unwrap();
    assert_eq!(result, json!(["entry 1em, contain","exit, contain","entry 10px, contain"]));
}

#[test]
fn step_easing_selects_the_lower_limit_during_backwards_fill() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        const a = el.animate(null, {duration:100,delay:50,fill:'both',easing:'steps(2, start)'});
        a.pause();
        return [0,50,100,150].map(t => {
            a.currentTime = t;
            return a.effect.getComputedTiming().progress;
        });
    })()"#).unwrap();
    assert_eq!(result, json!([0,0.5,1,1]));
}

#[test]
fn inherited_endpoint_tracks_new_parent_values_after_a_move() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('i');
        const a = el.animate({columnCount:['inherit',6]}, 100);
        a.pause();
        a.currentTime = 50;
        el.parentNode.style.columnCount = '2';
        const first = getComputedStyle(el).columnCount;
        const parent = document.createElement('div');
        parent.style.columnCount = '8';
        document.body.appendChild(parent);
        parent.appendChild(el);
        return [first,getComputedStyle(el).columnCount];
    })()"#).unwrap();
    assert_eq!(result, json!(["4","7"]));
}

#[test]
fn discrete_and_numeric_properties_share_effect_composition() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        el.style.cssText = 'display:flex;flex-grow:2;color:rgb(100, 100, 100)';
        const a = el.animate({flexDirection:['column','row'],flexGrow:[2,6],color:['red','blue']},
            {duration:100,composite:'accumulate'});
        a.pause();
        a.currentTime = 25;
        const s = getComputedStyle(el);
        return [s.flexDirection,s.flexGrow,s.color];
    })()"#).unwrap();
    assert_eq!(value, json!(["column","5","rgb(255, 100, 164)"]));
}

#[test]
fn keyframe_rule_children_are_live_and_addressable_by_offset() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync('@keyframes grow {from{width:10px} 120%{width:1px} to{width:80px}}');
        const group = sheet.cssRules[0];
        const child = group.findRule('from');
        child.keyText = '25%';
        group.deleteRule('to');
        group.appendRule('entry 10% {opacity:0.5}');
        return [group instanceof CSSKeyframesRule, child instanceof CSSKeyframeRule, group.cssRules.length,
            child.parentRule === group, group.findRule('25%').style.width, group.cssRules[1].keyText];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,2,true,"10px","entry 10%"]));
}

#[test]
fn iteration_accumulation_scales_a_length_without_replaying_previous_frames() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        const a = el.animate({marginLeft:['0px','10px']}, {duration:100,iterations:10,iterationComposite:'accumulate'});
        a.pause();
        return [250,50,200].map(t => { a.currentTime = t; return getComputedStyle(el).marginLeft; });
    })()"#).unwrap();
    assert_eq!(result, json!(["25px","5px","20px"]));
}

#[test]
fn css_keyframes_and_cancellation_follow_the_live_stylesheet() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = '@keyframes grow { to {width:80px} from {width:20px} }';
        document.head.append(sheet);
        const el = document.querySelector('i');
        el.style.cssText = 'display:block;width:10px;animation:grow 4s linear both paused';
        const a = el.getAnimations()[0];
        const frames = a.effect.getKeyframes().map(f => [f.offset,f.width,f.easing]);
        a.currentTime = 2000;
        const before = getComputedStyle(el).width;
        a.cancel();
        return [frames,before,getComputedStyle(el).width,el.getAnimations().length];
    })()"#).unwrap();
    assert_eq!(value,json!([[[0,"20px","linear"],[1,"80px","linear"]],"50px","10px",0]));
}

#[tokio::test(flavor = "current_thread")]
async fn cancel_replaces_and_rejects_pending_ready() {
    let mut rt = runtime();
    let result = rt.evaluate_for_cdp(r#"(() => {
        const a = document.body.animate(null, 10000);
        const first = a.ready;
        const rejection = first.then(() => 'fulfilled', error => error.name);
        a.cancel();
        return Promise.all([rejection, a.ready.then(value => value === a && first !== a.ready)]);
    })()"#,true,true).await.unwrap();
    assert_eq!(result.value,Some(json!(["AbortError",true])));
}

#[tokio::test(flavor = "current_thread")]
async fn persisting_a_replaced_effect_restores_its_composite_order() {
    let mut rt = runtime();
    let result = rt.evaluate_for_cdp(r#"(async () => {
        const el = document.querySelector('i');
        const options = {duration:1, fill:'forwards'};
        const first = el.animate({opacity:'0.25'}, options);
        const second = el.animate({opacity:'0.75'}, options);
        await Promise.all([first.finished, second.finished]);
        await new Promise(requestAnimationFrame);
        const removed = first.replaceState === 'removed' && el.getAnimations().length === 1;
        first.persist();
        const active = el.getAnimations();
        return [removed, first.replaceState,active[0] === first,active[1] === second,getComputedStyle(el).opacity];
    })()"#,true,true).await.unwrap();
    assert_eq!(result.value,Some(json!([true,"persisted",true,true,"0.75"])));
}

#[test]
fn target_reflection_leaves_other_elements_free_to_hold_effect_targets() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.createElement('div');
        const target = document.querySelector('#child');
        el.target = target;
        const reflected = ['a','area','base','form'].map(tag => {
            const node = document.createElement(tag);
            node.target = 'outer';
            const attr = node.getAttribute('target');
            node.setAttribute('target','inner');
            return [attr,node.target,Object.hasOwn(Object.getPrototypeOf(node),'target')];
        });
        return [el.target === target, Object.hasOwn(el,'target'), el.hasAttribute('target'), reflected];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,false,[["outer","inner",true],["outer","inner",true],
        ["outer","inner",true],["outer","inner",true]]]));
}

#[test]
fn projective_keyframes_interpolate_rotation_skew_scale_and_perspective() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        const a = el.animate({transform: [
            'matrix3d(1,0,0,0,.4,2,0,0,.2,.3,3,-.002,12,36,7,1)',
            'matrix3d(0,2,0,0,-1,0,0,.0004,.2,0,1,.001,-5,40,0,1)'
        ]}, 1000);
        a.pause();
        a.currentTime = 500;
        return getComputedStyle(el).transform.slice(9,-1).split(',').map(Number);
    })()"#).unwrap();
    let expected = [1.06066,1.06066,0.0,-0.000212132,-0.954594,1.16673,0.0,0.000190919,
        0.117851,-0.0235702,2.0,0.000389763,3.5,38.0,3.5,1.00136];
    let matrix = result.as_array().unwrap();
    assert_eq!(matrix.len(), expected.len());
    for (value, reference) in matrix.iter().zip(expected) {
        assert!((value.as_f64().unwrap() - reference).abs() < 0.00001, "{result}");
    }
}

#[test]
fn color_filter_keyframes_interpolate_identity_amounts_and_whole_turns() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        function samples(property, filters) {
            const a = el.animate({[property]: filters}, 1000);
            a.pause();
            const text = [250,500].map(t => { a.currentTime = t; return getComputedStyle(el)[property] });
            a.cancel();
            return text;
        }
        return ['filter','backdropFilter'].map(property => [
            samples(property,['none','invert(1) sepia(1) saturate(3) hue-rotate(400deg)']),
            samples(property,['invert(.5)','sepia(.7)'])]);
    })()"#).unwrap();
    let expected = json!([["invert(0.25) sepia(0.25) saturate(1.5) hue-rotate(100deg)",
        "invert(0.5) sepia(0.5) saturate(2) hue-rotate(200deg)"],["invert(0.5)","sepia(0.7)"]]);
    assert_eq!(result, json!([expected,expected]));
}

#[test]
fn easing_extrapolates_filter_and_projective_keyframes_past_both_endpoints() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const el = document.querySelector('#parent');
        return [-1.5, 2.5].map(control => {
            const a = el.animate({
                transform: ['perspective(400px)', 'perspective(500px)'],
                filter: ['none', 'blur(10px) opacity(.5) hue-rotate(180deg)']
            }, {duration:1000,easing:'cubic-bezier(0,' + control + ',1,' + control + ')'});
            a.pause();
            a.currentTime = 500;
            const style = getComputedStyle(el);
            const perspective = Number(style.transform.slice(9,-1).split(',')[11]);
            const value = [Math.round(perspective * 1e6),style.filter];
            a.cancel();
            return value;
        });
    })()"#).unwrap();
    assert_eq!(result, json!([[-3000, "blur(0px) opacity(1) hue-rotate(-180deg)"],
        [-1500, "blur(20px) opacity(0) hue-rotate(360deg)"]]));
}

#[test]
fn background_position_transitions_sample_each_axis_once() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
    const el = document.querySelector('#parent');
    el.style.cssText = 'background-position:8px 12px;transition:all 1s linear';
    el.getBoundingClientRect();
    el.style.backgroundPosition = '72px 36px';
    const animations = el.getAnimations();
    for (const a of animations) { a.pause(); a.currentTime = 250; }
    return [animations.map(a => a.transitionProperty).sort(),getComputedStyle(el).backgroundPosition];
})()"#).unwrap();
    assert_eq!(result, json!([["background-position-x", "background-position-y"], "24px 18px"]));
}

#[test]
fn animated_box_shadow_lengths_use_the_targets_inherited_font_and_viewport() {
    let mut rt = runtime();
    rt.set_viewport(750., 420.);
    let value = rt.evaluate(r#"(() => {
        const root = document.documentElement, parent = document.querySelector('#parent'), el = parent.firstElementChild;
        root.style.fontSize = '11px';
        parent.style.fontSize = '7px';
        const animation = el.animate({boxShadow: ['0 0 black', 'calc(4em + 1rem) 2vw max(1em, 3px) calc(max(3em, 18px) / 2) black']}, 1000);
        animation.pause();
        animation.currentTime = 500;
        const sample = () => getComputedStyle(el).boxShadow.split(') ')[1].split(' ').map(parseFloat);
        const first = sample();
        parent.style.fontSize = '15px';
        const second = sample();
        return [first, second];
    })()"#).unwrap();
    assert_eq!(value, json!([[19.5, 7.5, 3.5, 5.25], [35.5, 7.5, 7.5, 11.25]]));
}
