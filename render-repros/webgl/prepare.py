import argparse
import hashlib
import json
import shutil
import struct
import tarfile
import urllib.request
import zlib
from pathlib import Path

parser = argparse.ArgumentParser(description="Prepare offline WebGL video fixtures in an empty directory.")
parser.add_argument("directory", type=Path)
out = parser.parse_args().directory
out.mkdir(parents=True)
root = Path(__file__).parent
archive = out / "three-0.187.0.tgz"
urllib.request.urlretrieve("https://registry.npmjs.org/three/-/three-0.187.0.tgz", archive)
if hashlib.sha256(archive.read_bytes()).hexdigest() != "ff540832ded0cfe919764d24a3d88f3e2a05f23303f876423e4f893841e90728":
    raise ValueError("Unexpected Three.js archive")
with tarfile.open(archive) as package:
    package.extractall(out, filter="data")

font = out / "helvetiker_regular.typeface.json"
urllib.request.urlretrieve("https://raw.githubusercontent.com/mrdoob/three.js/r187/examples/fonts/" + font.name, font)
if hashlib.sha256(font.read_bytes()).hexdigest() != "d5c5467690f74061179a292af83bd85c4c551e0f106b2af99714f11184c96981":
    raise ValueError("Unexpected Helvetiker font")


def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))


rows = b"".join(b"\0" + bytes([255, 90, 44] * 8 + [40, 230, 195] * 8 if y < 8 else [48, 85, 222] * 16)
                for y in range(16))
(out / "tiles.png").write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 16, 16, 8, 2, 0, 0, 0))
                                + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))

vertices = struct.pack("<9f", -1, -1, 0, 1, -1, 0, 0, 1, 0)
triangle = {
    "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
    "buffers": [{"byteLength": len(vertices)}],
    "bufferViews": [{"buffer": 0, "byteLength": len(vertices)}],
    "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                   "min": [-1, -1, 0], "max": [1, 1, 0]}],
}
model = json.dumps(triangle).encode()
model += b" " * (-len(model) % 4)
(out / "triangle.glb").write_bytes(struct.pack("<4sIII4s", b"glTF", 2, 28 + len(model) + len(vertices),
                                              len(model), b"JSON") + model +
                                    struct.pack("<I4s", len(vertices), b"BIN\0") + vertices)

uv = struct.pack("<6f", 0, 1, 1, 1, .5, 0)
(out / "triangle.bin").write_bytes(vertices + uv)
triangle["buffers"] = [{"uri": "triangle.bin", "byteLength": len(vertices) + len(uv)}]
triangle["bufferViews"].append({"buffer": 0, "byteOffset": len(vertices), "byteLength": len(uv)})
triangle["accessors"].append({"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2"})
triangle["images"] = [{"uri": "tiles.png"}]
triangle["textures"] = [{"source": 0}]
triangle["materials"] = [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0}}]
triangle["meshes"][0]["primitives"][0] = {"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}
(out / "triangle.gltf").write_text(json.dumps(triangle))

(out / "colors.hdr").write_bytes(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n"
                                 + bytes([255, 40, 10, 129, 16, 224, 80, 128,
                                          20, 50, 245, 128, 255, 180, 32, 129]))
(out / "shape.json").write_text(json.dumps({"radius": .85, "tube": .32}))
(out / "color.txt").write_text("#37c5a3")

shutil.copy(root / "raw.html", out)
shutil.copy(root / "scene.js", out)
for name in ("texture", "labels", "pcf", "vsm", "instances", "bloom", "smaa", "msaa", "mrt",
             "particles", "shader", "room", "model", "gltf", "hdr", "font", "files", "sprites", "resize", "pair"):
    (out / (name + ".html")).write_text("""<!doctype html>
<meta charset="utf-8">
<style>body{margin:0;width:320px;height:180px;display:flex;overflow:hidden}canvas{vertical-align:top}</style>
<body>
<script type="importmap">
{"imports":{"three":"./package/build/three.module.js","three/addons/":"./package/examples/jsm/"}}
</script>
<script type="module">
import { setup } from './scene.js';
window.DUR = 1;
window.FPS = 6;
window.READY = setup('%s').then(draw => { window.seek = draw; });
</script>
""" % name)
