import json
import os
from pathlib import Path
import subprocess
import unittest


class ViewTransitionFrames(unittest.TestCase):
    def frames(self, indices, name="view-transition.html"):
        fixture = Path(__file__).with_name(name)
        command = [os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                   "--width", "16", "--height", "16", "--frames", ",".join(map(str, indices)), "--oracle"]
        result = subprocess.run(command, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        stride = 16 * 16 * 4
        self.assertEqual(len(result.stdout), len(indices) * stride)
        return [result.stdout[i:i+4] for i in range(0, len(result.stdout), stride)]

    def test_effect_targets_use_the_pseudo_selector_parser(self):
        page = Path(__file__).with_name("view-transition.html").resolve()
        expression = """(() => {
            const root = document.documentElement;
            const target = selector => new KeyframeEffect(root, [], {pseudoElement:selector}).pseudoElement;
            return [target('::VIEW-TRANSITION-GROUP(Tile)'), target('::view-transition-old(Other)'),
                    target(':before'), target('::highlight(Accent)')];
        })()"""
        output = subprocess.check_output([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                          "--quiet", "--eval", expression], text=True)
        self.assertEqual(json.loads(output), ["::view-transition-group(tile)", "::view-transition-old(other)",
                                             "::before", "::highlight(accent)"])

    def test_named_pseudos_cascade_and_inherit_across_the_transition_tree(self):
        page = Path(__file__).with_name("view-transition.html").resolve()
        script = """(() => {
            const root = document.documentElement;
            const sheet = document.createElement('style');
            root.append(sheet);
            sheet.textContent = `
              ::view-transition-group(tile) { animation-duration: 900ms; }
              ::view-transition-group(*) { animation-duration: 2s; animation-fill-mode: forwards; }
              .long::view-transition-group(*) { animation-duration: var(--delay); }
              ::view-transition-image-pair(tile) { animation-fill-mode: backwards; }
              ::view-transition-new(*) { position: fixed; }
            `;
            root.style.setProperty('--delay', '5s');
            const groups = ['tile','panel'].map(name => ['group','image-pair','new'].map(role =>
                getComputedStyle(root, '::view-transition-' + role + '(' + name + ')')));
            const sample = () => groups.map(group => group.map(style =>
                [style.animationDuration, style.animationFillMode, style.position]));
            const first = sample();
            root.classList.add('long');
            return [first, sample()];
        })()"""
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                 "--quiet", "--eval", script], check=True, capture_output=True, text=True)
        def group(time, image_fill):
            return [[time, "forwards", "absolute"], [time, image_fill, "absolute"],
                    [time, image_fill, "fixed"]]
        self.assertEqual(json.loads(result.stdout), [
            [group("0.9s", "backwards"), group("2s", "forwards")],
            [group("5s", "backwards"), group("5s", "forwards")],
        ])

    def test_layer_and_origin_rollback_reveal_lower_view_styles(self):
        page = Path(__file__).with_name("view-transition.html").resolve()
        script = """(() => {
            const sheet = document.createElement('style');
            sheet.textContent = `
              @layer theme { ::view-transition-group(*) { animation-duration: 1.25s } }
              @layer controls {
                ::view-transition-group(layered) { animation-duration: 4s }
                ::view-transition-group(layered) { animation-duration: revert-layer }
              }
              ::view-transition-group(plain) { animation-duration: revert }
            `;
            document.head.append(sheet);
            return ['layered','plain'].map(name => getComputedStyle(document.documentElement,
                '::view-transition-group(' + name + ')').animationDuration);
        })()"""
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                 "--quiet", "--eval", script], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), ["1.25s", "0.25s"])

    def test_authored_keyframes_follow_the_view_pseudo_cascade(self):
        page = Path(__file__).with_name("view-transition-layer-style.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri() + "#inspect", "--quiet",
                                 "--wait", "1", "--eval", "inspected"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [0, 4000, "paused", 800, ["0.2", "0.8"], "0.5", 0, "idle"])

    def test_authored_opacity_is_composited_at_each_seek_time(self):
        indices = [0, 12, 6, 18, 0]
        pixels = self.frames(indices, "view-transition-layer-style.html")
        self.assertEqual(pixels[0], pixels[-1])
        for index, pixel in zip(indices, pixels):
            new_opacity = .2 + .6 * index / 24
            red = 255 * .5 * (1 - new_opacity)
            with self.subTest(index=index):
                self.assertAlmostEqual(pixel[0], red, delta=2)
                self.assertAlmostEqual(pixel[2], 255 - red, delta=2)
                self.assertEqual((pixel[1], pixel[3]), (0, 255))

    def test_view_transition_rule_descriptors_parse_and_serialize(self):
        page = Path(__file__).with_name("view-transition.html").resolve()
        script = """(() => {
            const style = document.createElement('style');
            style.textContent = '@view-transition { types: a b; navigation: AUTO }';
            document.head.append(style);
            const sheet = style.sheet;
            const rule = text => {
                try { sheet.insertRule(text, sheet.cssRules.length); }
                catch (error) { return error.name; }
                const added = sheet.cssRules[sheet.cssRules.length - 1];
                return [added.cssText, added.navigation, Array.from(added.types), added.type,
                        added instanceof CSSViewTransitionRule];
            };
            const results = [sheet.cssRules[0].cssText];
            for (const text of ['@view-transition{}', '@view-transition { navigation: none; types: slide fade }',
                                '@view-transition { types: none }', '@view-transition { types: none slide }',
                                '@view-transition { types: inherit }', '@view-transition { types: -ua-x }',
                                '@view-transition { navigation: none !important }',
                                '@view-transition { navigation: auto; navigation: none; color: red }',
                                '@view-transition x {}', '@VIEW-TRANSITION { types: A }'])
                results.push(rule(text));
            const readonly = sheet.cssRules[1];
            readonly.navigation = 'auto';
            readonly.types = ['other'];
            results.push([readonly.navigation, readonly.types.length, Object.isFrozen(readonly.types)]);
            return results;
        })()"""
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval", script],
                                check=True, capture_output=True, text=True)
        empty = ["@view-transition { }", "", [], 0, True]
        self.assertEqual(json.loads(result.stdout), [
            "@view-transition { navigation: auto; types: a b; }",
            empty,
            ["@view-transition { navigation: none; types: slide fade; }", "none", ["slide", "fade"], 0, True],
            ["@view-transition { types: none; }", "", [], 0, True],
            empty, empty, empty, empty,
            ["@view-transition { navigation: none; }", "none", [], 0, True],
            "SyntaxError",
            ["@view-transition { types: A; }", "", ["A"], 0, True],
            ["", 0, True],
        ])

    def test_groups_take_the_captured_writing_and_compositing_properties(self):
        page = Path(__file__).with_name("view-transition-group-capture.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri() + "#inspect", "--quiet",
                                 "--wait", "1", "--eval", "inspected"], check=True, capture_output=True, text=True)
        initial = ["normal", "horizontal-tb", "ltr", "none"]
        self.assertEqual(json.loads(result.stdout), [initial, ["multiply", "vertical-rl", "ltr", "blur(2px)"], initial])

    def test_hit_testing_returns_the_document_element_over_the_pseudo_tree(self):
        page = Path(__file__).with_name("view-transition-hit-test.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri() + "#inspect", "--quiet",
                                 "--wait", "1", "--eval", "inspected"], check=True, capture_output=True, text=True)
        live, root = ["html", "body", "html"], ["html"]
        self.assertEqual(json.loads(result.stdout), [
            [["html", live], "html", live, live, "c"],
            [["html", root], "html", root, root, "c"],
        ])

    def test_transition_classes_are_space_separated_custom_identifiers(self):
        page = Path(__file__).with_name("view-transition.html").resolve()
        expression = """(() => {
            const el = document.body;
            el.style.viewTransitionClass = 'card Top';
            el.style.viewTransitionClass = 'card none';
            return [el.style.viewTransitionClass, getComputedStyle(el).viewTransitionClass,
                    CSS.supports('view-transition-class', 'default'),
                    CSS.supports('view-transition-class', 'card,Top')];
        })()"""
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(),
                                 "--quiet", "--eval", expression],
                                check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), ['card Top', 'card Top', False, False])

    def test_seek_samples_captured_surfaces_before_and_after_the_update(self):
        start, middle, early, repeated, skipped = self.frames([0,4,2,4,16])
        self.assertEqual(start, bytes([255, 0, 0, 255]))
        self.assertGreater(early[0], middle[0])
        self.assertGreater(middle[0], 0)
        self.assertGreater(early[2], 0)
        self.assertEqual(middle, repeated)
        self.assertEqual(skipped, bytes([0, 0, 255, 255]))

    def test_paused_groups_keep_their_time_while_the_new_image_changes(self):
        start, middle, paused, updated, repeated = self.frames([0,4,6,7,6])
        self.assertEqual(start, bytes([255, 0, 0, 255]))
        self.assertEqual(paused, middle)
        self.assertEqual(updated, bytes([paused[0], paused[2], 0, 255]))
        self.assertEqual(repeated, paused)


if __name__ == "__main__":
    unittest.main()
