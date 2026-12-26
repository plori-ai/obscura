from __future__ import annotations

import http.server
import json
import math
import os
import re
import shutil
import signal
import struct
import subprocess
import tempfile
import threading
import time
import unittest
import wave
from fractions import Fraction
from pathlib import Path


DRIVER = os.environ["OBSCURA_BIN"]
TIMELINE = """<!doctype html>
<meta charset="utf-8">
<style>html,body{margin:0;width:100%;height:100%}</style>
<body>
<script>
window.DUR = 2;
window.FPS = 24;
window.seek = t => { document.body.style.backgroundColor = t < 1 ? '#ff0000' : '#0000ff'; };
window.READY = document.fonts.ready.then(() => { seek(0) });
</script>
</body>
"""

TRACE = r"""#!/bin/sh
saved() { printf 'saved %s\n' "$(ls -A "$SAVED" | tr '\n' ' ')" >> "$LOG"; }
printf 'args %s\n' "$*" >> "$LOG"
saved
BODY
"""


class CommandTestCase(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.page = self.work / "index.html"
        self.page.write_text(TIMELINE)

    def command(self, *args, status=0, env=None):
        command, *tail = args
        mode = {"render": [], "check": ["--check"], "stills": ["--stills"]}[command]
        proc = subprocess.run([DRIVER, "render", *mode, *map(str, tail)], capture_output=True, text=True, cwd=self.work,
                              env=dict(os.environ, **(env or {})), timeout=45)
        self.assertEqual(proc.returncode, status, proc.stderr + proc.stdout)
        result = json.loads(proc.stdout.splitlines()[-1])
        self.assertEqual(result["ok"], status == 0, result)
        if status:
            self.assertTrue(result["error"]["message"])
        return result

    def append(self, html):
        with self.page.open("a") as stream:
            stream.write(html)



@unittest.skipUnless(shutil.which("ffmpeg") and shutil.which("ffprobe"), "Video output tests require ffmpeg and ffprobe on PATH.")
class BrowserTest(CommandTestCase):
    def render(self, *args, status=0):
        return self.command("render", self.page, "out.mp4", "--width", "96", "--height", "64", *args, status=status)

    def streams(self, path="out.mp4"):
        out = subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", self.work / path])
        return json.loads(out)["streams"]

    def pixels(self, width=1, fps=24):
        data = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "out.mp4", "-an",
                                        "-vf", f"fps={fps},format=rgb24,scale={width}:1:flags=neighbor", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        return list(zip(data[::3], data[1::3], data[2::3]))

    def test_fixed_size_clip_updates_only_its_pixels(self):
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                        "testsrc2=size=64x48:rate=24:duration=0.5", self.work / "clip.mp4"], check=True)
        self.page.write_text('<style>*{margin:0}</style><img width=64 height=48 data-clip="clip.mp4">'
                             '<script>window.DUR=.5;window.FPS=24;window.READY=Promise.resolve(true);'
                             'window.seek=()=>{};</script>')
        proc = subprocess.run([DRIVER, "render", str(self.page), "fixed.mp4", "--width", "64",
                               "--height", "48", "--oracle", "--stats"], cwd=self.work,
                              text=True, capture_output=True, timeout=45)
        self.assertEqual(proc.returncode, 0, proc.stderr + proc.stdout)
        hashes = re.findall(r"^frame \d+ rgba-sha256 (\w+)$", proc.stderr, re.M)
        repeats = sum(a == b for a, b in zip(hashes, hashes[1:]))
        self.assertEqual(len(hashes), 12)
        self.assertRegex(proc.stderr, rf"change\s+nothing {repeats}\s+composite 0\s+paint {11 - repeats}\s+layout 1")

    def test_label_opacity_reuses_raster_and_preserves_other_rows(self):
        self.page.write_text("""<style>*{margin:0}div{position:absolute;top:7px;left:6px;
            background:navy;color:white;font:12px sans-serif}</style><div>Label</div><script>
            window.FPS=24;window.DUR=1;window.READY=document.fonts.ready;
            window.seek=t=>document.querySelector('div').style.opacity=.1+t*.7;
            </script>""")
        proc = subprocess.run([DRIVER, 'render', str(self.page), 'label.mp4', '--width', '96',
                               '--height', '64', '--oracle', '--stats'], cwd=self.work,
                              text=True, capture_output=True, timeout=45)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        rows = [line.split() for line in proc.stderr.splitlines() if line.startswith('source rasters ')]
        self.assertEqual(len(rows), 1, proc.stderr)
        row, = rows
        self.assertGreater(int(row[row.index('hits') + 1]), 0)
        self.assertLess(int(row[-1]), 24 * 96 * 64)

    def test_projection_replays_the_old_and_new_box(self):
        self.page.write_text("""<style>*{margin:0}div{position:absolute;left:8px;top:6px;
            width:20px;height:16px;background:red}</style><div id=tile></div><script>
            window.FPS=30;window.DUR=1;window.READY=Promise.resolve();
            window.seek=t=>tile.style.transform='perspective(80px) rotateY('+(10+t*30)+'deg)';
            </script>""")
        proc = subprocess.run([DRIVER, "render", self.page, "projected.mp4", "--width", "160",
                               "--height", "80", "--oracle", "--stats"], cwd=self.work,
                              text=True, capture_output=True, timeout=45)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        replay = re.search(r"replayed pixels (\d+)", proc.stderr)
        self.assertIsNotNone(replay, proc.stderr)
        self.assertLess(int(replay[1]), 30 * 160 * 80)
        self.assertRegex(proc.stderr, r"source rasters 1 hits 29\b")

    def test_clipped_projection_matches_full_viewport_sampling(self):
        self.page.write_text("""<style>*{margin:0}.box{position:absolute;left:13px;top:11px;
            width:24px;height:19px;background:navy;border-radius:4px}
            #other{left:33px;top:14px;background:#f309}</style>
            <div class=box id=tile></div><div id=other class=box></div><script>
            window.FPS=30;window.DUR=8;window.READY=Promise.resolve();
            window.seek=t=>{const i=Math.round(t*30),x=Math.sin(i*.4)*24,y=Math.cos(i*.6)*13;
                const depth=[25,80,180][i%3],scale=[.75,1,1.5][i%3];
                tile.style.transform=`perspective(${depth}px) translate(${x}px,${y}px)
                    rotateY(${i*7}deg) rotateZ(${i%70}deg) scale(${scale})`;
                other.style.left=(11+i%70)+'px'};
            </script>""")
        proc = subprocess.run([DRIVER, "video-frames", self.page, "--width", "160", "--height", "80",
                               "--oracle"], cwd=self.work, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                              text=True, timeout=45)
        self.assertEqual(proc.returncode, 0, proc.stderr)

    def test_replacing_caption_text_keeps_an_independent_raster(self):
        self.page.write_text("""<style>*{margin:0}div{position:absolute;left:8px;top:6px;
            width:20px;height:16px;background:linear-gradient(red,blue);transform:rotate(5deg)}
            p{position:absolute;left:80px;top:12px}</style><div></div><p id=label></p><script>
            window.FPS=30;window.DUR=1;window.READY=document.fonts.ready;
            window.seek=t=>label.replaceChildren(document.createTextNode(String(Math.round(t*30)%10)));
            </script>""")
        proc = subprocess.run([DRIVER, "render", self.page, "caption.mp4", "--width", "160",
                               "--height", "80", "--oracle", "--stats"], cwd=self.work,
                              text=True, capture_output=True, timeout=45)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        rasters = re.search(r"source rasters (\d+) hits (\d+)", proc.stderr)
        self.assertIsNotNone(rasters, proc.stderr)
        self.assertLess(int(rasters[1]), 30)
        self.assertGreater(int(rasters[2]), 0)

    def test_timeline_and_contact_sheet(self):
        result = self.render()
        self.assertEqual(set(result), {"ok", "frames", "duration_s", "width", "height", "wall_s", "out", "out_bytes", "audio"})
        self.assertEqual((result["frames"], result["duration_s"], result["audio"]), (48, 2, False))
        stream, = self.streams()
        self.assertEqual((stream["width"], stream["height"], float(stream["duration"])), (96, 64, 2.0))
        self.assertEqual(result["out_bytes"], (self.work / result["out"]).stat().st_size)
        pixels = self.pixels()
        self.assertEqual(len(pixels), 48)
        self.assertTrue(all(r > 230 and b < 10 for r, _, b in pixels[:24]))
        self.assertTrue(all(b > 230 and r < 10 for r, _, b in pixels[24:]))
        result = self.command("stills", "out.mp4")
        self.assertEqual(result, dict(ok=True, out="sheet.jpg", times=[i/4 for i in range(8)]))
        sheet, = self.streams("sheet.jpg")
        self.assertEqual((sheet["width"], sheet["height"]), (192, 256))
        self.command("stills", "out.mp4", "--at", "1.99,0", "--out", "last-first.jpg")

    def test_draft_interval_uses_page_coordinates_and_absolute_time(self):
        self.append('<div style="position:absolute;left:48px;top:0;width:48px;height:64px;background:lime"></div>')
        result = self.render("--from", "0.99", "--to", "1.5", "--quality", "draft")
        self.assertEqual((result["frames"], result["duration_s"], result["width"], result["height"]), (12, 0.5, 48, 32))
        self.assertEqual(self.streams()[0]["width"], 48)
        halves = self.pixels(2)
        self.assertTrue(all(b > 220 and r < 10 for r, _, b in halves[::2]), halves)
        self.assertTrue(all(g > 220 and b < 20 for _, g, b in halves[1::2]), halves)

    def test_check_finds_size_network_and_seek_order(self):
        self.append('<style>html{overflow:hidden}</style><div style="position:absolute;top:90px">Clipped</div>')
        result = self.command("check", self.page, "--width", "96", "--height", "64")
        self.assertEqual(result, dict(ok=True, duration_s=2, fps=24, frames=48, findings=[], warnings=[]))
        self.append('<style>body{height:32px}</style>')
        small = self.command("check", self.page, "--width", "96", "--height", "64", status=1)
        self.assertEqual([f["code"] for f in small["findings"]], ["size_mismatch"])
        hits = []
        class RequestHandler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                hits.append(self.path)
                self.send_response(204)
                self.end_headers()
        server = http.server.HTTPServer(("127.0.0.1", 0), RequestHandler)
        self.addCleanup(server.server_close)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        self.append("""<script>
            document.body.style.width='120px'; let count=0;
            seek=t=>{document.body.style.backgroundColor='rgb('+ (++count*30) +',0,0)'};
            const image = new Image(); image.src = ['ht','tp://127.0.0.1:%d/example'].join('');
        </script>""" % server.server_port)
        result = self.command("check", self.page, "--width", "96", "--height", "64", status=1)
        self.render("--to", "0.05")
        self.assertEqual(hits, [])
        self.assertEqual({f["code"] for f in result["findings"]}, {"size_mismatch", "network_url", "nondeterministic"})
        self.assertEqual(result["error"]["code"], "contract")

    def test_cleared_detached_image_reports_the_blocked_request(self):
        self.append("""<script>
            window.READY = (async () => {
            const img = new Image();
            img.src = ['ht','tps://example.org/cleared'].join('');
            try { await img.decode() } catch {}
            img.removeAttribute('src');
            })();
        </script>""")
        result = self.command("check", self.page, "--width", "96", "--height", "64", status=1)
        self.assertEqual([finding["code"] for finding in result["findings"]], ["network_url"])

    def test_page_failure_codes(self):
        for html, code in [
            ("<script>window.READY=Promise.reject(Error('missing font'))</script>", "not_ready"),
            ("<script>window.seek=t=>{if(t>0)throw Error('bad seek')}</script>", "seek_failed"),
            ('<img data-clip="missing.mp4" width="16" height="16">', "clip_failed"),
            ('<audio data-start="0" src="missing.wav"></audio>', "audio_failed"),
        ]:
            with self.subTest(code=code):
                self.page.write_text(TIMELINE)
                self.append(html)
                result = self.render(status=1)
                self.assertEqual(result["error"]["code"], code)
                if code == "seek_failed":
                    self.assertIn("0.0416667", result["error"]["message"])

        for fps in (0, 1, 15, 61):
            with self.subTest(fps=fps):
                self.page.write_text(TIMELINE + f"<script>window.FPS={fps}</script>")
                status = 0 if 1 <= fps <= 60 else 1
                checked = self.command("check", self.page, "--width", "96", "--height", "64", status=status)
                if status:
                    self.assertEqual(checked["error"]["code"], "contract")
                    self.assertEqual(self.render(status=status)["error"]["code"], "contract")
                    continue
                self.assertEqual((checked["fps"], checked["frames"]), (fps, 2 * fps))
                for mode in ("constant", "variable"):
                    rendered = self.render("--frame-rate", mode, "--oracle")
                    self.assertEqual((rendered["frames"], rendered["duration_s"]), (2 * fps, 2))
                    self.assertEqual(self.packet_frames("out.mp4", fps), (list(range(2 * fps)), 2))

    def test_clip_offset_start_and_last_frame(self):
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=lime:s=96x64:r=24:d=0.5",
                        "-f", "lavfi", "-i", "color=white:s=96x64:r=24:d=0.5", "-filter_complex",
                        "[0:v][1:v]concat=n=2:v=1:a=0", self.work / "my clip.mp4"], check=True)
        self.append('<img style="position:absolute;inset:0" data-clip="my%20clip.mp4" data-clip-start="0.5" '
                    'data-clip-offset="0.25" width="96" height="64">')
        self.render()
        pixels = self.pixels()
        self.assertGreater(pixels[0][0], 225)
        self.assertTrue(all(g > 225 and r < 20 and b < 20 for r, g, b in pixels[12:18]))
        self.assertTrue(all(min(rgb) > 225 for rgb in pixels[18:30]))
        self.assertGreater(pixels[-1][2], 225)

    def test_odd_clip_stride_resolves_against_the_document_base(self):
        media = self.work / "assets"
        media.mkdir()
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=red:s=32x32:r=24:d=0.5",
                        media / "red.mp4"], check=True)
        self.append('<base href="assets/"><img style="position:absolute;inset:0" width="95" height="63" data-clip="red.mp4">')
        self.append("<script>window.seek=()=>{document.body.style.background='blue'}</script>")
        self.render("--to", "0.25")
        self.assertTrue(all(r > 225 and b < 15 for r, _, b in self.pixels()))

    def test_full_width_clip_strips_preserve_row_and_frame_order(self):
        runs = ("color=red:s=640x640:r=24:d=0.25,drawbox=y=320:w=iw:h=320:color=blue:t=fill",
                "color=lime:s=640x640:r=24:d=0.25,drawbox=y=320:w=iw:h=320:color=white:t=fill")
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", runs[0], "-f", "lavfi", "-i", runs[1],
                        "-filter_complex", "[0:v][1:v]concat=n=2:v=1:a=0", self.work / "bands.mp4"], check=True)
        self.append('<img style="position:absolute;inset:0" width="640" height="640" data-clip="bands.mp4">')
        self.command("render", self.page, "out.mp4", "--width", "640", "--height", "640", "--to", "0.5")
        data = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "out.mp4", "-vf",
                                        "fps=24,format=rgb24,scale=1:2:flags=neighbor", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        self.assertEqual(len(data), 12 * 6)
        for index in range(12):
            expected = (255, 0, 0, 0, 0, 255) if index < 6 else (0, 255, 0, 255, 255, 255)
            actual = data[index * 6:(index + 1) * 6]
            self.assertTrue(all(abs(a-b) < 15 for a, b in zip(actual, expected)), (index, actual))

    def test_mixes_tracks_with_volume_start_and_trim(self):
        rate = 48000
        for hz in (440, 960):
            data = [round(10000 * math.sin(2 * math.pi * hz * i / rate)) for i in range(rate)]
            with wave.open(str(self.work / f"{hz}.wav"), "wb") as wav:
                wav.setparams((1, 2, rate, 0, "NONE", ""))
                wav.writeframes(struct.pack(f"<{rate}h", *data))
        self.append('<audio src="440.wav" data-start="0.5"></audio><audio src="960.wav" data-start="0.75" data-volume="0.25"></audio>')
        result = self.render("--from", "0.25", "--to", "1.25")
        self.assertTrue(result["audio"])
        self.assertEqual([s["codec_type"] for s in self.streams()], ["video", "audio"])
        raw = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "out.mp4", "-vn", "-ac", "1",
                                       "-ar", str(rate), "-f", "s16le", "-"])
        samples = struct.unpack(f"<{len(raw)//2}h", raw)
        def amplitude(start, hz):
            block = samples[round(start*rate):round((start+0.1)*rate)]
            return abs(sum(v * math.sin(2*math.pi*hz*i/rate) for i, v in enumerate(block))) * 2 / len(block)
        self.assertLess(max(map(abs, samples[:rate//5])), 10)
        self.assertGreater(amplitude(0.3, 440), 9000)
        self.assertLess(amplitude(0.3, 960), 100)
        self.assertTrue(2000 < amplitude(0.6, 960) < 3000)

    def window_audio_samples(self, channels=1):
        raw = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "out.mp4", "-vn",
                                       "-ac", str(channels), "-ar", "48000", "-f", "s16le", "-"])
        interleaved = struct.unpack(f"<{len(raw)//2}h", raw)
        return [interleaved[channel::channels] for channel in range(channels)]

    def tone_amplitude(self, samples, start, frequency):
        offset = round(start * 48000)
        block = samples[offset:offset + 4800]
        omega = 2 * math.pi * frequency / 48000
        sin = sum(value * math.sin(omega * index) for index, value in enumerate(block))
        cos = sum(value * math.cos(omega * index) for index, value in enumerate(block))
        return 2 * math.hypot(sin, cos) / len(block)

    def audio_buffer(self, sample_rate, seconds, signal):
        self.append(f"""<script>
          const rate = {sample_rate};
          const buffer = new AudioBuffer({{length: Math.round(rate * {seconds}), sampleRate: rate}});
          const samples = buffer.getChannelData(0);
          for (let i = 0; i < samples.length; i++) {{
            const t = i / rate;
            samples[i] = .3 * Math.sin(2 * Math.PI * t * ({signal}));
          }}
          window.AUDIO = buffer;
        </script>""")

    def test_window_audio_absent_leaves_video_silent(self):
        self.assertFalse(self.render("--to", "0.125")["audio"])
        self.assertEqual([s["codec_type"] for s in self.streams()], ["video"])

    def test_window_audio_reads_a_stereo_buffer_after_ready(self):
        self.append("""<script>
          let ready = false;
          window.READY = window.READY.then(() => { ready = true; });
          Object.defineProperty(window, 'AUDIO', {get() {
            if (!ready) throw new Error('read before READY');
            const buffer = new AudioBuffer({length: 24000, numberOfChannels: 2, sampleRate: 48000});
            for (const [channel, hz] of [440, 960].entries()) {
              const data = buffer.getChannelData(channel);
              for (let i = 0; i < data.length; i++) data[i] = .3 * Math.sin(2 * Math.PI * hz * i / 48000);
            }
            return buffer;
          }});
        </script>""")
        self.assertTrue(self.render("--to", "0.5")["audio"])
        _, stream = self.streams()
        self.assertEqual((stream["channels"], float(stream["start_time"])), (2, 0))
        left, right = self.window_audio_samples(2)
        self.assertGreater(self.tone_amplitude(left, 0.15, 440), 8000)
        self.assertGreater(self.tone_amplitude(right, 0.15, 960), 8000)
        self.assertLess(self.tone_amplitude(left, 0.15, 960), 100)
        self.assertLess(self.tone_amplitude(right, 0.15, 440), 100)

    def test_window_audio_awaits_an_offline_graph_and_mixes_file_tracks(self):
        rate = 48000
        data = [round(5000 * math.sin(2 * math.pi * 960 * i / rate)) for i in range(rate)]
        with wave.open(str(self.work / "voice.wav"), "wb") as wav:
            wav.setparams((1, 2, rate, 0, "NONE", ""))
            wav.writeframes(struct.pack(f"<{rate}h", *data))
        self.append("""<audio src="voice.wav" data-start=".25"></audio><script>
          window.AUDIO = window.READY.then(async () => {
            await new Promise(resolve => setTimeout(resolve, 10));
            const context = new OfflineAudioContext(1, 48000, 48000);
            const oscillator = context.createOscillator();
            const gain = context.createGain();
            gain.gain.value = 0.4;
            oscillator.connect(gain).connect(context.destination);
            oscillator.start();
            return context.startRendering();
          });
        </script>""")
        self.assertTrue(self.render("--to", "0.75")["audio"])
        samples, = self.window_audio_samples()
        self.assertGreater(self.tone_amplitude(samples, 0.1, 440), 10000)
        self.assertLess(self.tone_amplitude(samples, 0.1, 960), 100)
        self.assertGreater(self.tone_amplitude(samples, 0.4, 440), 10000)
        self.assertGreater(self.tone_amplitude(samples, 0.4, 960), 4000)

    def test_window_audio_rejection_names_the_cause(self):
        self.append("<script>window.AUDIO = Promise.reject(new Error('score failed'));</script>")
        for command, args in (("render", (self.page, "out.mp4")), ("check", (self.page,))):
            with self.subTest(command=command):
                result = self.command(command, *args, "--width", "96", "--height", "64", status=1)
                self.assertEqual(result["error"]["code"], "audio_failed")
                self.assertIn("score failed", result["error"]["message"])
        self.assertFalse((self.work / "out.mp4").exists())

    def test_window_audio_rejects_values_without_buffer_state(self):
        for value in ("null", "42", "{}", "Object.create(AudioBuffer.prototype)",
                      "Promise.resolve({})", "Promise.resolve(undefined)"):
            with self.subTest(value=value):
                self.page.write_text(TIMELINE + f"<script>window.AUDIO = {value};</script>")
                result = self.render("--to", "0.125", status=1)
                self.assertEqual(result["error"]["code"], "audio_failed")
                self.assertIn("AudioBuffer", result["error"]["message"])

    def test_window_audio_trims_from_the_first_captured_frame(self):
        self.audio_buffer(48000, 2, "t < .5 ? 440 : 960")
        result = self.render("--from", "0.49", "--to", "1.25")
        self.assertEqual((result["frames"], result["duration_s"]), (18, 0.75))
        samples, = self.window_audio_samples()
        self.assertGreater(self.tone_amplitude(samples, 0.03, 960), 8000)
        self.assertLess(self.tone_amplitude(samples, 0.03, 440), 100)

    def test_window_audio_cuts_a_longer_buffer(self):
        self.audio_buffer(48000, 4, "440")
        result = self.render("--to", "0.75")
        self.assertTrue(result["audio"])
        self.assertEqual([float(s["duration"]) for s in self.streams()], [0.75, 0.75])
        samples, = self.window_audio_samples()
        self.assertGreater(self.tone_amplitude(samples, 0.6, 440), 8000)

    def test_window_audio_pads_a_shorter_buffer_and_a_later_interval(self):
        self.audio_buffer(48000, 0.5, "440")
        self.assertTrue(self.render("--to", "1")["audio"])
        samples, = self.window_audio_samples()
        self.assertGreater(self.tone_amplitude(samples, 0.3, 440), 8000)
        self.assertLess(max(map(abs, samples[36000:48000])), 20)
        self.assertTrue(self.render("--from", "0.75", "--to", "1")["audio"])
        self.assertEqual([float(s["duration"]) for s in self.streams()], [0.25, 0.25])
        samples, = self.window_audio_samples()
        self.assertLess(max(map(abs, samples)), 20)

    def test_window_audio_resamples_supported_non_output_rates(self):
        for rate in (16000, 32000.5, 44100):
            with self.subTest(rate=rate):
                self.page.write_text(TIMELINE)
                self.audio_buffer(rate, 0.75, "640")
                self.assertTrue(self.render("--to", "0.75")["audio"])
                self.assertEqual(self.streams()[1]["sample_rate"], "48000")
                samples, = self.window_audio_samples()
                self.assertGreater(self.tone_amplitude(samples, 0.4, 640), 8000)

    def test_late_image_and_canvas_after_geometry_read(self):
        self.page.write_text("""<!doctype html><style>*{margin:0} canvas,img{width:16px;height:16px}</style>
        <canvas width=16 height=16></canvas><img><script>
        window.FPS=24;window.DUR=0.25;window.READY=Promise.resolve();
        const c=document.querySelector('canvas').getContext('2d'), img=document.querySelector('img');
        window.seek=async t=>{
          document.body.style.setProperty('background-color',t<0.04?'red':'blue');
          document.body.getBoundingClientRect();
          if(t>=0.08 && t<0.12){c.fillStyle='lime';c.fillRect(0,0,16,16)}
          if(t>=0.12 && !img.hasAttribute('src')){
            img.src='data:image/svg+xml,'+encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>');await img.decode();
          }
        }</script>""")
        self.render("--oracle")

    def test_checked_input_changes_sibling_after_style_read(self):
        self.page.write_text("""<!doctype html><style>*{margin:0}input{display:none}
            div{height:64px;background:red}input:checked + div{background:blue}</style>
            <input type="checkbox"><div></div><script>window.FPS=24;window.DUR=0.25;
            window.READY=Promise.resolve();window.seek=t=>{
                document.querySelector('input').checked=t>=0.125;
                getComputedStyle(document.querySelector('div')).backgroundColor
            }</script>""")
        self.render("--oracle")
        colors = self.pixels()
        self.assertEqual(len(colors), 6)
        self.assertTrue(all(r > 230 and b < 10 for r, _, b in colors[:3]), colors)
        self.assertTrue(all(b > 230 and r < 10 for r, _, b in colors[3:]), colors)

    def test_static_frames_reuse_after_noop_set_property(self):
        self.append("""<script>window.seek=t=>{document.body.style.setProperty('background-color',t<1?'red':'blue');
                    document.body.getBoundingClientRect()}</script>""")
        proc = subprocess.run([DRIVER, "render", self.page, self.work/"out.mp4", "--width", "96", "--height", "64",
                               "--stats", "--oracle"], capture_output=True, text=True, check=True)
        self.assertIn("frames 48, reused 46, converted 2", proc.stderr)
        self.assertIn("change\tnothing 46\tcomposite 0\tpaint 1\tlayout 1", proc.stderr)
        self.assertEqual(json.loads(proc.stdout)["frames"], 48)

    def test_declarative_frames_change_until_the_effect_finishes(self):
        fixture = Path(__file__).resolve().parents[3] / "render-repros" / "animation-frame-reuse.html"
        html = fixture.read_text()
        for name in ("css", "transition", "waapi"):
            with self.subTest(effect=name):
                self.page.write_text(html.replace('<html data-effect="css">', f'<html data-effect="{name}">'))
                counts = []
                for end in (1, 2):
                    proc = subprocess.run([DRIVER, "render", self.page, self.work/"out.mp4", "--width", "96",
                                           "--height", "64", "--to", str(end), "--oracle", "--stats"],
                                          capture_output=True, text=True, timeout=45)
                    self.assertEqual(proc.returncode, 0, proc.stderr + proc.stdout)
                    counts.append(int(re.search(r"frames \d+, reused (\d+)", proc.stderr).group(1)))
                self.assertEqual(counts[0], 0)
                self.assertGreater(counts[1], 0)
                self.assertLessEqual(counts[1], 23)
                data = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work/"out.mp4", "-vf", "fps=24",
                                                "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                stride = 96 * 64 * 3
                for frame in (0, 12, 24, 47):
                    offset = frame * stride + 96 * 3 * 32
                    red = [x for x in range(96) if data[offset + 3*x] > data[offset + 3*x+2] + 60]
                    self.assertAlmostEqual(min(red), min(3 * frame, 72), delta=1)

    def test_missing_picture_preserves_previous_output(self):
        out = self.work / "out.mp4"
        out.write_bytes(b"previous")
        result = self.command("render",self.page,out,"--width","32769","--height","2",status=1)
        self.assertEqual(result["error"]["code"], "frame_missing")
        self.assertIn("frame 0", result["error"]["message"])
        self.assertEqual(out.read_bytes(), b"previous")

    def test_encoder_early_exit_preserves_output(self):
        out = self.work / "out.mp4"
        out.write_bytes(b"previous")
        ffmpeg = self.work / "ffmpeg"
        for script in ("#!/bin/sh\nexit 3\n", "#!/bin/sh\ncat >/dev/null\nexit 4\n",
                       '#!/bin/sh\nfor out do :; done\ncat >/dev/null\nprintf truncated > "$out"\n'):
            ffmpeg.write_text(script)
            ffmpeg.chmod(0o700)
            result = self.command("render", self.page, out, "--width", "96", "--height", "64", status=1,
                                  env={"PATH": str(self.work) + os.pathsep + os.environ["PATH"]})
            self.assertEqual(result["error"]["code"], "encode_failed")
            self.assertIn("frame ", result["error"]["message"])
            self.assertEqual(out.read_bytes(), b"previous")
            self.assertFalse(list(self.work.glob(".obscura-video-*")))

    def test_limited_range_color_bars_and_stream_tags(self):
        colors = ["#ffffff", "#ffff00", "#00ffff", "#00ff00", "#ff00ff", "#ff0000", "#0000ff", "#000000"]
        self.page.write_text("""<style>*{margin:0}body{display:flex}i{width:32px;height:64px}</style>""" +
                             "".join(f'<i style="background:{c}"></i>' for c in colors) +
                             "<script>window.READY=Promise.resolve();window.FPS=24;window.DUR=0.04;window.seek=()=>{}</script>")
        self.command("render", self.page, "out.mp4", "--width", "256", "--height", "64")
        stream = self.streams()[0]
        self.assertEqual([stream[k] for k in ("color_range", "color_space", "color_transfer", "color_primaries", "chroma_location")],
                         ["tv", "smpte170m", "iec61966-2-1", "bt709", "center"])
        for got, color in zip(self.pixels(8), colors, strict=True):
            want = bytes.fromhex(color[1:])
            self.assertLessEqual(max(abs(a-b) for a,b in zip(got,want)), 5)

    def packet_frames(self, path, fps=30):
        out = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                                                  "stream=time_base,duration_ts:packet=pts", "-of", "json", self.work / path]))
        stream, = out["streams"]
        base = Fraction(stream["time_base"])
        ticks = [Fraction(p["pts"]) * base * fps for p in out["packets"]]
        self.assertTrue(all(t.denominator == 1 for t in ticks), ticks)
        return sorted(int(t) for t in ticks), Fraction(stream["duration_ts"]) * base

    def test_variable_rate_omits_repeated_frames_with_bounded_holds(self):
        pictures = [0] * 5 + [1, 2] + [2] * 13 + [0, 3] + [3] * 18 + [4] * 21
        colors = ["#000000", "#ff0000", "#00ff00", "#0000ff", "#ffffff"]
        self.page.write_text(f"""<style>html,body{{margin:0;width:100%;height:100%}}</style><body><script>
            const P={pictures}, C={colors}; window.DUR=P.length/30; window.FPS=30; window.READY=Promise.resolve(true);
            window.seek=t=>document.body.style.backgroundColor=C[P[Math.round(t*30)]];</script></body>""")
        gap, expected, last = 3, [], None
        for index, picture in enumerate(pictures):
            if picture != last or index == len(pictures) - 1 or index - expected[-1] >= gap:
                expected.append(index)
                last = picture
        for mode, indices in [("variable", expected), ("constant", list(range(len(pictures))))]:
            with self.subTest(mode=mode):
                self.render("--frame-rate", mode, "--oracle")
                if mode == "variable":
                    self.assertEqual(self.streams()[0]["has_b_frames"], 0)
                frames, duration = self.packet_frames("out.mp4")
                self.assertEqual(frames, indices)
                self.assertEqual(duration, Fraction(len(pictures), 30))
                decoded = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "out.mp4", "-vf", "fps=30,scale=1:1",
                                                   "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                shown = [decoded[i:i + 3] for i in range(0, len(decoded), 3)]
                self.assertEqual(len(shown), len(pictures))
                for got, picture in zip(shown, pictures):
                    want = bytes.fromhex(colors[picture][1:])
                    self.assertLessEqual(max(abs(a - b) for a, b in zip(got, want)), 6)
                ticks = [4, 19, 20, 38, len(pictures) - 1]
                self.command("stills", "out.mp4", "--at", ",".join(f"{t / 30 + 0.01:.4f}" for t in ticks), "--out", "sheet.jpg")
                info, = self.streams("sheet.jpg")
                width, height = info["width"], info["height"]
                sheet = subprocess.check_output(["ffmpeg", "-v", "error", "-i", self.work / "sheet.jpg",
                                                 "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
                # These small frames fit at source size. Read each cell in row order.
                source, = self.streams()
                w, h = source["width"], source["height"]
                cols = width // w
                self.assertGreater(cols, 0)
                self.assertEqual((width, height), (cols * w, math.ceil(len(ticks) / cols) * h))
                centers = [((i % cols) * w + w // 2, (i // cols) * h + h // 2) for i in range(len(ticks))]
                tiles = [sheet[3 * (y * width + x):3 * (y * width + x) + 3] for x, y in centers]
                for got, tick in zip(tiles, ticks):
                    want = bytes.fromhex(colors[pictures[tick]][1:])
                    self.assertLessEqual(max(abs(a - b) for a, b in zip(got, want)), 12, (mode, tick, got))

    def test_variable_rate_keeps_odd_sizes_intervals_and_draft_quality(self):
        result = self.command("render", self.page, "out.mp4", "--width", "95", "--height", "63", "--from", "0.5",
                              "--to", "1.75", "--quality", "draft", "--frame-rate", "variable")
        self.assertEqual((result["width"], result["height"]), (48, 32))
        frames, duration = self.packet_frames("out.mp4", fps=24)
        self.assertEqual((frames[0], frames[-1]), (0, 29))
        self.assertIn(12, frames)
        self.assertEqual(duration, Fraction(30, 24))
        result = self.command("render", self.page, "out.mp4", "--width", "95", "--height", "63", "--to", "0.1", "--frame-rate", "variable")
        self.assertEqual(self.streams()[0]["pix_fmt"], "yuv444p")

    def test_odd_dimensions_preserve_extent(self):
        result = self.command("render",self.page,"out.mp4","--width","95","--height","63","--to","0.1")
        self.assertEqual((result["width"], result["height"]), (95, 63))
        self.assertEqual(self.streams()[0]["pix_fmt"], "yuv444p")

    def traced(self, body, tmp):
        saved = self.work / "saved"
        saved.mkdir()
        tools = self.work / "tools"
        tools.mkdir()
        (tools / "ffmpeg").write_text(TRACE.replace("BODY", body))
        (tools / "ffmpeg").chmod(0o700)
        log = self.work / "ffmpeg.log"
        env = {"PATH": str(tools) + os.pathsep + os.environ["PATH"], "TMPDIR": str(tmp), "LOG": str(log),
               "SAVED": str(saved), "REAL": shutil.which("ffmpeg")}
        return saved, log, env

    def assert_work_stayed_in(self, tmp, saved, log):
        lines = log.read_text().splitlines()
        self.assertIn(f"{Path(tmp).resolve()}/.obscura-video-", lines[0])
        self.assertNotIn(str(saved), lines[0])
        self.assertTrue(all(line == "saved " for line in lines[1:]), lines)
        self.assertEqual(os.listdir(tmp), [])

    def test_output_directory_receives_only_the_finished_file(self):
        tmp = self.work / "tmp"
        tmp.mkdir()
        saved, log, env = self.traced('"$REAL" "$@"\nstatus=$?\nsaved\nexit $status', tmp)
        result = self.command("render", self.page, saved / "out.mp4", "--width", "96", "--height", "64", env=env)
        self.assertEqual(result["frames"], 48)
        self.assert_work_stayed_in(tmp, saved, log)
        self.assertEqual(os.listdir(saved), ["out.mp4"])
        self.assertEqual(self.streams(saved / "out.mp4")[0]["width"], 96)

    def test_cross_device_output_is_copied_then_renamed(self):
        temp = tempfile.TemporaryDirectory(dir="/dev/shm" if os.path.isdir("/dev/shm") else None)
        self.addCleanup(temp.cleanup)
        tmp = Path(temp.name)
        if tmp.stat().st_dev == self.work.stat().st_dev:
            self.skipTest("no second file system for the temporary directory")
        saved, log, env = self.traced('"$REAL" "$@"\nstatus=$?\nsaved\nexit $status', tmp)
        result = self.command("render", self.page, saved / "out.mp4", "--width", "96", "--height", "64", env=env)
        self.assert_work_stayed_in(tmp, saved, log)
        self.assertEqual(os.listdir(saved), ["out.mp4"])
        self.assertEqual(result["out_bytes"], (saved / "out.mp4").stat().st_size)
        self.assertEqual(len(self.pixels_of(saved / "out.mp4")), 48)
        sheet = self.command("stills", saved / "out.mp4", "--out", saved / "sheet.jpg", env=env)
        self.assertEqual(sheet["out"], str(saved / "sheet.jpg"))
        self.assertEqual(sorted(os.listdir(saved)), ["out.mp4", "sheet.jpg"])
        self.assertEqual(os.listdir(tmp), [])

    def pixels_of(self, path):
        data = subprocess.check_output(["ffmpeg", "-v", "error", "-i", path, "-an", "-vf", "fps=24,scale=1:1",
                                        "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        return [data[i:i + 3] for i in range(0, len(data), 3)]

    def test_failed_render_leaves_no_files(self):
        tmp = self.work / "tmp"
        tmp.mkdir()
        saved, log, env = self.traced("cat >/dev/null\nexit 4", tmp)
        result = self.command("render", self.page, saved / "out.mp4", "--width", "96", "--height", "64", status=1, env=env)
        self.assertEqual(result["error"]["code"], "encode_failed")
        self.assert_work_stayed_in(tmp, saved, log)
        self.assertEqual(os.listdir(saved), [])

    def test_interrupted_render_leaves_no_files(self):
        for name in ("SIGTERM", "SIGINT", "SIGHUP", "SIGQUIT"):
            with self.subTest(signal=name):
                self.setUp()
                tmp = self.work / "tmp"
                tmp.mkdir()
                saved, log, env = self.traced("exec sleep 60", tmp)
                with subprocess.Popen([DRIVER, "render", self.page, saved / "out.mp4", "--width", "96", "--height", "64"],
                                      cwd=self.work, env=dict(os.environ, **env), stdout=subprocess.PIPE, text=True) as driver:
                    try:
                        deadline = time.monotonic() + 10
                        while "saved" not in (log.read_text() if log.exists() else "") and time.monotonic() < deadline:
                            time.sleep(0.01)
                    finally:
                        driver.send_signal(getattr(signal, name))
                        out, _ = driver.communicate(timeout=5)
                self.assertEqual(driver.returncode, 1)
                self.assertEqual(json.loads(out)["error"]["code"], "timeout")
                self.assert_work_stayed_in(tmp, saved, log)
                self.assertEqual(os.listdir(saved), [])

class CommandErrors(CommandTestCase):
    def test_usage_and_missing_inputs(self):
        for args in [("render","a"), ("check","a","--width","-1"), ("render","a","b","--to","nan"),
                     ("render","a","b","--quality","fast"), ("render","a","a"), ("stills","a","--at","0,inf"),
                     ("render","a","b","--from","2","--to","1")]:
            with self.subTest(args=args):
                self.assertEqual(self.command(*args,status=2)["error"]["code"],"usage")
        for args in [("render","missing","out"), ("check","missing"), ("stills","missing")]:
            self.assertEqual(self.command(*args,status=1)["error"]["code"],"page_not_found")

    def test_help_and_version_print_no_result(self):
        for args in (["render", "--help"], ["--version"]):
            with self.subTest(args=args):
                proc = subprocess.run([DRIVER, *args], capture_output=True, text=True, timeout=45)
                self.assertEqual(proc.returncode, 0, proc.stderr)
                self.assertTrue(proc.stdout.strip())
                self.assertNotIn('"ok"', proc.stdout)
        version = subprocess.run([DRIVER, "--version"], capture_output=True, text=True, timeout=45).stdout
        self.assertRegex(version, r"\Aobscura \S+\n\Z")
        proc = subprocess.run([DRIVER, "render", "--bogus"], capture_output=True, text=True, timeout=45)
        self.assertEqual((proc.returncode, proc.stderr), (2, ""))
        line, = proc.stdout.splitlines()
        result = json.loads(line)
        self.assertEqual((result["ok"], result["error"]["code"]), (False, "usage"))

    def test_external_program_errors(self):
        result = self.command("check", self.page, status=2, env={"OBSCURA_RENDER_TIMEOUT_S": "invalid"})
        self.assertEqual(result["error"]["code"], "usage")
        empty_path = {"PATH": str(self.work)}
        result = self.command("stills", self.page, status=1, env=empty_path)
        self.assertEqual(result["error"]["code"], "encode_failed")
        result = self.command("render", self.page, "out.mp4", status=1, env=empty_path)
        self.assertEqual(result["error"]["code"], "encode_failed")
        self.assertIn("frame 0", result["error"]["message"])

    def test_crashed_renderer_reaps_its_encoder(self):
        encoder = self.work / "ffmpeg"
        pidfile = self.work / "encoder.pid"
        encoder.write_text('#!/bin/sh\necho $$ > "$PIDFILE"\nkill -KILL "$PPID"\nexec sleep 10\n')
        encoder.chmod(0o700)
        env = {"PIDFILE": str(pidfile), "PATH": str(self.work) + os.pathsep + os.environ["PATH"]}
        result = self.command("render", self.page, "out.mp4", "--width", "96", "--height", "64", status=1, env=env)
        self.assertEqual(result["error"]["code"], "engine_failed")
        self.assertIn("signal 9", result["error"]["message"])
        with self.assertRaises(ProcessLookupError):
            os.kill(int(pidfile.read_text()), 0)
        self.assertFalse((self.work / "out.mp4").exists())

    def test_sigterm_reaps_the_renderer_and_encoder(self):
        encoder = self.work / "ffmpeg"
        pidfile = self.work / "children"
        encoder.write_text('#!/bin/sh\nprintf "%s %s\\n" "$PPID" "$$" > "$PIDFILE"\nexec sleep 60\n')
        encoder.chmod(0o700)
        env = dict(os.environ, PIDFILE=str(pidfile), PATH=str(self.work) + os.pathsep + os.environ["PATH"])
        with subprocess.Popen([DRIVER, "render", self.page, "out.mp4", "--width", "96", "--height", "64"],
                              cwd=self.work, env=env, stdout=subprocess.PIPE, text=True) as driver:
            try:
                deadline = time.monotonic() + 10
                while not pidfile.exists() and driver.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.01)
                self.assertTrue(pidfile.exists())
            finally:
                driver.terminate()
                out, _ = driver.communicate(timeout=5)
        self.assertEqual(driver.returncode, 1)
        self.assertEqual(json.loads(out)["error"]["code"], "timeout")
        for pid in pidfile.read_text().split():
            with self.assertRaises(ProcessLookupError):
                os.kill(int(pid), 0)
        self.assertFalse((self.work / "out.mp4").exists())
        self.assertFalse(list(self.work.glob(".obscura-video-*")))

    def test_static_findings_survive_ready_failure(self):
        (self.work/"style.css").write_text("p{transition:all 1s}\n@keyframes wave{}")
        (self.work/"scene.js").write_text("setTimeout(f,9);\nlet t=performance.now();\nlet v=Math.random()")
        self.append('<video src="https://example.invalid/test"></video><script>window.READY=Promise.reject(Error("failed"))</script>')
        result = self.command("check",self.page,status=1)
        self.assertEqual(result["error"]["code"],"not_ready")
        findings = {f["code"]: f for f in result["findings"]}
        self.assertEqual(set(findings), {"css_transition","css_animation","timer","wall_clock","unseeded_random","network_url","video_element"})
        self.assertEqual(findings["unseeded_random"]["line"], 3)

    def test_timeout_reaps_a_blocked_encoder(self):
        ffmpeg = self.work/"ffmpeg"
        pidfile = self.work/"encoder.pid"
        ffmpeg.write_text('#!/bin/sh\necho $$ > "$PIDFILE"\nexec sleep 60\n')
        ffmpeg.chmod(0o700)
        result = self.command("render", self.page,"out.mp4","--width","96","--height","64",status=1,
                              env={"PATH": str(self.work)+os.pathsep+os.environ["PATH"],"PIDFILE":str(pidfile),
                                   "OBSCURA_RENDER_TIMEOUT_S":"1"})
        self.assertEqual(result["error"]["code"],"timeout")
        self.assertFalse(Path("/proc",pidfile.read_text().strip()).exists())
        self.assertFalse((self.work/"out.mp4").exists())
        self.assertFalse(list(self.work.glob(".obscura-video-*")))

class TextLayoutCheck(CommandTestCase):
    STYLE = """<!doctype html><meta charset=utf-8><style>html,body{margin:0;width:1280px;height:720px;overflow:hidden;background:#fff}
        div,svg{position:absolute}div{font:30px/40px sans-serif;white-space:nowrap}</style>"""

    def warnings(self, body, script):
        self.page.write_text(f"{self.STYLE}{body}<script>window.FPS=10;window.READY=Promise.resolve();{script}</script>")
        result = self.command("check", self.page, "--width", "1280", "--height", "720")
        self.assertEqual({w["code"] for w in result["warnings"]} - {"text_layout"}, set())
        return result["warnings"]

    def test_problems_name_the_text_the_place_and_the_time(self):
        found = self.warnings("""
            <div id=title style="left:1200px;top:20px">Cut by the frame</div>
            <div id=clip style="left:40px;top:80px;width:60px;height:40px;overflow:hidden">Cut by its box</div>
            <div id=under style="left:40px;top:160px">Under the caption</div>
            <div id=caption style="left:0;top:182px;width:600px;height:60px;background:#222"></div>
            <div id=one style="left:40px;top:300px">First label</div><div id=two style="left:80px;top:310px">Second label</div>
            <div id=card style="left:700px;top:80px;width:100px;height:60px;border:3px solid #333"><div id=wide style="left:10px;top:8px">Wider than its card</div></div>
            <svg style="left:700px;top:300px" width=400 height=100><rect id=pill x=140 y=20 width=120 height=50 rx=25 fill=#dfd stroke=#080 />
            <text id=svg x=200 y=55 text-anchor=middle font-size=30>Open source</text></svg>
            <div id=late style="left:40px;top:400px;width:60px;border:3px solid #333">Shown in the last seconds</div>
            <div id=note style="left:700px;top:600px;font-size:12px">Fine print</div>""",
            "window.DUR=6;window.seek=t=>{late.style.visibility=t<3?'hidden':'visible'};")
        messages = [w["message"] for w in found]
        for expected in [
            r'"Cut by the frame" \(div#title\) is cut by the right edge \(\d+ px\) of the frame\. Seen from 0\.0 s to 5\.9 s\.',
            r'"Cut by its box" \(div#clip\) is cut by the right edge \(\d+ px\) of div#clip, which hides its overflow\.',
            r'"Under the caption" \(div#under\) is partly hidden: div#caption is painted over \d+ by \d+ px of it\.',
            r'"Second label" \(div#two\) overlaps "First label" by \d+ px\.',
            r'"Wider than its card" \(div#wide\) goes past the right edge \(\d+ px\) of its box, div#card\.',
            r'"Open source" \(text#svg\) goes past the left edge \(\d+ px\) and the right edge \(\d+ px\) of its box, rect#pill\.',
            r'Text smaller than 19 px is hard to read in a video: "Fine print" \(div#note, 12 px\)\.',
        ]:
            with self.subTest(expected=expected):
                self.assertEqual(len([m for m in messages if re.match(expected, m)]), 1, messages)
        late = [w for w in found if "div#late" in w["message"]]
        self.assertEqual(len(late), 1, messages)
        self.assertAlmostEqual(late[0]["time"], 3.2, delta=.3)
        self.assertEqual(len(found), 8, messages)
        self.assertRegex(messages[0], "is cut by")
        self.assertIn("hard to read", messages[-1])

    def test_motion_copies_and_hidden_text_give_no_warning(self):
        found = self.warnings("""
            <div id=old style="left:40px;top:20px">Old heading of a scene</div><div id=new style="left:40px;top:20px">New title that replaces it</div>
            <div id=enter style="top:80px">Slides in from the left edge</div>
            <div style="left:40px;top:140px;filter:blur(6px)">Glow copy</div><div style="left:40px;top:140px">Glow copy</div>
            <div id=words style="left:40px;top:200px"></div>
            <div style="left:40px;top:260px;color:#aaa">Typed command</div><div id=typed style="left:40px;top:260px"></div>
            <div id=ticker style="top:320px">A ticker that crosses the whole frame and leaves it on the left</div>
            <div style="left:700px;top:280px;width:560px;height:90px;background:#fff;z-index:2"><div style="left:0;top:20px">Front card</div></div>
            <div style="left:710px;top:290px">Behind the front card</div>
            <div style="left:700px;top:40px;width:400px;height:90px;border:3px solid #333;background:#eef"><div style="left:20px;top:20px">In the card</div>
            <div style="right:-20px;top:-24px;background:#c00;color:#fff;border-radius:20px;padding:0 14px">New</div></div>
            <svg style="left:700px;top:420px" width=400 height=100><rect x=5 y=5 width=380 height=80 rx=10 fill=#dfd stroke=#080 stroke-width=3 />
            <text x=195 y=55 text-anchor=middle font-size=30>SVG label</text></svg>
            <div id=next style="left:0;top:0;width:1280px;height:720px;background:#fff;z-index:3"><div style="left:60px;top:30px">Next scene</div></div>""",
            """window.DUR=6;const text='Each spoken word has a span'.split(' ');window.seek=t=>{
            const p=Math.min(1,Math.max(0,(t-2.8)/.5));old.style.opacity=1-p;document.getElementById('new').style.opacity=p;
            enter.style.left=Math.min(40,t*400-500)+'px';ticker.style.left=1200-t*350+'px';
            words.innerHTML=text.map((w,i)=>`<span style="background:${i===Math.floor(t)?'#ff0':'none'}">${w}</span>`).join(' ');
            typed.textContent='Typed command'.slice(0,Math.round(t*4));next.style.display=t<4.5?'none':'block'};""")
        self.assertEqual(found, [])
        detailed = self.command("check", self.page, "--all-frames", "--width", "1280", "--height", "720")
        self.assertEqual(detailed["text_check"]["frames"], 60)
        self.assertEqual(detailed["warnings"], [])

    def frame_warnings(self, body, seek):
        self.page.write_text(f"""{self.STYLE}{body}<script>
            window.FPS=8;window.DUR=2;window.READY=Promise.resolve();
            window.seek=t=>{{const frame=Math.round(t*window.FPS);{seek}}};
            </script>""")
        result = self.command("check", self.page, "--all-frames", "--width", "1280", "--height", "720")
        self.assertEqual(result["text_check"]["frames"], 16, result)
        return [warning for warning in result["warnings"] if warning["code"] == "text_layout"]

    def test_all_frames_finds_short_problems_and_groups_consecutive_frames(self):
        found = self.frame_warnings("""
            <div id=caption style="left:40px;top:160px">Under the overlay</div>
            <div id=overlay style="left:0;top:182px;width:600px;height:60px;background:#222"></div>
            <div id=title style="top:20px">Cut by the frame</div>
            <div id=label style="top:300px">Jumping label</div>""", """
            overlay.style.display=frame===1?'block':'none';
            title.style.left=(frame===4 || frame===5 || frame===9 ? 1200 : 40)+'px';
            label.style.left=(frame===13 ? 520 : frame>=7 ? 220 : 40)+'px';
            """)
        for rule, element, spans in [
            ("cover", "div#caption", [(1, 1)]),
            ("frame", "div#title", [(4, 5), (9, 9)]),
            ("jump", "div#label", [(7, 7), (13, 13)]),
        ]:
            with self.subTest(rule=rule, element=element):
                self.assertCountEqual(
                    [(w["frame"], w["last_frame"], w["time"])
                     for w in found if w.get("rule") == rule and w.get("element") == element],
                    [(first, last, first / 8) for first, last in spans],
                    found,
                )

    def test_all_frames_measures_text_through_the_last_frame_of_a_minute(self):
        self.page.write_text(self.STYLE + """<div id=caption>Last stop</div><script>
            window.FPS=30;window.DUR=60;window.READY=document.fonts.ready;
            window.seek=t=>caption.style.left=Math.round(t*30)===1799?'1250px':'40px';
            </script>""")
        result = self.command("check", self.page, "--all-frames", "--width", "1280", "--height", "720")
        self.assertEqual(result["text_check"]["frames"], 1800, result)
        self.assertEqual([(w["rule"], w["frame"]) for w in result["warnings"]], [("frame", 1799)])

    def test_all_frames_accepts_movement_and_text_replacement(self):
        found = self.frame_warnings("""
            <div id=label style="top:20px">Moving label</div>
            <div id=heading style="top:100px"></div>""", """
            label.style.left=(40+frame*20)+'px';
            heading.textContent=frame===5?'Another heading':frame<9?'First scene':'Second scene';
            heading.style.left=(frame===5 || frame>=9 ? 600 : 40)+'px';
            """)
        self.assertEqual(found, [])


class NetworkCheck(CommandTestCase):
    def check(self, status):
        return self.command("check", self.page, "--width", "640", "--height", "360", status=status)

    def test_strings_that_name_no_fetch_pass(self):
        (self.work / "lib.js").write_text('const XLINK = "http://www.w3.org/1999/xlink";\n'
                                          'const group = () => document.createElementNS("http://www.w3.org/2000/svg", "g");\n')
        (self.work / "unlinked.css").write_text(".z{background:url(https://example.org/unlinked.png)}")
        (self.work / "unlinked.js").write_text('fetch("https://example.org/unlinked.json")')
        self.append("""<a href="https://example.org/page">link</a>
            <form action="https://example.org/submit"></form>
            <!-- <img src="https://example.org/comment.png"> -->
            <p hidden>Read https://example.org/text</p>
            <template><img src="https://example.org/inert.png"></template>
            <link rel="canonical" href="https://example.org/canonical">
            <style>/* url(https://example.org/comment.png) */ .q{content:"https://example.org/string"}</style>
            <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="8" height="8">
              <a href="https://example.org/svg-link"><rect width="4" height="4"/></a></svg>
            <script src="lib.js"></script>
            <script>
            const NS = "http://www.w3.org/2000/svg";
            const svg = document.createElementNS(NS, "svg");
            svg.setAttribute("width", "8");
            svg.append(document.createElementNS(NS, "rect"));
            document.body.append(svg);
            const picture = new Image();
            picture.src = "data:image/svg+xml," + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>');
            const docs = "https://example.org/docs";
            </script>""")
        result = self.check(0)
        self.assertEqual(result["findings"], [])

    def test_each_fetching_reference_is_reported_with_its_line(self):
        cases = [
            ('<script src="https://cdn.example.org/lib.js"></script>', "https://cdn.example.org/lib.js"),
            ('<img src="//cdn.example.org/a.png" width="1" height="1">', "//cdn.example.org/a.png"),
            ('<img srcset="local.png 1x, https://cdn.example.org/b.png 2x">', "https://cdn.example.org/b.png"),
            ('<link rel="stylesheet" href="https://cdn.example.org/s.css">', "https://cdn.example.org/s.css"),
            ('<link rel="preload" as="font" href="https://cdn.example.org/f.woff2">', "https://cdn.example.org/f.woff2"),
            ('<iframe src="https://example.org/frame" width="8" height="8"></iframe>', "https://example.org/frame"),
            ('<picture><source srcset="https://cdn.example.org/c.webp"><img src="local.png"></picture>', "https://cdn.example.org/c.webp"),
            ('<audio src="https://cdn.example.org/t.mp3"></audio>', "https://cdn.example.org/t.mp3"),
            ('<embed src="https://cdn.example.org/e.svg" width="8" height="8">', "https://cdn.example.org/e.svg"),
            ('<object data="https://cdn.example.org/o.svg" width="8" height="8"></object>', "https://cdn.example.org/o.svg"),
            ('<input type="image" src="https://cdn.example.org/button.png">', "https://cdn.example.org/button.png"),
            ('<table background="https://cdn.example.org/t.png"></table>', "https://cdn.example.org/t.png"),
            ('<svg width="8" height="8"><use href="https://cdn.example.org/sprite.svg#icon"/></svg>', "https://cdn.example.org/sprite.svg"),
            ('<svg xmlns:xlink="http://www.w3.org/1999/xlink" width="8" height="8">'
             '<image xlink:href="https://cdn.example.org/i.png"/></svg>', "https://cdn.example.org/i.png"),
            ('<div style="background:url(https://cdn.example.org/d.png)"></div>', "https://cdn.example.org/d.png"),
            ('<style>\nbody{color:red}\n.a{background:url("https://cdn.example.org/u.png")}\n</style>', "https://cdn.example.org/u.png"),
            ('<style>@import "https://cdn.example.org/i.css";</style>', "https://cdn.example.org/i.css"),
            ('<style>\n@font-face{font-family:X;\nsrc:url(https://cdn.example.org/x.woff2)}\n</style>', "https://cdn.example.org/x.woff2"),
            ('<style>.b{background-image:image-set("https://cdn.example.org/h.png" 1x)}</style>', "https://cdn.example.org/h.png"),
            ('<base href="https://cdn.example.org/assets/">\n<img src="a.png">', "https://cdn.example.org/assets/a.png"),
        ]
        for snippet, url in cases:
            with self.subTest(snippet=snippet):
                self.page.write_text(TIMELINE)
                self.append(snippet)
                text = self.page.read_text()
                anchor = '<img src="a.png"' if "<base" in snippet else url.split("#")[0].removeprefix("https:")
                result = self.check(1)
                reference, *requests = result["findings"]
                self.assertEqual(reference, {"code": "network_url", "message": f"index.html loads {url}.",
                                             "line": text[:text.index(anchor)].count("\n") + 1})
                for request in requests:
                    self.assertEqual(request["code"], "network_url")
                    self.assertRegex(request["message"], r"^The page requested (https?|wss?|ftp)://")

    def test_linked_style_sheets_are_followed(self):
        (self.work / "local.css").write_text('@import "more.css";\np{color:red}\n')
        (self.work / "more.css").write_text("\n\n.x{background:url(https://cdn.example.org/m.png)}\n")
        self.append('<link rel="stylesheet" href="local.css">')
        result = self.check(1)
        self.assertEqual(result["findings"], [{"code": "network_url", "message": "more.css loads https://cdn.example.org/m.png.",
                                               "line": 3}])

    def test_requests_during_load_and_seek_name_their_url(self):
        self.append("""<script>
            const at = path => ['ht', 'tps://example.org/', path].join('');
            fetch(at('load')).catch(() => {});
            const timeline = window.seek;
            window.seek = t => { if (t > 0) fetch(at('seek')).catch(() => {}); return timeline(t); };
        </script>""")
        result = self.check(1)
        self.assertEqual(sorted(f["message"] for f in result["findings"]),
                         ["The page requested https://example.org/load.", "The page requested https://example.org/seek."])
        self.assertEqual({f["code"] for f in result["findings"]}, {"network_url"})

if __name__ == "__main__":
    unittest.main()
