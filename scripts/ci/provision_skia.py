import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from urllib.request import urlopen


REVISION = "3b6062db18ae32ce20a6fe09274a114968fa0ca4"
SOURCE_SHA256 = "a36731c643bc3e081e9f6bfcbcd2ce6daea4bfe9545ae2c3727bc5e7fafb1ba5"
GN_ARGS = " ".join([
    "skia_use_wuffs=false",
    "skia_use_piex=false",
    "skia_use_expat=false",
    "skia_use_libpng_decode=false",
    "skia_use_libpng_encode=false",
    "skia_use_no_png_encode=true",
])
LINUX_GN_ARGS = " ".join([
    "skia_use_fontconfig=false",
    "skia_enable_fontmgr_custom_directory=false",
    "skia_use_freetype_svg=false",
    "skia_use_freetype_zlib=false",
])

WINDOWS_KEPT = {
    "skia_use_wuffs=false",
    "skia_use_expat=false",
    "skia_use_libpng_decode=false",
}


def provision(cache):
    cache.mkdir(parents=True, exist_ok=True)
    source = cache / f"skia-{REVISION}"
    if not source.is_dir():
        with tempfile.TemporaryDirectory(dir=cache) as folder:
            staging = Path(folder)
            archive = staging / "source.tar.gz"
            url = f"https://codeload.github.com/rust-skia/skia/tar.gz/{REVISION}"
            with urlopen(url, timeout=120) as response, archive.open("wb") as output:
                shutil.copyfileobj(response, output)
            if hashlib.sha256(archive.read_bytes()).hexdigest() != SOURCE_SHA256:
                raise RuntimeError("unexpected Skia source digest")
            subprocess.run(["tar", "-xf", str(archive), "-C", str(staging)], check=True)
            tree = staging / source.name
            subprocess.run([sys.executable, "tools/git-sync-deps"], cwd=tree,
                           env={**os.environ, "GIT_SYNC_DEPS_SKIP_EMSDK": "1"},
                           stdout=sys.stderr, check=True)
            tree.rename(source)

    gn = source / "bin" / ("gn.exe" if os.name == "nt" else "gn")
    ninja = shutil.which("ninja")
    if not gn.is_file() or not ninja:
        raise RuntimeError("Skia requires the pinned GN and a Ninja installation")
    args = GN_ARGS
    if sys.platform.startswith("linux"):
        args = f"{args} {LINUX_GN_ARGS}"
    elif os.name == "nt":
        # The MSVC linker resolves every symbol the bindings reference, used or
        # not, so Windows keeps the PNG, GIF and SVG canvas support they name.
        args = " ".join(arg for arg in GN_ARGS.split() if arg not in WINDOWS_KEPT)
    return {
        "SKIA_SOURCE_DIR": str(source),
        "SKIA_GN_COMMAND": str(gn),
        "SKIA_NINJA_COMMAND": ninja,
        "SKIA_GN_ARGS": args,
    }


if __name__ == "__main__":
    if len(sys.argv) < 2 or (len(sys.argv) > 2 and sys.argv[2] != "--"):
        sys.exit("usage: provision_skia.py CACHE_DIRECTORY [-- COMMAND ...]")
    settings = provision(Path(sys.argv[1]).resolve())
    if len(sys.argv) > 3:
        sys.exit(subprocess.call(sys.argv[3:], env={**os.environ, **settings}))
    for key, value in settings.items():
        print(f"{key}={value}")
