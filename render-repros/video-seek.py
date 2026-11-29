#!/usr/bin/env python3
import argparse
import base64
import io
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image
import websocket


class Client:
    def __init__(self, socket):
        self.socket = socket
        self.session = None
        self.serial = 0

    def call(self, method, **params):
        self.serial += 1
        request = dict(id=self.serial, method=method, params=params)
        if self.session:
            request["sessionId"] = self.session
        self.socket.send(json.dumps(request))
        while True:
            reply = json.loads(self.socket.recv())
            if reply.get("id") == self.serial:
                if "error" in reply:
                    raise RuntimeError(f"{method}: {reply['error']}")
                return reply["result"]

    def evaluate(self, expression):
        reply = self.call("Runtime.evaluate", expression=expression, awaitPromise=True, returnByValue=True)
        if "exceptionDetails" in reply:
            raise RuntimeError(reply["exceptionDetails"])
        return reply["result"].get("value")


def compare(args, client, font_args):
    url = args.page.resolve().as_uri()
    target = client.call("Target.createTarget", url="about:blank")["targetId"]
    client.session = client.call("Target.attachToTarget", targetId=target, flatten=True)["sessionId"]
    client.call("Emulation.setDeviceMetricsOverride", width=args.width, height=args.height,
                deviceScaleFactor=1, mobile=False)
    nav = client.call("Page.navigate", url=url)
    if nav.get("errorText"):
        raise RuntimeError(nav)
    fps, duration = client.evaluate("(async()=>{await window.READY;return [FPS,DUR]})()")
    count = math.ceil(duration * fps)
    samples = min(args.samples, count)
    indices = [round(i * (count - 1) / max(samples - 1, 1)) for i in range(samples)]
    cmd = [args.binary, "video-frames", str(args.page), "--width", str(args.width),
           "--height", str(args.height), "--frames", ",".join(map(str, indices)), *font_args]
    with subprocess.Popen(cmd, stdout=subprocess.PIPE) as raw:
        try:
            for index in indices:
                client.evaluate(f"(async()=>{{await window.seek({index}/{fps})}})()")
                data = client.call("Page.captureScreenshot", format="png")["data"]
                with Image.open(io.BytesIO(base64.b64decode(data, validate=True))) as image:
                    assert image.size == (args.width, args.height)
                    reference = image.convert("RGBA").convert("RGBa").tobytes()
                frame = raw.stdout.read(args.width * args.height * 4)
                if len(frame) != len(reference):
                    raise RuntimeError(f"frame {index}: expected {len(reference)} bytes, got {len(frame)}")
                if frame != reference:
                    offset = next(i for i, (a, b) in enumerate(zip(frame, reference)) if a != b)
                    raise RuntimeError(f"frame {index}, pixel {offset // 4}, channel {offset % 4}: "
                                       f"session {frame[offset]}, CDP {reference[offset]}")
            if raw.stdout.read(1) or raw.wait(timeout=10):
                raise RuntimeError("unexpected output or exit status from video-frames")
        finally:
            if raw.poll() is None:
                raw.kill()
    print(f"{samples}/{samples} frames pixel-identical at {args.width}x{args.height}; indices {indices}")


def main():
    parser = argparse.ArgumentParser(description="Compare in-process frames with decoded CDP screenshots.")
    parser.add_argument("page", type=Path, nargs="?", default=Path(__file__).with_suffix(".html"))
    parser.add_argument("--binary", default=os.environ.get("OBSCURA_BIN", "obscura"))
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--width", type=int, default=160)
    parser.add_argument("--height", type=int, default=90)
    parser.add_argument("--font-dir", action="append", default=[])
    args = parser.parse_args()
    if min(args.width, args.height, args.samples) < 1:
        parser.error("dimensions and sample count must be positive")
    fonts = [arg for path in args.font_dir for arg in ("--font-dir", path)]
    with tempfile.TemporaryDirectory() as tmp:
        ready = Path(tmp, "ready.json")
        cmd = [args.binary, "serve", "--allow-file-access", "--port", "0", "--ready-file", str(ready), *fonts]
        with subprocess.Popen(cmd, stdout=subprocess.DEVNULL) as server:
            try:
                deadline = time.monotonic() + 15
                while not ready.exists():
                    if server.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError("CDP server failed to start")
                    time.sleep(0.02)
                endpoint = json.loads(ready.read_text())
                url = f"ws://127.0.0.1:{endpoint['port']}{endpoint['websocket_path']}"
                sock = websocket.create_connection(url, timeout=35, suppress_origin=True)
                try:
                    compare(args, Client(sock), fonts)
                finally:
                    sock.close(timeout=0.1)
            finally:
                server.terminate()
                try:
                    server.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    server.kill()


if __name__ == "__main__":
    main()
