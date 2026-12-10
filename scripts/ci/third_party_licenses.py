#!/usr/bin/env python3
"""Write THIRD-PARTY-LICENSES for a release archive and stage the notice files.

The Rust dependency licences come from `cargo about generate --format json`
(configuration in scripts/ci/about.toml). Fonts, data tables and the native
libraries that some crates build from source are added from files in this
repository and in the crate sources, because crate metadata does not describe
them.

    cargo about generate --fail --format json -c scripts/ci/about.toml --all-features \
        --locked --target x86_64-unknown-linux-gnu \
        -m crates/obscura-cli/Cargo.toml -o about.json
    python3 scripts/ci/third_party_licenses.py --about-json about.json \
        --stage dist/default dist/stealth

--stage writes LICENSE, NOTICE and THIRD-PARTY-LICENSES into each directory.
--output writes only THIRD-PARTY-LICENSES to the given path.
"""
import argparse
import json
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ASSETS = Path("crates/obscura-render/assets")
V8_LICENCES = Path("licenses/v8")
SKIA_LICENCES = Path("licenses/skia")
SKIA_FILES = ("Skia", "SkCMS", "FreeType", "libpng", "zlib")

# Material compiled into the renderer that is not a Rust crate. Each entry is a
# title and the repository files whose text is reproduced.
EMBEDDED = [
    ("Liberation Sans, Serif and Mono fonts, version 2.1.5",
     [ASSETS / "LICENSE-LIBERATION.txt", ASSETS / "AUTHORS-LIBERATION.txt"]),
    ("DejaVu Sans fonts, version 2.37", [ASSETS / "LICENSE-DEJAVU.txt"]),
    ("Noto Color Emoji font, version 2.051", [ASSETS / "LICENSE-NOTO-COLOR-EMOJI.txt"]),
    ("Locale quotation delimiters from ICU and Unicode CLDR", [ASSETS / "LICENSE-UNICODE-DELIMITERS.txt"]),
    ("Predefined counter styles from CSS Counter Styles Level 3", [ASSETS / "LICENSE-W3C-COUNTER-STYLES.txt"]),
]

# C and C++ code that a crate builds from its own source tree. Paths are
# relative to the crate root; a missing file stops the build of the notice.
NATIVE = {
    "btls-sys": ("BoringSSL, built by btls-sys", ["deps/boringssl/LICENSE"]),
    "ring": ("BoringSSL-derived and fiat-crypto code in ring",
             ["LICENSE-BoringSSL", "LICENSE-other-bits", "third_party/fiat/LICENSE"]),
    "zstd-sys": ("Zstandard, built by zstd-sys", ["zstd/LICENSE"]),
}

RULE = "=" * 78


class NoticeError(Exception):
    pass


def text(path):
    return path.read_text(encoding="utf-8").rstrip() + "\n"


def section(out, title):
    out += ["", RULE, title, RULE]


def entry(out, title, body):
    out += ["", "-" * 78, title, "-" * 78, "", body.rstrip()]


def v8_version(root):
    readme = (root / V8_LICENCES / "README.md").read_text(encoding="utf-8")
    match = re.search(r"`v8` crate version: (\S+)", readme)
    if not match:
        raise NoticeError(f"{V8_LICENCES}/README.md does not state the v8 crate version")
    return match.group(1)


def render(about, root=ROOT):
    root = Path(root)
    workspace = (root / "crates").resolve()
    crates = {}
    for item in about["crates"]:
        package = item["package"]
        manifest = Path(package["manifest_path"]).resolve()
        crates.setdefault(package["name"], []).append((package["version"], manifest.parent))

    out = [
        "THIRD-PARTY LICENSES",
        "",
        "This file reproduces the copyright notices and licence texts of the",
        "third-party material compiled into the Obscura executables it is",
        "distributed with. Obscura itself is licensed under the Apache License,",
        "Version 2.0 (LICENSE); NOTICE names the project.",
        "",
        "1. Fonts and data compiled into the renderer",
        "2. Native libraries built from source by Rust crates",
        "3. Rust crates",
    ]

    section(out, "1. Fonts and data compiled into the renderer")
    for title, files in EMBEDDED:
        entry(out, title, "\n".join(text(root / f) for f in files))

    section(out, "2. Native libraries built from source by Rust crates")
    if "skia-bindings" in crates:
        for name in SKIA_FILES:
            licence = root / SKIA_LICENCES / f"{name}.txt"
            entry(out, f"{name} (built by skia-bindings)", text(licence))
    if "v8" in crates:
        recorded = v8_version(root)
        versions = sorted({version for version, _ in crates["v8"]})
        if versions != [recorded]:
            raise NoticeError(
                f"the dependency graph has v8 {', '.join(versions)} but {V8_LICENCES} "
                f"records {recorded}; refresh the licence files as its README describes")
        for directory in sorted((root / V8_LICENCES).iterdir(), key=lambda p: (p.name != "v8", p.name)):
            if not directory.is_dir():
                continue
            for licence in sorted(p for p in directory.iterdir() if p.is_file()):
                entry(out, f"{directory.name} (built by the v8 crate {recorded}): {licence.name}", text(licence))
    for name in sorted(NATIVE):
        if name not in crates:
            continue
        title, files = NATIVE[name]
        for version, crate_root in sorted(crates[name]):
            for relative in files:
                path = crate_root / relative
                if not path.is_file():
                    raise NoticeError(f"{name} {version} has no {relative}")
                entry(out, f"{title} {version}: {relative}", text(path))

    section(out, "3. Rust crates")
    external = {
        (item["package"]["name"], item["package"]["version"])
        for item in about["crates"]
        if not Path(item["package"]["manifest_path"]).resolve().is_relative_to(workspace)
    }
    covered = {(use["crate"]["name"], use["crate"]["version"])
               for licence in about["licenses"] for use in licence["used_by"]}
    missing = sorted(external - covered)
    if missing:
        names = ", ".join(f"{name} {version}" for name, version in missing)
        raise NoticeError(f"no licence text for: {names}")
    for licence in about["licenses"]:
        users = sorted({
            (use["crate"]["name"], use["crate"]["version"])
            for use in licence["used_by"]
            if not Path(use["crate"]["manifest_path"]).resolve().is_relative_to(workspace)
        })
        if not users:
            continue
        names = ", ".join(f"{name} {version}" for name, version in users)
        entry(out, f"{licence['name']} ({licence['id']})", f"Used by: {names}\n\n{licence['text']}")
    return "\n".join(out) + "\n"


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--about-json", required=True, type=Path)
    target = parser.add_mutually_exclusive_group(required=True)
    target.add_argument("--output", type=Path)
    target.add_argument("--stage", nargs="+", type=Path)
    args = parser.parse_args(argv)
    try:
        notices = render(json.loads(args.about_json.read_text(encoding="utf-8")))
    except NoticeError as error:
        print(f"third_party_licenses: {error}", file=sys.stderr)
        return 1
    if args.output:
        args.output.write_text(notices, encoding="utf-8")
    for directory in args.stage or []:
        if not directory.is_dir():
            print(f"third_party_licenses: {directory} is not a directory", file=sys.stderr)
            return 1
        shutil.copyfile(ROOT / "LICENSE", directory / "LICENSE")
        shutil.copyfile(ROOT / "NOTICE", directory / "NOTICE")
        (directory / "THIRD-PARTY-LICENSES").write_text(notices, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
