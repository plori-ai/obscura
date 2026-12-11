import json
import os
from pathlib import Path
import subprocess
import unittest


def frames_by_order(fixture, width, height, orders):
    frame_bytes = width * height * 4
    for order in orders:
        result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                 "--width", str(width), "--height", str(height),
                                 "--frames", ",".join(map(str, order)), "--oracle"],
                                check=True, capture_output=True)
        if len(result.stdout) != len(order) * frame_bytes:
            raise AssertionError(f"expected {len(order)} frames, got {len(result.stdout)} bytes")
        yield order, [result.stdout[i * frame_bytes:(i + 1) * frame_bytes] for i in range(len(order))]


class DocumentAnimationClock(unittest.TestCase):
    def assert_rows_repeat(self, fixture, width, height, row_height, times, orders):
        reference = {}
        rows = height // row_height
        row_bytes = width * row_height * 4
        for order, frames in frames_by_order(fixture, width, height, orders):
            for time, frame in zip(order, frames):
                for row in range(rows):
                    strip = frame[row * row_bytes:(row + 1) * row_bytes]
                    with self.subTest(order=order, frame=time, row=row):
                        self.assertEqual(strip, reference.setdefault((time, row), strip))
        for row in range(rows):
            with self.subTest(row=row):
                self.assertGreater(len({reference[t, row] for t in times}), 2)

    def test_document_animation_events_and_promises_repeat_across_processes(self):
        fixture = Path(__file__).with_name("animation-event-order.html")
        for process in range(4):
            with self.subTest(process=process):
                result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                         "--width", "1", "--height", "1", "--frames", "0",
                                         "--timeout", "30"], capture_output=True)
                self.assertEqual(result.returncode, 0, result.stderr.decode())
                self.assertEqual(len(result.stdout), 4)

    def test_embedded_animation_queries_use_the_current_content_box(self):
        page = Path(__file__).with_name("animation-embedded-viewport.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri() + "#sample", "--quiet",
                                 "--wait", "1", "--eval", "sampled"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [0, ["wide"], 0, ["wide"]])

    def test_base_display_controls_the_lifetime_of_a_pseudo_animation(self):
        page = Path(__file__).with_name("animation-pseudo-display.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
                                 "observe()"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [[1, "none"], [0, "idle"], [1, True, "paused"],
                                                    [0, "idle"], [1, True]])

    def test_transition_events_follow_phase_crossings_and_report_the_effect(self):
        page = Path(__file__).with_name("transition-event-phases.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri() + "#trace", "--quiet",
                                 "--wait", "2", "--eval", "traced"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [
            ["transitionrun", 0, True], 2500, ["transitionstart", 0, True],
            6000, ["transitionend", 4, True], 1800, ["transitionstart", 4, True],
            300, ["transitionend", 0, True], 5800, ["transitionstart", 0, True],
            ["transitionend", 4, True], 3500, ["transitionstart", 4, True],
            "cancel", ["transitioncancel", 2.5, True],
        ])

    def test_css_events_follow_phase_crossings_in_both_directions(self):
        fixture = Path(__file__).with_name("animation-phase-events.html")
        result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                 "--width", "1", "--height", "1", "--frames", "0", "--timeout", "30"],
                                capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(len(result.stdout), 4)

    def test_scroll_offsets_sample_the_scroll_and_view_effects_in_any_order(self):
        fixture = Path(__file__).with_name("animation-scroll-clock.html")
        offsets = [0, 80, 40, 110, 300, 80, 0]
        width, height = 82, 20
        result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                 "--width", str(width), "--height", str(height), "--oracle",
                                 "--frames", ",".join(str(v // 10) for v in offsets), "--timeout", "30"],
                                capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(len(result.stdout), len(offsets) * width * height * 4)
        for i, offset in enumerate(offsets):
            scroll = offset / 300
            view = max(0, min(1, (offset - 40) / 70))
            for row, opacity in [(5, scroll), (15, view)]:
                index = ((i * height + row) * width + 5) * 4
                red, green, blue, alpha = result.stdout[index:index + 4]
                with self.subTest(offset=offset, row=row):
                    self.assertEqual((green, blue, alpha), (red, red, 255))
                    self.assertAlmostEqual(red, 255 * (1 - opacity), delta=1)

    def test_scroll_animations_activate_freeze_and_realign(self):
        fixture = Path(__file__).with_name("scroll-animation-lifecycle.html")
        result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                 "--width", "100", "--height", "80", "--frames", "0", "--timeout", "10"],
                                capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(len(result.stdout), 100 * 80 * 4)

    def test_scroll_triggers_retain_active_state_until_the_exit_boundary(self):
        fixture = Path(__file__).with_name("scroll-animation-trigger.html")
        result = subprocess.run([os.environ["OBSCURA_BIN"], "video-frames", str(fixture),
                                 "--width", "100", "--height", "80", "--frames", "0", "--timeout", "10"],
                                capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        self.assertEqual(len(result.stdout), 100 * 80 * 4)

    def test_keyword_and_colour_values_interpolate_by_their_computed_kind(self):
        page = Path(__file__).with_name("transition-keyword-colors.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
                                 "JSON.stringify(inspect())"], check=True, capture_output=True, text=True)
        blue, green, red = "rgb(0, 0, 255)", "rgb(0, 128, 0)", "rgb(255, 0, 0)"
        from_keyword = ["none", [blue, green], [blue, green]]
        self.assertEqual(json.loads(result.stdout), from_keyword + from_keyword + [
            "none", [green, blue], [green, blue],
            *[["rgb(191, 32, 0)", "rgb(64, 96, 0)"]] * 3,
            *[["rgb(0, 32, 191)", "rgb(0, 96, 64)"]] * 3,
            [blue, green], [blue, green], [blue, green],
            ["auto", "10"],
            [0, red],
        ])

    def test_inherited_colour_transitions_only_when_the_inherited_value_changes(self):
        page = Path(__file__).with_name("transition-inherited-color.html").resolve()
        result = subprocess.run([os.environ["OBSCURA_BIN"], "fetch", page.as_uri(), "--quiet", "--eval",
                                 "JSON.stringify(inspect())"], check=True, capture_output=True, text=True)
        self.assertEqual(json.loads(result.stdout), [[], [1, "rgb(64, 0, 191)"]])

    def test_reordered_and_repeated_frames_match_for_each_effect(self):
        times = [0, 4, 8, 12, 20, 36, 56, 68, 72, 88]
        self.assert_rows_repeat(Path(__file__).with_name("animation-clock-order.html"), 80, 36, 12, times,
                                [times, times[::-1], [36, 4, 68, 36, 0, 88, 12, 8, 72, 20, 56, 4]])

    def test_animations_pending_when_the_clock_starts_match_in_every_order(self):
        times = list(range(0, 96, 4))
        self.assert_rows_repeat(Path(__file__).with_name("animation-seek-orders.html"), 80, 72, 8, times,
                                [times, times[::-1], [36, 4, 68, 36, 0, 88, 12, 8, 72, 20, 56, 4, 92, 44,
                                                      16, 60, 24, 84, 28, 40, 48, 52, 64, 76, 80, 32]])

    def test_view_transition_started_during_load_matches_in_every_order(self):
        times = list(range(0, 96, 4))
        self.assert_rows_repeat(Path(__file__).with_name("view-transition-seek-orders.html"), 80, 12, 12, times,
                                [times, times[::-1], [36, 4, 68, 36, 0, 88, 12, 8, 72, 20, 56, 4, 92, 44,
                                                      16, 60, 24, 84, 28, 40, 48, 52, 64, 76, 80, 32]])


if __name__ == "__main__":
    unittest.main()
