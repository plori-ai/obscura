import os
import subprocess
import tempfile
import time
from pathlib import Path

root = Path(__file__).resolve().parents[2]
binary = Path(os.environ.get("OBSCURA_BIN", root / "target/release/obscura")).resolve()
page = root / "render-repros/video-webgl.html"


def check(affinity, expected, override=None):
    env = os.environ.copy()
    env.pop("OBSCURA_WEBGL_THREADS", None)
    if override:
        env["OBSCURA_WEBGL_THREADS"] = str(override)
    observed = 0
    with tempfile.TemporaryDirectory() as work:
        with subprocess.Popen([binary, "render", page, Path(work) / "out.mp4", "--width", "320", "--height", "180"],
                              env=env, preexec_fn=lambda: os.sched_setaffinity(0, affinity)) as process:
            while process.poll() is None:
                try:
                    for path in Path(f"/proc/{process.pid}/task").glob("*/children"):
                        for child in path.read_text().split():
                            workers = [p for p in Path(f"/proc/{child}/task").glob("*/comm")
                                       if p.read_text().startswith("Thread<")]
                            observed = max(observed, len(workers))
                except (FileNotFoundError, ProcessLookupError):
                    pass
                time.sleep(.01)
            assert process.returncode == 0
    print(affinity, override, observed, flush=True)
    assert observed == expected, (observed, expected)


cpus = sorted(os.sched_getaffinity(0))
check(cpus[:2], 2)
check(cpus[:8], 8)
check(cpus[:8], 3, 3)
