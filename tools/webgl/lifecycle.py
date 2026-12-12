import os
import re
import subprocess
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[2]
binary = Path(os.environ.get("OBSCURA_BIN", root / "target/release/obscura")).resolve()
page = root / "render-repros/webgl/lifecycle.html"
with tempfile.TemporaryDirectory() as tmp:
    movie = Path(tmp) / "scene.mp4"
    samples = {}
    with subprocess.Popen([binary, "render", page, movie, "--width", "128", "--height", "128", "--oracle"],
                          text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT) as run:
        for line in run.stdout:
            frame = re.match(r"frame (\d+) rgba-sha256", line)
            if not frame:
                if "paint damage" not in line:
                    print(line.rstrip())
                continue
            index = int(frame[1]) + 1
            if index == 1 or index % 50 == 0:
                child, = [pid for path in Path(f"/proc/{run.pid}/task").glob("*/children")
                          for pid in path.read_text().split()]
                status = Path(f"/proc/{child}/status").read_text()
                samples[index] = int(re.search(r"VmRSS:\s+(\d+)", status)[1])
                print(index, samples[index], "KiB", flush=True)
        assert run.wait() == 0
    assert index == 600 and len(samples) == 13
    assert max(samples.values()) < 512 * 1024
    assert max(samples[n] for n in samples if n > 100) - samples[100] < 64 * 1024
