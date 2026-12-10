import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

import third_party_licenses as notices

ROOT = Path(__file__).resolve().parents[2]


def crate(name, version, directory, licence="MIT"):
    return {"name": name, "version": version, "manifest_path": str(Path(directory) / "Cargo.toml"),
            "license": licence}


class RenderTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name) / "repo"
        for _, files in notices.EMBEDDED:
            for path in files:
                (self.root / path).parent.mkdir(parents=True, exist_ok=True)
                (self.root / path).write_text(f"text of {path.name}\n")
        v8 = self.root / notices.V8_LICENCES
        (v8 / "v8").mkdir(parents=True)
        (v8 / "README.md").write_text("- `v8` crate version: 1.2.3\n")
        (v8 / "v8" / "LICENSE").write_text("V8 licence text\n")
        (v8 / "icu").mkdir()
        (v8 / "icu" / "LICENSE").write_text("ICU licence text\n")
        self.registry = Path(self.directory.name) / "registry"
        boring = self.registry / "btls-sys-0.5.6" / "deps" / "boringssl"
        boring.mkdir(parents=True)
        (boring / "LICENSE").write_text("BoringSSL licence text\n")
        self.packages = [
            crate("v8", "1.2.3", self.registry / "v8-1.2.3"),
            crate("btls-sys", "0.5.6", self.registry / "btls-sys-0.5.6"),
            crate("serde", "1.0.0", self.registry / "serde-1.0.0"),
            crate("obscura-render", "0.1.0", self.root / "crates" / "obscura-render", "Apache-2.0"),
        ]

    def about(self, packages=None):
        packages = self.packages if packages is None else packages
        return {
            "crates": [{"package": p} for p in packages],
            "licenses": [
                {"id": "MIT", "name": "MIT License", "text": "MIT licence text",
                 "used_by": [{"crate": p} for p in packages if p["license"] == "MIT"]},
                {"id": "Apache-2.0", "name": "Apache License 2.0", "text": "Apache text",
                 "used_by": [{"crate": p} for p in packages if p["license"] == "Apache-2.0"]},
            ],
        }

    def test_includes_fonts_native_libraries_and_crates(self):
        output = notices.render(self.about(), self.root)
        for title, files in notices.EMBEDDED:
            self.assertIn(title, output)
            for path in files:
                self.assertIn(f"text of {path.name}", output)
        self.assertIn("V8 licence text", output)
        self.assertIn("ICU licence text", output)
        self.assertIn("BoringSSL licence text", output)
        self.assertIn("Used by: btls-sys 0.5.6, serde 1.0.0, v8 1.2.3", output)
        self.assertLess(output.index("V8 licence text"), output.index("ICU licence text"))

    def test_includes_skia_native_licences(self):
        directory = self.root / notices.SKIA_LICENCES
        directory.mkdir(parents=True)
        for name in notices.SKIA_FILES:
            (directory / f"{name}.txt").write_text(f"{name} licence text\n")
        skia = crate("skia-bindings", "0.158.0", self.registry / "skia-bindings")
        output = notices.render(self.about([skia]), self.root)
        for name in notices.SKIA_FILES:
            self.assertIn(f"{name} licence text", output)

    def test_leaves_out_the_workspace_crates(self):
        output = notices.render(self.about(), self.root)
        self.assertNotIn("obscura-render", output)
        self.assertNotIn("Apache text", output)

    def test_refuses_a_v8_version_without_matching_licence_files(self):
        packages = [crate("v8", "9.9.9", self.registry / "v8-9.9.9")]
        with self.assertRaisesRegex(notices.NoticeError, "v8 9.9.9"):
            notices.render(self.about(packages), self.root)

    def test_refuses_a_native_crate_without_its_licence_file(self):
        packages = [crate("zstd-sys", "2.0.0", self.registry / "zstd-sys-2.0.0")]
        with self.assertRaisesRegex(notices.NoticeError, "zstd-sys 2.0.0 has no zstd/LICENSE"):
            notices.render(self.about(packages), self.root)

    def test_refuses_a_crate_without_a_licence_text(self):
        about = self.about()
        about["crates"].append({"package": crate("unlicensed", "0.1.0", self.registry / "unlicensed", "")})
        with self.assertRaisesRegex(notices.NoticeError, "no licence text for: unlicensed 0.1.0"):
            notices.render(about, self.root)

    def test_stage_writes_the_three_notice_files(self):
        recorded = notices.v8_version(ROOT)
        about = Path(self.directory.name) / "about.json"
        about.write_text(json.dumps(self.about([crate("v8", recorded, self.registry / "v8")])))
        stage = Path(self.directory.name) / "stage"
        stage.mkdir()
        self.assertEqual(notices.main(["--about-json", str(about), "--stage", str(stage)]), 0)
        self.assertEqual((stage / "LICENSE").read_bytes(), (ROOT / "LICENSE").read_bytes())
        self.assertEqual((stage / "NOTICE").read_bytes(), (ROOT / "NOTICE").read_bytes())
        self.assertIn("SIL Open Font License", (stage / "THIRD-PARTY-LICENSES").read_text())


class BundledAssetTests(unittest.TestCase):
    assets = ROOT / notices.ASSETS

    def test_every_licence_file_of_the_renderer_assets_is_reproduced(self):
        listed = {path.name for _, files in notices.EMBEDDED for path in files}
        present = {p.name for p in self.assets.iterdir() if p.name.startswith(("LICENSE-", "AUTHORS-"))}
        self.assertEqual(present, listed)

    def test_every_bundled_font_has_its_checksum_in_the_provenance_file(self):
        provenance = (self.assets / "FONT-PROVENANCE.md").read_text()
        for font in sorted(self.assets.glob("*.ttf")):
            digest = hashlib.sha256(font.read_bytes()).hexdigest()
            self.assertIn(f"`{font.name}`", provenance)
            self.assertIn(digest, provenance, font.name)

    def test_rectangle_fixture_font_is_reproduced_by_its_generator(self):
        if importlib.util.find_spec("fontTools") is None:
            self.skipTest("fontTools is not installed")
        script = ROOT / "render-repros" / "local-assets" / "make-rectangle-ttf.py"
        spec = importlib.util.spec_from_file_location("make_rectangle_ttf", script)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "rectangle.ttf"
            module.build(str(output))
            committed = ROOT / "render-repros" / "local-assets" / "rectangle.ttf"
            self.assertEqual(output.read_bytes(), committed.read_bytes())


if __name__ == "__main__":
    unittest.main()
