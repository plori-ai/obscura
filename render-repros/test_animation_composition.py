import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class AnimationComposition(unittest.TestCase):
    def sample(self, script):
        page = Path(__file__).with_name("animation-composition-motion.html").resolve()
        result = subprocess.run(
            [os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
             "(function(){" + script + "})()"],
            check=True, capture_output=True, text=True,
        )
        return json.loads(result.stdout)

    def test_pseudo_element_rules_without_a_compound_apply_to_every_element(self):
        page = Path(__file__).with_name("pseudo-element-bare-selectors.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
                                 "JSON.stringify(inspect())"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), ["rgb(15, 15, 15)", "7px", "11px", "9px", "7px"])

    def test_important_declarations_on_generated_content_override_animations(self):
        page = Path(__file__).with_name("pseudo-element-important-animation.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
                                 "JSON.stringify(inspect())"], check=True, capture_output=True, text=True)
        sampled = "rgb(15, 15, 15)"
        self.assertEqual(json.loads(result.stdout), [["rgb(0, 128, 0)", sampled], [sampled, "rgb(0, 0, 128)"]])

    def test_ruby_and_hyphenation_values_are_retained_and_sampled(self):
        result = self.sample("""
            const element = document.createElement('div');
            document.body.append(element);
            const properties = ['rubyAlign', 'rubyPosition', 'hyphenateCharacter', 'hyphenateLimitChars'];
            const animation = element.animate([
              {rubyAlign:'start', rubyPosition:'over', hyphenateCharacter:'"A"', hyphenateLimitChars:'5 2 2'},
              {rubyAlign:'center', rubyPosition:'under', hyphenateCharacter:'"B"', hyphenateLimitChars:'9 6 8'}
            ], {duration:1000, fill:'both'});
            animation.pause();
            const values = style => properties.map(property => style[property]);
            return [animation.effect.getKeyframes().map(values), [250, 500, 750].map(time => {
                animation.currentTime = time;
                return values(getComputedStyle(element));
            })];
        """)
        first = ["start", "over", '"A"', "5 2 2"]
        second = ["center", "under", '"B"', "9 6 8"]
        self.assertEqual(result, [[first, second], [first, second, second]])

    def test_motion_and_color_after_backward_seek(self):
        result = self.sample("""
            return [0, 0.5, 0.9, 0.5].map(t => {
                seek(t);
                const box = tile.getBoundingClientRect();
                return [box.x, box.y, box.width, box.height].map(Math.round)
                    .concat(getComputedStyle(tile).backgroundColor);
            });
        """)
        middle = [90, 30, 20, 10, "rgb(255, 128, 255)"]
        self.assertEqual(result, [[20, 30, 20, 10, "rgb(255, 128, 128)"], middle,
                                  [90, 76, 10, 20, "rgb(154, 128, 255)"], middle])

    def test_ray_shape_and_svg_reference_distances(self):
        result = self.sample("""
            stage.insertAdjacentHTML('beforeend',
                '<svg width="0" height="0"><defs><path id="course" d="M 10 20 L 30 20"/></defs></svg>');
            return ['ray(90deg sides at 20px 30px)', 'inset(20px 30px 40px 10px)', 'url(#course)'].map(path => {
                const e = document.createElement('div');
                e.style.cssText = 'position:absolute;top:0;left:0;width:8px;height:4px;offset-anchor:0px 0px;offset-rotate:0deg';
                e.style.offsetPath = path;
                stage.append(e);
                return [0,25,50,100].map(percent => {
                    e.style.offsetDistance = percent + '%';
                    const r = e.getBoundingClientRect();
                    return [Math.round(r.x), Math.round(r.y)];
                });
            });
        """)
        self.assertEqual(result, [[[20,30], [75,30], [130,30], [240,30]],
                                  [[10,20], [160,20], [210,120], [10,20]],
                                  [[10,20], [15,20], [20,20], [30,20]]])

    def test_filter_shadow_and_transform_accumulation(self):
        result = self.sample("""
            function composed(name, base, effect) {
                const e = document.createElement('div');
                stage.append(e);
                e.style[name] = base;
                const a = e.animate({[name]: [effect, effect]}, {duration: 1000, composite:'accumulate'});
                a.pause();
                a.currentTime = 300;
                return getComputedStyle(e)[name];
            }
            return [
                composed('gap', '7px 3px', 'normal 4px'),
                composed('filter', 'brightness(.5)', 'blur(3px)'),
                composed('filter', 'blur(2px) saturate(2)', 'blur(6px)'),
                composed('boxShadow', 'rgb(40, 20, 50) 2px 4px 2px 1px', 'rgb(80, 30, 10) 4px 2px 2px 3px'),
                composed('transform', 'scale(2,3) translateX(5px)', 'scale(1.5,2) translateX(3px)'),
            ];
        """)
        self.assertEqual(result, ["normal 7px", "blur(3px)", "blur(8px) saturate(2)",
                                  "rgb(120, 50, 60) 6px 6px 4px 4px",
                                  "matrix(2.5, 0, 0, 4, 20, 0)"])

    def test_accumulated_lengths_resolve_after_the_fonts_change(self):
        result = self.sample("""
            const root = document.documentElement;
            const e = document.createElement('div');
            stage.append(e);
            root.style.fontSize = '10px';
            e.style.cssText = 'border:solid 1REM; border-spacing:1rEm 2rem; font-size:8px';
            const a = e.animate([{borderLeftWidth:'1em', borderSpacing:'2em 1rem'}],
                {duration:1000, composite:'accumulate', fill:'both'});
            a.pause();
            a.currentTime = 1000;
            const read = () => [getComputedStyle(e).borderLeftWidth, getComputedStyle(e).borderSpacing];
            const first = read();
            root.style.fontSize = '12px';
            e.style.fontSize = '11px';
            return [first, read()];
        """)
        self.assertEqual(result, [["18px", "26px 30px"], ["23px", "34px 36px"]])

    def test_keyframes_include_only_animatable_css_attributes(self):
        result = self.sample("""
            const values = {containerName:'tile', containerType:'size', contain:'size',
                writingMode:'vertical-rl', opacity:'0.4', cssFloat:'right', cssOffset:'none',
                container:'tile / size', wordWrap:'normal', gridColumnGap:'5px', '--Track':'sample',
                float:'right', animationDelay:'1s', transitionProperty:'color'};
            const effect = new KeyframeEffect(null, [values], 100);
            const names = () => Object.keys(effect.getKeyframes()[0]).filter(k => !['offset','computedOffset','easing','composite'].includes(k)).sort();
            const sequence = names();
            effect.setKeyframes(values);
            return [sequence, names()];
        """)
        names = ["--Track", "columnGap", "container", "cssFloat", "cssOffset", "opacity", "overflowWrap"]
        self.assertEqual(result, [names, names])

    def test_composite_conversion_and_keyframe_css_serialization(self):
        result = self.sample("""
            const rejects = f => { try { f(); } catch (e) { return e instanceof TypeError; } return false; };
            const color = 'rgb(9,41,128)';
            const style = document.createElement('div').style;
            style.backgroundColor = color;
            const effect = new KeyframeEffect(null, [{backgroundColor: color}]);
            return [
                effect.getKeyframes()[0].backgroundColor === style.backgroundColor,
                rejects(() => effect.setKeyframes([{opacity:0.5, composite:null}])),
                rejects(() => effect.setKeyframes({opacity:[0.5], composite:['auto', null]})),
                rejects(() => new KeyframeEffect(null, [], {composite:null})),
            ];
        """)
        self.assertEqual(result, [True, True, True, True])

    def test_keyframe_declarations_filter_animation_controls_on_mutation(self):
        result = self.sample("""
            const sheet = document.createElement('style');
            sheet.textContent = '@keyframes opaque {to {/* paint */ opacity:.5;/* time */ animation-delay:1s;color:red!important}}';
            document.head.append(sheet);
            const style = sheet.sheet.cssRules[0].cssRules[0].style;
            const first = Array.from(style);
            style.cssText = 'animation-duration:1s;animation-timing-function:ease;color:blue';
            style.setProperty('color','red','important');
            style.setProperty('animation-name','illegal');
            return [first, Array.from(style), style.color];
        """)
        self.assertEqual(result, [["opacity"], ["animation-timing-function", "color"], "red"])

    def test_named_grid_template_rows_replace_the_underlying_areas(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            const rows = '"a a b" "a a ."';
            const a = e.animate({gridTemplate:[rows, 'none']}, {duration:1000, composite:'accumulate', fill:'both'});
            a.pause();
            const read = t => { a.currentTime=t; return getComputedStyle(e).gridTemplate; };
            return [read(0), read(1000), CSS.supports('grid-template','"a a" "a b"')];
        """)
        self.assertEqual(result, ['"a a b" "a a ."', 'none', False])

    def test_css_list_interpolation_at_both_endpoints(self):
        cases = [
            ("transform", "none", "rotate(90deg)", "matrix(1, 0, 0, 1, 0, 0)"),
            ("filter", "none", "hue-rotate(180deg)", "hue-rotate(0deg)"),
            ("filter", "blur(6px)", "blur(10px) hue-rotate(180deg)", "blur(6px) hue-rotate(0deg)"),
            ("text-shadow", "none", "red 2px 4px 6px", "rgba(0, 0, 0, 0) 0px 0px 0px"),
            ("box-shadow", "none", "red 2px 4px 6px", "rgba(0, 0, 0, 0) 0px 0px 0px 0px"),
        ]
        result = self.sample("const cases = " + json.dumps(cases) + ";" + """
            return cases.map(([property, shorter, longer], i) => [false, true].map(reverse => {
                const name = 'endpoint' + i + (reverse ? 'End' : 'Start');
                const sheet = document.createElement('style');
                const e = document.createElement('div');
                sheet.textContent = '@keyframes ' + name + ' {from {' + property + ':' +
                    (reverse ? longer : shorter) + '} to {' + property + ':' +
                    (reverse ? shorter : longer) + '}}';
                e.style.animation = name + ' 1s linear ' + (reverse ? '-1s' : '0s') + ' paused both';
                stage.append(sheet, e);
                return getComputedStyle(e).getPropertyValue(property);
            }));
        """)
        for (prop, shorter, _, expected), endpoints in zip(cases, result):
            for endpoint, actual in enumerate(endpoints):
                with self.subTest(property=prop, value=shorter, endpoint=endpoint):
                    self.assertEqual(actual, expected)

    def test_fragment_decoration_uses_the_sampled_discrete_value(self):
        result = self.sample("""
            const span = document.createElement('span');
            span.innerHTML = 'one<br>two';
            stage.append(span);
            span.style.boxDecorationBreak = 'clone';
            const read = () => getComputedStyle(span).boxDecorationBreak;
            const original = read();
            const a = span.animate([{boxDecorationBreak:'slice'}, {boxDecorationBreak:'clone'}],
                {duration:1000, composite:'accumulate', fill:'both'});
            a.pause();
            const samples = [0, 499, 500, 1000].map(t => { a.currentTime = t; return read(); });
            a.cancel();
            return [original, samples, read()];
        """)
        self.assertEqual(result, ['clone', ['slice', 'slice', 'clone', 'clone'], 'clone'])

    def test_discrete_grid_placement_and_spacing_use_the_sampled_style(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            e.style.gridArea = '5';
            e.style.borderSpacing = '3px 4px';
            const a = e.animate([{gridArea:'1 / 2', borderSpacing:'4px 6px'},
                                 {gridArea:'span 3 / auto', borderSpacing:'8px 8px'}],
                                {duration:1000, composite:'accumulate', fill:'both'});
            a.pause();
            return [0, 800, 0].map(t => {
                a.currentTime = t;
                const s = getComputedStyle(e);
                return [s.gridArea, s.gridRowStart, s.gridColumn, s.borderSpacing];
            });
        """)
        first = ["1 / 2", "1", "2", "7px 10px"]
        self.assertEqual(result, [first, ["span 3", "span 3", "auto", "10px 11px"], first])

    def test_linear_easing_resolves_calculated_nan(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            e.style.animationTimingFunction = 'linear(calc(0 / 0), 1)';
            return [e.style.animationTimingFunction, getComputedStyle(e).animationTimingFunction];
        """)
        self.assertEqual(result, ["linear(0 0%, 1 100%)"] * 2)

    def test_color_length_named_and_font_axis_composition(self):
        result = self.sample("""
            const e = document.createElement('div');
            e.style.cssText = 'caret-color:rgb(128,128,128);column-rule:solid;column-rule-color:black;' +
                'column-width:12px;anchor-name:--base;font-variation-settings:"wght" 200';
            stage.append(e);
            const a = e.animate({
                caretColor:['red','red'], columnRuleColor:['blue','blue'],
                columnWidth:['2px','10px'], anchorName:['--before','--after'],
                fontVariationSettings:['"wght" 100','"wght" 500']
            }, {duration:1000, composite:'accumulate'});
            a.pause();
            return [250,750].map(time => {
                a.currentTime = time;
                const s = getComputedStyle(e);
                return [s.caretColor,s.columnRuleColor,s.columnWidth,s.anchorName,s.fontVariationSettings];
            });
        """)
        self.assertEqual(result, [
            ["rgb(255, 128, 128)", "rgb(0, 0, 255)", "16px", "--before", '"wght" 400'],
            ["rgb(255, 128, 128)", "rgb(0, 0, 255)", "20px", "--after", '"wght" 600'],
        ])

    def test_registered_track_updates_dependent_width(self):
        result = self.sample("""
            CSS.registerProperty({name:'--Offset', syntax:'<length>', inherits:false, initialValue:'4px'});
            const e = document.createElement('div');
            e.style.cssText = '--Offset: 20px; --alias: var(--Offset); width: var(--alias)';
            stage.append(e);
            const a = e.animate([{'--Offset':'revert-layer'}, {'--Offset':'60px'}], 1000);
            a.pause();
            return [500, 250, 500].map(t => {
                a.currentTime = t;
                return [getComputedStyle(e).getPropertyValue('--Offset'), e.getBoundingClientRect().width];
            });
        """)
        self.assertEqual(result, [["40px", 40], ["30px", 30], ["40px", 40]])

    def test_css_wide_opacity_and_wide_gamut_custom_track(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            stage.style.opacity = '.6';
            e.style.opacity = '.1';
            const opacity = ['initial', 'inherit', 'unset', 'revert'].map(from => {
                const a = e.animate({opacity:[from, .2]}, 100);
                a.pause();
                a.currentTime = 50;
                const value = getComputedStyle(e).opacity;
                a.cancel();
                return value;
            });
            CSS.registerProperty({name:'--ink', syntax:'<color>', inherits:false, initialValue:'red'});
            e.style.backgroundColor = 'var(--ink)';
            const a = e.animate({'--ink':['color(display-p3 1 0 0)', 'oklab(0.5 0 0)']}, 100);
            a.pause();
            a.currentTime = 50;
            const style = getComputedStyle(e);
            return [opacity, style.getPropertyValue('--ink'), style.backgroundColor];
        """)
        ink = "oklab(0.574287 0.131021 0.072501)"
        self.assertEqual(result, [["0.6", "0.4", "0.6", "0.6"], ink, ink])

    def test_easing_lists_and_first_step(self):
        result = self.sample("""
            const e = document.createElement('div');
            const sheet = document.createElement('style');
            stage.append(e, sheet);
            sheet.textContent = '@keyframes grow { from {width:0px} to {width:100px} }' +
                                '@keyframes move { from {left:0px} to {left:100px} }';
            e.style.cssText = 'position:absolute;animation:grow 1s paused both, move 1s paused both;' +
                              'animation-timing-function:steps(2, start), linear(0, 1)';
            const style = getComputedStyle(e);
            const start = [style.width, style.left];
            for (const a of e.getAnimations()) a.currentTime = 250;
            return [start, style.width, style.left, style.animationTimingFunction];
        """)
        self.assertEqual(result, [["50px", "0px"], "50px", "25px", "steps(2, start), linear(0 0%, 1 100%)"])

    def test_line_height_resolves_font_units_and_preserves_unitless_inheritance(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            e.style.fontSize = '10px';
            const sized = e.animate({lineHeight:['3em', '5em']}, 100);
            sized.pause();
            sized.currentTime = 50;
            e.style.fontSize = '20px';
            const relative = getComputedStyle(e).lineHeight;
            sized.cancel();
            stage.style.lineHeight = '97px';
            const mixed = e.animate({lineHeight:['inherit', '2']}, 100);
            mixed.pause();
            mixed.currentTime = 25;
            return [relative, getComputedStyle(e).lineHeight];
        """)
        self.assertEqual(result, ["80px", "97px"])

    def test_keyframe_lengths_and_weights_follow_current_font_metrics(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            const effect = e.animate([
                {letterSpacing:'1em', wordSpacing:'2em', perspective:'3em', fontWeight:'bolder'},
                {letterSpacing:'3em', wordSpacing:'4em', perspective:'5em', fontWeight:'bolder'},
            ], {duration:1000, fill:'both'});
            effect.pause();
            effect.currentTime = 500;
            return [[12, 200], [20, 700], [12, 200]].map(([size, weight]) => {
                stage.style.fontSize = size + 'px';
                stage.style.fontWeight = weight;
                const style = getComputedStyle(e);
                return [style.letterSpacing, style.wordSpacing, style.perspective, style.fontWeight];
            });
        """)
        first = ["24px", "36px", "48px", "400"]
        self.assertEqual(result, [first, ["40px", "60px", "80px", "900"], first])

    def test_phase_boundaries_agree_with_sampled_opacity(self):
        result = self.sample("""
            function sample(options, rate, local) {
                const e = document.createElement('div');
                stage.append(e);
                const a = e.animate({opacity:[0, 1]}, {fill:'both', ...options});
                a.pause();
                a.playbackRate = rate;
                a.currentTime = local;
                const timing = a.effect.getComputedTiming();
                return [String(timing.currentIteration), timing.progress, Number(getComputedStyle(e).opacity)];
            }
            return [
                sample({duration:80, delay:12, endDelay:-80}, 1, 12),
                sample({duration:80, iterations:2, endDelay:-80}, 1, 80),
                sample({duration:0, iterations:Infinity, iterationStart:0.25, direction:'alternate-reverse'}, 1, 1),
                sample({duration:40, iterations:2}, -1, 80),
            ];
        """)
        self.assertEqual(result, [["0", 0, 0], ["1", 0, 0], ["Infinity", 0.75, 0.75], ["1", 1, 1]])

    def test_transition_all_uses_every_registered_property_track(self):
        result = self.sample("""
            const box = document.createElement('div');
            box.style.cssText = 'transition:all 10s linear;letter-spacing:2px;word-spacing:4px;perspective:20px';
            stage.append(box);
            getComputedStyle(box).wordSpacing;
            Object.assign(box.style, {letterSpacing:'12px', wordSpacing:'24px', perspective:'80px'});
            const transitions = box.getAnimations();
            for (const transition of transitions) {
                transition.pause();
                transition.currentTime = 5000;
            }
            const style = getComputedStyle(box);
            return [transitions.map(a => a.transitionProperty).sort(),
                    style.letterSpacing, style.wordSpacing, style.perspective];
        """)
        self.assertEqual(result, [["letter-spacing", "perspective", "word-spacing"], "7px", "14px", "50px"])

    def test_shorthand_preserves_omitted_durations_and_resets_timeline_ranges(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            e.style.animation = '400ms slide, fade both';
            const style = e.style;
            return [style.animationDuration, getComputedStyle(e).animationDuration, style.animationTimeline,
                    style.animationRangeStart, style.animationRangeEnd, style.animationDelay];
        """)
        self.assertEqual(result, ["400ms, auto", "0.4s, 0s", "auto", "normal", "normal", "0s, 0s"])

    def test_animation_shorthand_longhands_can_be_removed_and_replaced(self):
        result = self.sample("""
            const el = document.createElement('div'), style = el.style;
            stage.append(el);
            style.setProperty('animation', 'slide 40ms linear, fade 3s both', 'important');
            const names = Array.from(style).sort();
            const old = style.removeProperty('animation-name');
            const incomplete = style.animation;
            style.setProperty('animation-name', 'rotate, fade', 'important');
            const restored = style.animation;
            style.animationDuration = 'auto';
            return [names, old, incomplete, restored, style.animation, getComputedStyle(el).animationDuration];
        """)
        self.assertEqual(result, [
            sorted("animation-" + name for name in ("name", "duration", "delay", "direction",
                   "iteration-count", "play-state", "fill-mode", "timing-function", "timeline",
                   "range-start", "range-end")),
            "slide, fade", "", "40ms linear 0s 1 normal none running rotate, 3s ease 0s 1 normal both running fade",
            "", "0s",
        ])

    def test_pending_rate_follows_the_ready_task(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "rate.html"
            page.write_text("""<!doctype html><div></div><script>
                const states = [];
                (async () => {
                    const a = document.querySelector('div').animate({opacity:[0,1]}, 60000);
                    const state = () => states.push([a.playbackRate, a.pending]);
                    await a.ready;
                    a.currentTime = 20000;
                    const previous = a.ready;
                    a.updatePlaybackRate(2);
                    state();
                    const pending = a.ready;
                    a.updatePlaybackRate(0);
                    states.push(pending !== previous && a.ready === pending);
                    await pending;
                    state();
                    const held = a.currentTime;
                    await new Promise(requestAnimationFrame);
                    states.push(a.currentTime === held);
                    a.updatePlaybackRate(3);
                    a.reverse();
                    state();
                    await a.ready;
                    state();
                    a.pause();
                    a.updatePlaybackRate(4);
                    state();
                    a.currentTime = 200;
                    state();
                    a.updatePlaybackRate(-2);
                    state();
                    a.play();
                    a.updatePlaybackRate(5);
                    a.finish();
                    states.push([a.playbackRate, a.currentTime, a.pending]);
                    a.cancel();
                })();
            </script>""")
            result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                     "--quiet", "--wait", "1", "--eval", "states"],
                                    check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [
            [1, True], True, [0, False], True, [0, True], [-3, False],
            [-3, True], [4, False], [-2, False], [5, 60000, False],
        ])

    def test_pending_play_uses_the_rendering_opportunity_time(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "start.html"
            page.write_text("""<!doctype html><main></main><script>
                const result = [];
                (async () => {
                    const target = document.querySelector('main');
                    const frame = () => new Promise(requestAnimationFrame);
                    const first = await frame();
                    const a = target.animate(null, 60000);
                    await a.ready;
                    result.push(a.startTime === first);
                    await new Promise(resolve => setTimeout(resolve));
                    const b = target.animate(null, 60000);
                    const c = target.animate(null, 60000);
                    const next = await frame();
                    await Promise.all([b.ready, c.ready]);
                    result.push(b.startTime === next, c.startTime === next);
                })();
            </script>""")
            output = subprocess.check_output([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                              "--quiet", "--wait", "1", "--eval", "result"], text=True)
        self.assertEqual(json.loads(output), [True, True, True])

    def test_pause_holds_the_time_of_the_ready_frame_at_the_previous_rate(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "pause.html"
            page.write_text("""<!doctype html><main></main><script>
                const results = [];
                (async () => {
                    for (const rate of [1, -2]) {
                        const a = document.querySelector('main').animate({opacity:[0, 1]}, 60000);
                        await a.ready;
                        a.playbackRate = rate;
                        a.currentTime = 10000;
                        await new Promise(resolve => setTimeout(resolve));
                        const start = a.startTime;
                        a.pause();
                        a.updatePlaybackRate(3);
                        await a.ready;
                        const expected = (a.timeline.currentTime - start) * rate;
                        results.push(Math.abs(a.currentTime - expected) < 0.001 &&
                                     a.startTime === null && a.playbackRate === 3);
                        a.cancel();
                    }
                })();
            </script>""")
            output = subprocess.check_output([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                              "--quiet", "--wait", "1", "--eval", "results"], text=True)
        self.assertEqual(json.loads(output), [True, True])

    def test_range_dictionaries_require_typed_length_percentage_offsets(self):
        result = self.sample("""
            const animation = new Animation(new KeyframeEffect(stage, {}, 100));
            return [{offset:CSS.px(24)}, {rangeName:'exit',offset:CSS.percent(15)},
                    {offset:CSS.em(2)}, {offset:CSS.deg(5)}, {offset:'20px'},
                    'exit 2em', {}, {rangeName:'contain'}].map(value => {
                try { animation.rangeStart = value; return true; }
                catch (error) { return error.name; }
            });
        """)
        self.assertEqual(result, [True, True, "TypeError", "TypeError", "TypeError", True, True, True])

    def test_cross_document_effects_sample_and_list_in_the_target_document(self):
        result = self.sample("""
            const frame = document.createElement('iframe'), host = document.createElement('div');
            stage.append(frame, host);
            const doc = frame.contentDocument, child = doc.createElement('div');
            doc.body.append(child);
            try {
                const effect = new KeyframeEffect(child, {opacity:[0,1]}, {duration:1000,fill:'both'});
                const movement = new Animation(effect, document.timeline);
                movement.pause();
                movement.currentTime = 250;
                const local = host.animate({opacity:[0,1]}, {duration:1000,fill:'both'});
                local.pause();
                local.currentTime = 750;
                const sample = () => [document.getAnimations().includes(movement),
                    doc.getAnimations().includes(movement), child.getAnimations().includes(movement),
                    frame.contentWindow.getComputedStyle(child).opacity, getComputedStyle(host).opacity];
                const before = sample();
                effect.target = host;
                const after = sample();
                movement.commitStyles();
                return [before, after, host.style.opacity];
            } catch (e) { return [e.name, e.message]; }
        """)
        self.assertEqual(result, [[False, True, True, "0.25", "0.75"],
                                  [True, False, False, "1", "0.75"], "0.25"])

    def test_transition_order_follows_the_tree_and_style_change_generation(self):
        result = self.sample("""
            const later = document.createElement('div'), earlier = document.createElement('div');
            for (const node of [earlier,later])
                node.style.cssText = 'width:10px;height:10px;opacity:.5;transition:all 60s linear';
            stage.append(earlier, later);
            getComputedStyle(later).opacity;
            later.style.opacity = '1';
            getComputedStyle(later).opacity;
            earlier.style.width = '40px';
            getComputedStyle(earlier).width;
            earlier.style.opacity = '1';
            earlier.style.height = '30px';
            return document.getAnimations().filter(a => a instanceof CSSTransition &&
                [earlier,later].includes(a.effect.target)).map(a =>
                    [a.effect.target === earlier ? 'earlier' : 'later', a.transitionProperty]);
        """)
        self.assertEqual(result, [["earlier","width"], ["earlier","height"], ["earlier","opacity"],
                                  ["later","opacity"]])

    def test_interrupted_transitions_scale_duration_and_negative_delay_on_each_reversal(self):
        result = self.sample("""
            const box = document.createElement('div');
            box.style.cssText = 'opacity:0;transition:opacity 4s linear -1s';
            stage.append(box);
            getComputedStyle(box).opacity;
            const samples = [];
            for (const target of [1, 0, 1]) {
                box.style.opacity = target;
                const opacity = Number(getComputedStyle(box).opacity);
                const timing = box.getAnimations()[0].effect.getTiming();
                samples.push([opacity, timing.duration, timing.delay]);
            }
            return samples;
        """)
        for sample, expected in zip(result, [[0.25,4000,-1000], [0.1875,1000,-250],
                                             [0.390625,3250,-812.5]], strict=True):
            for actual, target in zip(sample, expected, strict=True):
                self.assertAlmostEqual(actual, target, places=5)

    def test_removed_transition_keeps_its_keyframes_and_can_be_replayed(self):
        result = self.sample("""
            const box = document.createElement('div');
            box.style.cssText = 'opacity:0;transition:opacity 4s steps(4, end)';
            stage.append(box);
            getComputedStyle(box).opacity;
            box.style.opacity = '1';
            const transition = box.getAnimations()[0];
            const endpoints = transition.effect.getKeyframes().map(k => [k.offset, k.opacity, k.easing]);
            box.style.transitionProperty = 'none';
            const canceled = transition.playState;
            transition.play();
            transition.pause();
            transition.currentTime = 1500;
            return [endpoints, transition.effect.getTiming().easing, canceled, getComputedStyle(box).opacity,
                    box.getAnimations().includes(transition), transition.transitionProperty];
        """)
        self.assertEqual(result, [[[0, "0", "linear"], [1, "1", "linear"]], "steps(4)", "idle", "0.25", True, "opacity"])

    def test_playback_events_keep_the_sampled_time_and_follow_finished_promises(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "playback.html"
            page.write_text("""<!doctype html><div></div><script>
                const results = [], el = document.querySelector('div');
                const lower = el.animate({opacity:1}, {duration:1,fill:'forwards'});
                const upper = el.animate({opacity:1}, {duration:1,fill:'forwards'});
                lower.finished.then(() => queueMicrotask(() => results.push('promise')));
                lower.onremove = event => {
                    results.push([event instanceof AnimationPlaybackEvent, event.currentTime,
                        event.timelineTime === document.timeline.currentTime, event.isTrusted]);
                    const authored = new AnimationPlaybackEvent('sample', {currentTime:CSS.ms(12)});
                    results.push([authored.currentTime.to('ms').value, authored.timelineTime, authored.isTrusted]);
                };
                </script>""")
            output = subprocess.check_output([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                              "--quiet", "--wait", "1", "--eval", "results"], text=True)
            self.assertEqual(json.loads(output), ["promise", [True, 1, True, True], [12, None, False]])

    def test_replaced_animations_dispatch_remove_in_composite_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "replacement.html"
            page.write_text("""<!doctype html><div></div><script>
                const removed = [];
                const target = document.querySelector('div');
                const animations = Array.from({length: 5}, (_, i) => {
                    const a = target.animate({opacity: 0.5}, {duration: 1, fill:'forwards'});
                    a.onremove = () => removed.push(i);
                    return a;
                });
            </script>""")
            result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                     "--quiet", "--wait", "1", "--eval", "removed"],
                                    check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [0, 1, 2, 3])

    def test_seek_after_finish_restores_discovery_and_finish_notification(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = Path(tmp) / "replay.html"
            page.write_text("""<!doctype html><div></div><script>
                const target = document.querySelector('div');
                const animation = target.animate([{opacity:0}, {opacity:1}], 40);
                const events = [];
                animation.onfinish = () => {
                    events.push('finish');
                    if (events.length === 1) {
                        animation.currentTime = 0;
                        events.push(target.getAnimations().includes(animation));
                    }
                };
            </script>""")
            result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                     "--quiet", "--wait", "1", "--eval", "events"],
                                    check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), ['finish', True, 'finish'])

    def test_commit_samples_only_through_the_selected_effect(self):
        result = self.sample("""
            const e = document.createElement('div');
            stage.append(e);
            e.style.opacity = '0.1';
            const first = e.animate({opacity:[0.2,0.6]}, {duration:1000,fill:'both'});
            const second = e.animate({opacity:[0.9,0.9]}, {duration:1000,fill:'both'});
            first.pause();
            second.pause();
            first.currentTime = 500;
            first.commitStyles();
            const top = Number(getComputedStyle(e).opacity);
            second.cancel();
            first.cancel();
            return [top, Number(getComputedStyle(e).opacity)];
        """)
        self.assertAlmostEqual(result[0], 0.9, places=6)
        self.assertAlmostEqual(result[1], 0.4, places=6)

    def test_box_lifetime(self):
        result = self.sample("""
            const e = document.createElement('div');
            const child = document.createElement('div');
            child.style.height = '30px';
            e.append(child);
            stage.append(e);
            return ['display','contentVisibility'].map((name,i) => {
                const from = i ? 'visible' : 'block', to = i ? 'hidden' : 'none';
                const a = e.animate({[name]:[from,to]}, {duration: 1000, fill:'both'});
                a.pause();
                const samples = [0,800,1000,200].map(t => {
                    a.currentTime = t;
                    return [getComputedStyle(e)[name], e.getBoundingClientRect().height];
                });
                a.cancel();
                return samples;
            });
        """)
        self.assertEqual(result, [[["block", 30], ["block", 30], ["none", 0], ["block", 30]],
                                  [["visible", 30], ["visible", 30], ["hidden", 0], ["visible", 30]]])


if __name__ == "__main__":
    unittest.main()
