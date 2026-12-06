#![cfg(feature = "render")]

use obscura_js::runtime::ObscuraJsRuntime;
use serde_json::json;

#[path = "../../obscura-render/tests/support/font_config.rs"]
mod font_config;

fn runtime() -> ObscuraJsRuntime {
    let mut rt = ObscuraJsRuntime::new();
    rt.set_dom(obscura_dom::parse_html("<main><p></p></main>"));
    rt.run_page_init();
    rt
}

#[test]
fn inherited_colors_retain_their_space_and_reject_invalid_replacements() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main'), child = parent.firstElementChild;
        parent.style.color = 'color(display-p3 1 0.25 0)';
        parent.style.color = 'red trailing';
        child.style.backgroundColor = 'currentColor';
        const live = getComputedStyle(child);
        const inherited = [live.color, live.backgroundColor];
        parent.style.color = 'color-mix(in srgb, transparent, red)';
        return [inherited, live.backgroundColor, CSS.supports('color', 'lab(50% 10 20)')];
    })()"#).unwrap();
    assert_eq!(result, json!([["color(display-p3 1 0.25 0)", "color(display-p3 1 0.25 0)"], "color(srgb 1 0 0 / 0.5)", true]));
}

#[test]
fn font_shorthand_validates_ranges_and_resets_inherited_features() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.fontVariantEastAsian = 'jis04 ruby';
        const cs = getComputedStyle(p);
        const before = cs.fontVariantEastAsian;
        p.style.font = 'oblique -30deg 510.5 20px serif';
        const after = [cs.fontStyle, cs.fontWeight, cs.fontVariantEastAsian];
        p.style.fontFamily = 'Georgia,serif';
        p.style.fontFamily = 'serif,';
        return [before, after, p.style.fontFamily, CSS.supports('font', 'oblique 95deg 16px serif')];
    })()"#).unwrap();
    assert_eq!(result, json!(["jis04 ruby", ["oblique -30deg", "510.5", "normal"], "Georgia, serif", false]));
}

#[test]
fn wrapping_longhands_inherit_independently_and_update_layout() {
    if font_config::rerun("wrapping_longhands_inherit_independently_and_update_layout", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main'), p = parent.firstElementChild;
        parent.style.whiteSpace = 'pre';
        p.style.width = '50px';
        p.style.font = '16px/20px monospace';
        p.textContent = 'one two three';
        p.style.textWrapMode = 'wrap';
        const cs = getComputedStyle(p);
        const before = [cs.whiteSpace, cs.whiteSpaceCollapse, p.offsetHeight];
        p.style.textWrapMode = 'nowrap';
        return [before[0], before[1], before[2] > p.offsetHeight, cs.whiteSpace];
    })()"#).unwrap();
    assert_eq!(result, json!(["pre-wrap", "preserve", true, "pre"]));
}

#[test]
fn font_face_rule_exposes_live_width_descriptors() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.insertRule('@font-face { font-family: Wide; font-stretch: 80% 125%; src: local(Arial) }');
        const rule = sheet.cssRules[0];
        rule.style.setProperty('font-width', 'normal 20% 50%');
        const before = rule.style.fontStretch;
        rule.style.setProperty('font-stretch', 'condensed');
        return [rule instanceof CSSFontFaceRule, before, rule.cssText.includes('font-stretch: condensed;')];
    })()"#).unwrap();
    assert_eq!(result, json!([true, "80% 125%", true]));
}

#[test]
fn canvas_and_css_use_the_same_display_p3_transfer_function() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const ctx = document.createElement('canvas').getContext('2d');
        ctx.fillStyle = 'color(display-p3-linear 0.5 1 0)';
        ctx.fillStyle = 'color(--absent 0 0 0)';
        ctx.fillRect(0, 0, 1, 1);
        return [ctx.fillStyle, Array.from(ctx.getImageData(0, 0, 1, 1).data)];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(display-p3-linear 0.5 1 0)", [167, 255, 0, 255]]));
}

#[test]
fn font_shorthand_keyframes_sample_numeric_and_discrete_longhands() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        const animation = p.animate([{font:'italic 200 32px serif'}, {font:'caption'}], 1000);
        animation.pause();
        animation.currentTime = 250;
        const style = getComputedStyle(p);
        return [style.fontSize, style.fontWeight, style.fontStyle];
    })()"#).unwrap();
    assert_eq!(result, json!(["28px", "250", "italic"]));
}

#[test]
fn line_break_anywhere_wraps_at_grapheme_boundaries() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'width:20px;font:16px/20px monospace;line-break:strict';
        p.textContent = 'abcdefgh';
        const before = p.offsetHeight;
        p.style.lineBreak = 'anywhere';
        return [getComputedStyle(p).lineBreak, p.offsetHeight > before];
    })()"#).unwrap();
    assert_eq!(result, json!(["anywhere", true]));
}

#[test]
fn color_interpolation_carries_missing_alpha_before_premultiplication() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.color = 'color-mix(in srgb, rgb(0 255 0 / none), rgb(0 255 0 / 0.5))';
        const mixed = getComputedStyle(p).color;
        p.style.color = 'rgb(from red r calc(g * 2) 10)';
        return [mixed, p.style.color];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(srgb 0 1 0 / 0.5)", "rgb(from red r calc(2 * g) 10)"]));
}

#[test]
fn character_width_units_follow_the_selected_face_and_line_breaker() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'width:50ch;font:25px/30px monospace';
        p.textContent = 'a'.repeat(39) + '𒑰' + 'b'.repeat(30);
        const wide = p.offsetWidth;
        const wrapped = p.offsetHeight;
        p.style.fontFamily = 'serif';
        return [wide > 740 && wide < 760, wrapped, p.offsetWidth < wide];
    })()"#).unwrap();
    assert_eq!(result, json!([true, 60, true]));
}

#[test]
fn font_sources_drop_invalid_components_and_keep_valid_fallbacks() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.insertRule('@font-face {src:url(old.ttf) tech(broken), url(good.ttf) tech(variations)}');
        const src = sheet.cssRules[0].style.getPropertyValue('src');
        const face = new FontFace('Unavailable', 'url(font.ttf) format("unknown")');
        return [src.includes('old.ttf'), src.includes('good.ttf'), face.status];
    })()"#).unwrap();
    assert_eq!(result, json!([false, true, "error"]));
}

#[test]
fn word_spacing_percentages_resolve_at_each_inherited_font_size() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font:20px monospace;word-spacing:100%';
        const child = document.createElement('span');
        child.textContent = 'a a';
        child.style.fontSize = '10px';
        p.appendChild(child);
        const before = child.getBoundingClientRect().width;
        child.style.wordSpacing = '10px';
        const explicit = child.getBoundingClientRect().width;
        child.style.wordSpacing = '0px';
        return [Math.abs(before - explicit) < 0.1, explicit > child.getBoundingClientRect().width + 9];
    })()"#).unwrap();
    assert_eq!(result, json!([true, true]));
}

#[test]
fn font_face_comments_can_contain_css_punctuation() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = "@font-face {font-family: Demo; /* don't split ; here */ src:url(a.woff)}";
        document.head.appendChild(sheet);
        return [document.fonts.check('18px Demo'), Array.from(document.fonts, f => f.family)];
    })()"#).unwrap();
    assert_eq!(result, json!([false, ["Demo"]]));
}

#[test]
fn relative_color_spaces_and_font_size_keyframes_use_their_css_context() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.parentElement.style.fontSize = '24px';
        p.style.color = 'color(from red xyz x y z)';
        const a = p.animate([{fontSize:'50%'}, {fontSize:'2em'}], 1000);
        a.pause();
        a.currentTime = 500;
        return [p.style.color, getComputedStyle(p).fontSize];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(from red xyz-d65 x y z)", "30px"]));
}

#[test]
fn wide_gamut_inks_survive_shadow_and_filter_serialization() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        const ink = 'color(display-p3 1 0.25 0)';
        p.style.borderInlineStart = '1px solid ' + ink;
        p.style.outlineColor = ink;
        p.style.textShadow = ink + ' 2px 3px';
        p.style.filter = 'drop-shadow(1px 2px ' + ink + ')';
        const style = getComputedStyle(p);
        return [style.textShadow, style.filter, style.borderLeftColor, style.outlineColor];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(display-p3 1 0.25 0) 2px 3px 0px", "drop-shadow(color(display-p3 1 0.25 0) 1px 2px 0px)", "color(display-p3 1 0.25 0)", "color(display-p3 1 0.25 0)"]));
}

#[test]
fn spacing_math_keeps_the_previous_length_when_the_next_value_has_the_wrong_type() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font-size:20px;word-spacing:calc(2px + 25%)';
        const read = () => p.style.wordSpacing;
        const initial = read();
        p.style.wordSpacing = 'calc(3px) trailing';
        p.style.wordSpacing = 'calc(7px * 2px)';
        p.style.wordSpacing = 'calc(3)';
        return [initial, read(), CSS.supports('word-spacing','calc(2px * 3px)')];
    })()"#).unwrap();
    assert_eq!(result, json!(["calc(25% + 2px)", "calc(25% + 2px)", false]));
}

#[test]
fn nonfinite_channels_retain_the_specified_space_and_palette_names_follow_css_identifiers() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.color = 'color(xyz calc(0 / 0) 0 0)';
        p.style.fontPalette = '--';
        return [p.style.color, p.style.fontPalette];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(xyz-d65 calc(NaN) 0 0)", "--"]));
}

#[test]
fn letter_spacing_inherits_its_percentage_before_shaping_the_child() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font:20px monospace;letter-spacing:25%';
        const span = document.createElement('span');
        span.style.fontSize = '12px';
        span.textContent = 'Letters';
        p.appendChild(span);
        const inherited = getComputedStyle(span).letterSpacing;
        const width = span.getBoundingClientRect().width;
        span.style.letterSpacing = '3px';
        const explicit = span.getBoundingClientRect().width;
        span.style.letterSpacing = 'normal';
        return [inherited, width === explicit, explicit > span.getBoundingClientRect().width + 15];
    })()"#).unwrap();
    assert_eq!(result, json!(["25%", true, true]));
}

#[test]
fn wrapped_inline_offsets_union_the_untransformed_line_fragments() {
    if font_config::rerun("wrapped_inline_offsets_union_the_untransformed_line_fragments", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(function () {
        const p = document.querySelector('p');
        p.style.cssText = 'font:20px monospace;width:6ch';
        p.innerHTML = '<span>long word</span>';
        const span = p.firstChild;
        const rects = Array.from(span.getClientRects());
        const bounds = span.getBoundingClientRect();
        const width = Math.max(...rects.map(r => r.right)) - Math.min(...rects.map(r => r.left));
        const height = Math.max(...rects.map(r => r.bottom)) - Math.min(...rects.map(r => r.top));
        p.style.transform = 'scale(2)';
        return [rects.length, width > 0 && height > rects[0].height,
            width === bounds.width && height === bounds.height,
            span.offsetWidth === Math.round(width), span.offsetHeight === Math.round(height),
            span.clientWidth, span.getBoundingClientRect().width === 2 * width];
    })()"#).unwrap();
    assert_eq!(result, json!([2, true, true, true, true, 0, true]));
}

#[test]
fn web_font_inline_offsets_use_the_shaped_fragment() {
    let mut rt = runtime();
    let data: String = include_str!("../../obscura-render/tests/fonts/obscura-vf-test.woff2.b64")
        .split_whitespace().collect();
    let script = r#"(function () {
        const sheet = document.createElement('style');
        sheet.textContent = '@font-face {font-family:Custom;src:url(data:font/woff2;base64,FONT_DATA)}';
        document.head.appendChild(sheet);
        const p = document.querySelector('p');
        p.innerHTML = '<span style="font:32px Custom,monospace">Tools and</span>';
        const span = p.firstChild, bounds = span.getBoundingClientRect();
        const offsets = [span.offsetWidth, span.offsetHeight];
        span.style.fontFamily = 'monospace';
        return [bounds.width > 0, bounds.width !== span.getBoundingClientRect().width,
            offsets[0] === Math.round(bounds.width), offsets[1] === Math.round(bounds.height)];
    })()"#.replace("FONT_DATA", &data);
    assert_eq!(rt.evaluate(&script).unwrap(), json!([true, true, true, true]));
}

#[test]
fn inherited_background_mix_uses_the_child_foreground() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(function () {
        const p = document.querySelector('p'), parent = p.parentElement;
        parent.style.cssText = 'color:red;background-color:color-mix(in srgb, black, currentColor)';
        p.style.cssText = 'color:white;background-color:inherit';
        const live = getComputedStyle(p), first = live.backgroundColor;
        p.style.color = 'black';
        return [first, live.backgroundColor, live.color];
    })()"#).unwrap();
    assert_eq!(result, json!(["color(srgb 0.5 0.5 0.5)", "color(srgb 0 0 0)", "rgb(0, 0, 0)"]));
}

#[test]
fn sibling_math_selects_font_axes_and_color_alpha_in_element_context() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main');
        parent.innerHTML = '<i></i><b></b><i></i><i></i>';
        const b = parent.children[1];
        b.style.fontVariationSettings = '"wght" calc(200 * sibling-index())';
        b.style.color = 'alpha(from red / calc(sibling-index() * 0.2))';
        return [b.style.color, getComputedStyle(b).color, getComputedStyle(b).fontVariationSettings];
    })()"#).unwrap();
    assert_eq!(result, json!(["alpha(from red / calc(0.2 * sibling-index()))", "rgba(255, 0, 0, 0.4)", "\"wght\" 400"]));
}

#[test]
fn font_feature_maps_are_live_and_keep_other_stylesheets_independent() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheets = [1, 2].map(n => {
            const el = document.createElement('style');
            el.textContent = '@font-feature-values Example { @styleset { plain: ' + n + '; } }';
            document.head.append(el);
            return el.sheet;
        });
        const map = sheets[0].cssRules[0].styleset;
        map.set('plain', [3, 7]);
        return [map.get('plain'), [...sheets[0].cssRules[0].styleset.entries()],
            sheets[1].cssRules[0].styleset.get('plain')];
    })()"#).unwrap();
    assert_eq!(result, json!([[3,7],[["plain",[3,7]]],[2]]));
}

#[test]
fn selected_text_uses_language_specific_casing_and_ranges_keep_dom_text() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.lang = 'tr'; p.style.textTransform = 'uppercase'; p.textContent = 'iki ß';
        const s = getSelection(); s.setBaseAndExtent(p, 0, p, 1);
        return [s.toString(), s.getRangeAt(0).toString()];
    })()"#).unwrap();
    assert_eq!(result, json!(["İKİ SS","iki ß"]));
}

#[test]
fn collapsed_spaces_before_a_break_do_not_widen_inline_blocks() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.innerHTML = '<span style="display:inline-block">words </span><span style="display:inline-block">words <br></span>';
        const [ref, actual] = p.children;
        return [ref.offsetWidth > 0, ref.offsetWidth === actual.offsetWidth];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true]));
}

#[test]
fn soft_wrap_at_a_bidi_boundary_requires_a_unicode_break_opportunity() {
    if font_config::rerun("soft_wrap_at_a_bidi_boundary_requires_a_unicode_break_opportunity", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font:20px/24px monospace;width:15ch';
        return ['𐩓', 'א'].map(char => {
            p.textContent = 'a'.repeat(10) + char + 'b'.repeat(10);
            return p.offsetHeight;
        });
    })()"#).unwrap();
    assert_eq!(result, json!([48,24]));
}

#[test]
fn a_zero_size_text_line_separates_collapsing_paragraph_margins() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main');
        main.innerHTML = '<p>before</p><p style="font-size:0">zero</p><p>after</p>';
        const [before, zero, after] = main.children;
        return [zero.offsetHeight, after.offsetTop - before.offsetTop - before.offsetHeight];
    })()"#).unwrap();
    assert_eq!(result, json!([0,32]));
}

#[test]
fn font_size_rolls_back_the_current_layer_and_inline_style_separately() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style'), p = document.querySelector('p');
        sheet.textContent = '@layer a {p {font-size:21px}} @layer b {p {font-size:25px} p {font-size:revert-layer}}';
        document.head.append(sheet);
        const first = getComputedStyle(p).fontSize;
        sheet.textContent += 'p {font-size:23px}';
        p.style.fontSize = 'revert-layer';
        return [first, getComputedStyle(p).fontSize];
    })()"#).unwrap();
    assert_eq!(result, json!(["21px","23px"]));
}

#[test]
fn named_alternates_preserve_feature_names_and_reject_duplicate_functions() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.fontVariantAlternates = 'styleset(Mark, Flourish) swash(Fancy)';
        p.style.fontVariantAlternates = 'styleset(Bad) styleset(Again)';
        return [p.style.fontVariantAlternates, getComputedStyle(p).fontVariantAlternates];
    })()"#).unwrap();
    assert_eq!(result, json!(["styleset(Mark, Flourish) swash(Fancy)","styleset(Mark, Flourish) swash(Fancy)"]));
}

#[test]
fn unavailable_named_families_fall_through_to_the_next_font() {
    if font_config::rerun("unavailable_named_families_fall_through_to_the_next_font", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.innerHTML = '<span>iiiiiiiiii</span>';
        const span = p.firstChild;
        const width = stack => {
            span.style.fontFamily = stack;
            return span.getBoundingClientRect().width;
        };
        const mono = width('monospace');
        return [width('sans-serif') !== mono, width('"Unavailable Sans", monospace') === mono,
            width('-webkit-ui-sans-serif, monospace') === mono,
            width('"Segoe UI", "Helvetica Neue", monospace') === mono,
            width('"ui-sans-serif", monospace') === mono];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,true,true,true]));
}

#[test]
fn substituted_colors_take_effect_even_when_their_computed_value_is_invalid() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        document.head.append(sheet);
        const target = document.querySelector('p');
        const read = value => {
            sheet.textContent = 'main {color: navy} p {--ink: 25%;color: red;background-color: red;' +
                'color:' + value + ';background-color:' + value + '}';
            return [getComputedStyle(target).color, getComputedStyle(target).backgroundColor];
        };
        return ['invalid-ink', 'var(--ink)', 'var(--absent)', 'var(--absent, lime)'].map(read);
    })()"#).unwrap();
    assert_eq!(result, json!([["rgb(255, 0, 0)", "rgb(255, 0, 0)"], ["rgb(0, 0, 128)", "rgba(0, 0, 0, 0)"], ["rgb(0, 0, 128)", "rgba(0, 0, 0, 0)"], ["rgb(0, 255, 0)", "rgb(0, 255, 0)"]]));
}

#[test]
fn attribute_color_is_resolved_on_the_element_and_uses_its_fallback() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = document.createElement('style');
        document.head.append(sheet);
        const p = document.querySelector('p');
        sheet.textContent = 'p {background-color: red; background-color: attr(data-ink type(<color>))}';
        p.setAttribute('data-ink', '333');
        const first = getComputedStyle(p).backgroundColor;
        p.setAttribute('data-ink', 'lime');
        const second = getComputedStyle(p).backgroundColor;
        p.removeAttribute('data-ink');
        sheet.textContent = 'p {background-color: attr(data-ink type(<color>), blue)}';
        return [first, second, getComputedStyle(p).backgroundColor];
    })()"#).unwrap();
    assert_eq!(result, json!(["rgba(0, 0, 0, 0)", "rgb(0, 255, 0)", "rgb(0, 0, 255)"]));
}

#[test]
fn explicit_form_control_offsets_round_the_size_independently_of_position() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const host = document.querySelector('main');
        host.innerHTML = '<input type=number><input type=number>';
        const inputs = Array.from(host.children);
        inputs.forEach(e => { e.style.cssText = 'width:100.4px;height:20.4px;padding:0;border:0'; });
        inputs[1].style.setProperty('field-sizing', 'content');
        return inputs.map(e => [e.offsetWidth, e.offsetHeight]);
    })()"#).unwrap();
    assert_eq!(result, json!([[100, 20], [100, 20]]));
}

#[test]
fn unbroken_soft_hyphen_range_has_no_advance_between_visible_runs() {
    if font_config::rerun("unbroken_soft_hyphen_range_has_no_advance_between_visible_runs",
        &["hintfull.conf", "hintslight.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font:10px/1 monospace;width:10ch';
        p.innerHTML = '123<span>&shy;</span>456<span>&shy;</span>789012';
        const span = p.querySelector('span');
        const range = document.createRange();
        range.selectNodeContents(span.firstChild);
        const original = [range.getBoundingClientRect().width, span.offsetWidth];
        p.style.letterSpacing = '.125px';
        return [...original, range.getBoundingClientRect().width, span.offsetWidth];
    })()"#).unwrap();
    assert_eq!(result, json!([0, 0, 0, 0]));
}

#[test]
fn sibling_alpha_and_font_axis_math_preserve_specified_values() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const s = document.querySelector('p').style;
        const ink = ['sibling-index()', 'sibling-count()'].map(v => {
            s.color = 'alpha(from green / ' + v + ')';
            return s.color;
        });
        const axes = ['sign(1em - 1px)', 'sibling-index()', 'calc(10)'].map(v => {
            s.fontVariationSettings = '"wght" ' + v;
            return s.fontVariationSettings;
        });
        return [ink, axes];
    })()"#).unwrap();
    assert_eq!(result, json!([["alpha(from green / sibling-index())", "alpha(from green / sibling-count())"], ["\"wght\" sign(1em - 1px)", "\"wght\" sibling-index()", "\"wght\" calc(10)"]]));
}

#[test]
fn caret_and_column_rule_reads_follow_the_cascaded_and_animated_ink() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('p');
        const field = document.createElement('textarea');
        parent.appendChild(field);
        field.style.caretColor = 'initial';
        const initial = getComputedStyle(field).caretColor;
        field.style.caretColor = 'rgb(0, 100, 100)';
        field.style.columnRuleColor = 'color(srgb 1 0.5 0)';
        const explicit = [getComputedStyle(field).caretColor, getComputedStyle(field).columnRuleColor];
        parent.style.caretColor = 'green';
        field.style.caretColor = 'inherit';
        const inherited = getComputedStyle(field).caretColor;
        const effect = field.animate([{caretColor: 'red'}, {caretColor: 'blue'}], {duration: 1000, fill: 'both'});
        effect.pause();
        effect.currentTime = 1000;
        return [initial, explicit, inherited, getComputedStyle(field).caretColor];
    })()"#).unwrap();
    assert_eq!(result, json!(["rgb(0, 0, 0)", ["rgb(0, 100, 100)", "color(srgb 1 0.5 0)"], "rgb(0, 128, 0)", "rgb(0, 0, 255)"]));
}

#[test]
fn hyphenation_limits_keep_distinct_edges_and_compute_integer_math() {
    let mut rt = runtime();
    let value = rt.evaluate(r#"(() => {
        const p = document.querySelector("p");
        const sizes = ["auto auto auto", "5 2 2", "auto 2 auto", "calc(2 + 3) auto 2"];
        const property = "hyphenate-limit-chars";
        return sizes.map(size => {
            p.style.setProperty(property, size);
            return [p.style.getPropertyValue(property), getComputedStyle(p).getPropertyValue(property)];
        });
    })()"#).unwrap();
    assert_eq!(value, json!([
        ["auto auto auto", "auto"], ["5 2 2", "5 2 2"],
        ["auto 2 auto", "auto 2"], ["calc(5) auto 2", "5 auto 2"],
    ]));
}

#[test]
fn keyframe_line_colors_resolve_keywords_with_the_animated_foreground() {
    let mut rt = runtime();
    let values = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main'), p = parent.firstElementChild;
        parent.style.cssText = 'color:blue;caret-color:orange;column-rule-color:aqua';
        p.style.cssText = 'caret-color:lime;column-rule-color:lime';
        const values = [];
        for (const property of ['caretColor', 'columnRuleColor']) {
            for (const from of ['initial', 'inherit', 'unset', 'revert', 'revert-layer']) {
                const a = p.animate([{[property]:from}, {[property]:'white'}], 1000);
                a.pause();
                for (const time of [0, 250]) {
                    a.currentTime = time;
                    values.push(getComputedStyle(p)[property]);
                }
                a.cancel();
            }
        }
        return values;
    })()"#).unwrap();
    let blue = "rgb(0, 0, 255)";
    let orange = "rgb(255, 165, 0)";
    let aqua = "rgb(0, 255, 255)";
    let lime = "rgb(0, 255, 0)";
    let pale_orange = "rgb(255, 188, 64)";
    let pale_blue = "rgb(64, 64, 255)";
    let pale_aqua = "rgb(64, 255, 255)";
    let pale_lime = "rgb(64, 255, 64)";
    assert_eq!(values, json!([blue, blue, orange, pale_orange, orange, pale_orange, orange, pale_orange,
        lime, pale_lime, blue, pale_blue, aqua, pale_aqua, blue, pale_blue, blue, pale_blue, lime, pale_lime]));
}

#[test]
fn html_auto_direction_agrees_with_selectors_for_live_controls_and_isolates() {
    let mut rt = runtime();
    let values = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main');
        parent.innerHTML = '<input dir=auto value="אב"><textarea dir=auto>ع</textarea><bdi>---<i>אב</i></bdi>';
        const values = [];
        for (const el of parent.children) {
            const read = () => [getComputedStyle(el).direction, el.matches(':dir(rtl)')];
            values.push(read());
            if (el.localName === 'bdi') el.firstElementChild.textContent = 'AB';
            else el.value = 'AB';
            values.push(read());
        }
        return values;
    })()"#).unwrap();
    assert_eq!(values, json!([["rtl",true],["ltr",false],["rtl",true],["ltr",false],["rtl",true],["ltr",false]]));
}

#[test]
fn font_stretch_keyframes_interpolate_percentages_in_the_document_font_context() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        document.documentElement.style.fontSize = '10px';
        const text = document.querySelector('p');
        const anim = text.animate([{fontStretch:'80%'},{fontStretch:'calc(150% + sign(1rem - 12px) * 10%)'}],
            {duration:1000,fill:'both'});
        anim.pause();
        const read = () => [0, 250, 750, 1000].map(time => {
            anim.currentTime = time;
            return getComputedStyle(text).fontStretch;
        });
        const first = read();
        document.documentElement.style.fontSize = '20px';
        return [first, read()];
    })()"#).unwrap();
    assert_eq!(result, json!([["80%","95%","125%","140%"],["80%","100%","140%","160%"]]));
}

#[test]
fn match_parent_keeps_logical_start_on_the_root_and_resolves_children() {
    let mut rt = runtime();
    let values = rt.evaluate(r#"(() => {
        const root = document.documentElement, parent = document.body;
        root.style.cssText = 'direction:rtl;text-align:-webkit-match-parent';
        parent.style.cssText = 'direction:ltr;text-align:-webkit-match-parent';
        const child = document.querySelector('main');
        child.style.cssText = 'direction:rtl;text-align:-webkit-match-parent';
        const read = () => [root, parent, child].map(el => getComputedStyle(el).textAlign);
        const first = read();
        root.style.direction = 'ltr';
        const second = read();
        parent.style.textAlign = 'end';
        return [first, second, read(), CSS.supports("text-align", "match-parent")];
    })()"#).unwrap();
    assert_eq!(values, json!([["start","right","right"],["start","left","left"],["start","end","right"], false]));
}

#[test]
fn ex_lengths_follow_the_selected_face_and_parent_font_size() {
    use base64::Engine as _;
    let mut rt = runtime();
    let script = r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = '@font-face {font-family:TestSerif;src:url(data:font/ttf;base64,FONT_DATA)}';
        document.head.appendChild(sheet);
        const parent = document.querySelector('main');
        parent.style.cssText = 'font:32px TestSerif';
        parent.innerHTML = '<div style="width:2ex;height:1ex;letter-spacing:1ex"></div><span style="font-size:2ex"></span><svg><rect x="2ex"/></svg>';
        const [box, child, svg] = parent.children;
        const read = () => [box.offsetWidth, parseFloat(getComputedStyle(box).letterSpacing),
            parseFloat(getComputedStyle(child).fontSize), svg.firstElementChild.x.baseVal.value];
        const first = read();
        parent.style.fontSize = '48px';
        return [first, read()];
    })()"#.replace("FONT_DATA", &base64::engine::general_purpose::STANDARD.encode(
        include_bytes!("../../obscura-render/assets/liberation-serif.ttf")));
    let actual = rt.evaluate(&script).unwrap();
    for (row, size) in actual.as_array().unwrap().iter().zip([32., 48.]) {
        let x_height = size * 940. / 2048.;
        for (value, expected) in row.as_array().unwrap().iter().zip([f64::round(2. * x_height), x_height, 2. * x_height, 2. * x_height]) {
            assert!((value.as_f64().unwrap() - expected).abs() < 0.001, "{actual}");
        }
    }
}

#[test]
fn feature_value_maps_decode_escaped_names_and_discard_invalid_blocks() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.insertRule(String.raw`@font-feature-values Example {
            @styleset { a\:b: 1 2; c\;d: 3; a\:b: 4 5; }
            @character-variant { \66 oo: 2 6; excess: 2 3 4; }
            @swash { extra: 4 5; keep: 7; }
            @swash { intact: 8; }
        }`);
        const rule = sheet.cssRules[0];
        return [[...rule.styleset].sort(([a],[b])=>a.localeCompare(b)), [...rule.characterVariant], [...rule.swash],
            rule.cssText.includes(String.raw`a\:b: 4 5;`)];
    })()"#).unwrap();
    assert_eq!(result, json!([[["a:b",[4,5]],["c;d",[3]]],[],[["intact",[8]]],true]));
}

#[test]
fn changing_the_first_strong_text_refreshes_direction_throughout_its_scope() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const parent = document.querySelector('main');
        parent.dir = 'auto';
        parent.innerHTML = '<i>abc</i><span></span>';
        const [source, sibling] = parent.children;
        const read = () => [parent, source, sibling].map(el => getComputedStyle(el).direction);
        const values = [read()];
        source.firstChild.data = 'אב';
        values.push(read());
        source.dir = 'ltr';
        values.push(read());
        source.removeAttribute('dir');
        values.push(read());
        source.remove();
        values.push(getComputedStyle(sibling).direction);
        return values;
    })()"#).unwrap();
    assert_eq!(result, json!([["ltr","ltr","ltr"],["rtl","rtl","rtl"],["ltr","ltr","ltr"],["rtl","rtl","rtl"],"ltr"]));
}

#[test]
fn inherited_caret_auto_keeps_its_color_before_keyframe_progress_zero() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main'), field = main.firstElementChild;
        main.style.color = 'blue';
        const sheet = document.createElement('style');
        sheet.textContent = '@keyframes caret { from { caret-color:unset } to { caret-color:red } }';
        document.head.appendChild(sheet);
        field.style.animation = 'caret 1s cubic-bezier(0,-1,1,1) -250ms both paused';
        const css = getComputedStyle(field).caretColor;
        field.style.animation = 'none';
        const animation = field.animate([{caretColor:'unset'}, {caretColor:'red'}],
            {duration:1000, easing:'cubic-bezier(0,-1,1,1)', fill:'both'});
        animation.pause();
        animation.currentTime = 250;
        const overshoot = getComputedStyle(field).caretColor;
        animation.currentTime = 0;
        return [css, overshoot, getComputedStyle(field).caretColor];
    })()"#).unwrap();
    assert_eq!(result, json!(["rgb(0, 0, 255)", "rgb(0, 0, 255)", "rgb(0, 0, 255)"]));
}

#[test]
fn zero_width_inline_edges_preserve_justification_and_hanging_spaces() {
    if font_config::rerun("zero_width_inline_edges_preserve_justification_and_hanging_spaces", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main');
        main.innerHTML = '<p>ab&shy;c def ghijkl</p><p>ab<span>&shy;</span>c def ghijkl</p>';
        for (const p of main.children) p.style.cssText = 'font:20px monospace;width:10ch;text-align:justify;margin:0';
        const word = p => {
            const n=p.lastChild, i=n.data.indexOf('def'), r=document.createRange();
            r.setStart(n,i); r.setEnd(n,i+3);
            return r.getBoundingClientRect().left;
        };
        const first = word(main.children[0]) === word(main.children[1]);
        main.innerHTML = '<p>12345 678</p><p><span>12345 678</span></p>';
        for (const p of main.children) p.style.cssText = 'font:20px monospace;width:5ch;white-space:pre-wrap;overflow:auto';
        return [first,...Array.from(main.children,p => p.scrollWidth === p.clientWidth)];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,true]));
}

#[test]
fn mixed_inline_fragments_and_partial_text_ranges_share_word_geometry() {
    if font_config::rerun("mixed_inline_fragments_and_partial_text_ranges_share_word_geometry", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText='width:155px;font:20px/30px monospace;margin:0';
        p.innerHTML='<span><b>one</b> two</span><i style="display:inline-block;width:2ch"></i><span>three four five six seven eight</span>';
        const [left, , right] = p.children;
        const fragments = el => Array.from(el.getClientRects());
        const get = (text, a, b) => {
            const range = document.createRange(); range.setStart(text,a); range.setEnd(text,b);
            return fragments(range);
        };
        const slice=get(right.firstChild,1,3), first=get(right.firstChild,0,1), full=get(right.firstChild,0,right.firstChild.length);
        const pieces=fragments(right);
        const lines = rects => new Set(rects.map(r => r.top)).size;
        const metrics = [lines(fragments(left)),lines(fragments(left.firstChild)),lines(pieces)>1,
            lines(full)===lines(pieces), slice.length, first.length && first[0].right===slice[0].left,
            slice.length && slice[0].width>0 && slice[0].width<right.getBoundingClientRect().width,
            full.every(r=>pieces.some(piece=>r.top===piece.top && r.height===piece.height))];
        right.textContent="A\u00a0\u00a0B";
        const middle=get(right.firstChild,1,3), last=get(right.firstChild,3,4);
        return [...metrics,middle.length===1 && last.length===1 && middle[0].right===last[0].left
            && middle[0].width>get(right.firstChild,1,2)[0].width];
    })()"#).unwrap();
    assert_eq!(result,json!([1,1,true,true,1,true,true,true,true]));
}

#[test]
fn hinted_x_height_uses_the_whole_pixel_size_requested_by_the_font() {
    use base64::Engine as _;
    let mut rt = runtime();
    let script = r#"(() => {
        const sheet = document.createElement('style');
        sheet.textContent = '@font-face {font-family:HintedFace;src:url(data:font/ttf;base64,FONT_DATA)}';
        document.head.appendChild(sheet);
        const box=document.querySelector('p');
        box.style.cssText='font-family:HintedFace;letter-spacing:1ex';
        const at=size=>{box.style.fontSize=size+'px';return getComputedStyle(box).letterSpacing};
        return [at(24.25)===at(24),at(24.5)===at(25),at(24)!==at(25)];
    })()"#.replace("FONT_DATA", &base64::engine::general_purpose::STANDARD.encode(
        include_bytes!("../../obscura-render/assets/dejavu-sans.ttf")));
    assert_eq!(rt.evaluate(&script).unwrap(), json!([true,true,true]));
}

#[test]
fn collapsed_space_in_a_mixed_line_follows_the_adjacent_content_and_wrap() {
    if font_config::rerun("collapsed_space_in_a_mixed_line_follows_the_adjacent_content_and_wrap",
        &["hintfull.conf", "hintslight.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const p = document.querySelector('p');
        p.style.cssText = 'font:20px/30px monospace;width:10ch';
        const bounds=(node,a,b) => {
            const r=document.createRange(); r.setStart(node,a); r.setEnd(node,b);
            return r.getBoundingClientRect();
        };
        p.innerHTML='<b>x</b><span> a</span><i style="display:inline-block;width:1ch"></i><span> b</span>';
        const [first,left,atom,right]=p.children;
        const read=e=>bounds(e.firstChild,0,1);
        const at=read(left), after=read(right);
        const lead=[at.width>0, at.left===first.getBoundingClientRect().right,
            after.width>0, after.left===atom.getBoundingClientRect().right];
        p.innerHTML='<i style="display:inline-block;width:1ch"></i><span>first secondthird</span>';
        const span=p.lastElementChild, n=span.firstChild;
        const piece=span.getClientRects()[0], word=bounds(n,0,5);
        const range=document.createRange();range.selectNodeContents(span);
        return [...lead,piece.width===word.width,range.getClientRects()[0].width===word.width];
    })()"#).unwrap();
    assert_eq!(result, json!([true,true,true,true,true,true]));
}

#[test]
fn only_valid_dir_values_set_the_presentational_direction() {
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main');
        main.style.direction = 'rtl';
        main.innerHTML = '<span dir=invalid>abc</span><span dir="">abc</span><span dir=LTR>abc</span><bdi dir=invalid>אב</bdi>'
            + '<input dir=auto value="אב"><input type=email dir=auto value="אב"><input type=bogus dir=auto value="אב">';
        const rows = [...main.children].map(el => {
            const style = getComputedStyle(el);
            return [style.direction, el.matches(':dir(rtl)'), style.unicodeBidi];
        });
        document.body.dir = 'invalid';
        document.documentElement.style.direction = 'rtl';
        rows.push(getComputedStyle(document.body).direction);
        return rows;
    })()"#).unwrap();
    assert_eq!(result, json!([["rtl",false,"normal"],["rtl",false,"normal"],["ltr",false,"isolate"],["rtl",true,"isolate"],
        ["rtl",true,"isolate"],["rtl",true,"plaintext"],["rtl",true,"isolate"],"ltr"]));
}

#[test]
fn an_empty_inline_box_after_the_spaces_of_a_soft_wrap_stays_on_that_line() {
    if font_config::rerun("an_empty_inline_box_after_the_spaces_of_a_soft_wrap_stays_on_that_line", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main');
        main.innerHTML = ['1234 <span> </span>567', '1234567 <span> </span>567', '12 <span> </span>34 5678', '1234<span> 5</span>67']
            .map(row => `<div style="font:10px/1 monospace;width:5ch;position:relative">${row}</div>`).join('');
        return [...main.querySelectorAll('span')].map(span => Math.round(span.offsetTop / 10));
    })()"#).unwrap();
    assert_eq!(result, json!([0, 0, 0, 1]));
}

#[test]
fn an_inline_box_covers_the_glyphs_that_bidi_reordering_moves_past_its_logical_edges() {
    if font_config::rerun("an_inline_box_covers_the_glyphs_that_bidi_reordering_moves_past_its_logical_edges", &["hintfull.conf"]) { return; }
    let mut rt = runtime();
    let result = rt.evaluate(r#"(() => {
        const main = document.querySelector('main');
        const rows = [];
        for (const dir of ['ltr', 'rtl']) {
            main.innerHTML = `<p dir=${dir} style="font:20px monospace;width:400px"><span><b dir=rtl>אבגד</b> abc</span></p>`;
            const outer = main.querySelector('span').getBoundingClientRect(), inner = main.querySelector('b').getBoundingClientRect();
            const text = document.createRange(); text.selectNodeContents(main.querySelector('span'));
            const glyphs = [...text.getClientRects()];
            rows.push([outer.left <= inner.left, outer.right >= inner.right,
                Math.min(...glyphs.map(r => r.left)) >= outer.left, Math.max(...glyphs.map(r => r.right)) <= outer.right]);
        }
        return rows;
    })()"#).unwrap();
    assert_eq!(result, json!([[true, true, true, true], [true, true, true, true]]));
}
