#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
out=$(realpath -m "${1:-target/release/webgl}")
if [[ $(uname -sm) != "Linux x86_64" ]]; then
    echo 'The pinned WebGL runtime requires Linux x86-64.' >&2
    exit 1
fi
if [[ -z ${NODE_INCLUDE:-} && -r /usr/include/node/node_api.h ]]; then
    NODE_INCLUDE=/usr/include/node
fi
if [[ -z ${NODE_INCLUDE:-} ]]; then
    NODE_INCLUDE=$(node -p "require('path').resolve(process.execPath,'../../include/node')")
fi
test -r "$NODE_INCLUDE/node_api.h"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$out"
cd "$tmp"
fetch() {
    local name=$1 package=$2 hash=$3
    curl --fail --silent --show-error --location "https://registry.npmjs.org/$package/-/${package##*/}-0.5.2.tgz" -o "$name.tgz"
    echo "$hash  $name.tgz" | sha256sum -c -
    mkdir "$name"
    tar xzf "$name.tgz" --strip-components=1 -C "$name"
}
fetch src node-gles-webgl2 6d9b4f1cd283060edb3d9ff4636e076588a1121786458349369b3217fb1379eb
fetch angle @dsafdsaf132/node-gles-webgl2-linux-x64 5cfdb768f059acbe4d6746e681d37b42068bc52aa726b421d6a6ae850728261d
patch -d src/binding -p0 < "$root/surface.patch"
cp angle/{libEGL.so,libGLESv2.so,libvk_swiftshader.so,vk_swiftshader_icd.json,SWIFTSHADER_LICENSE.txt,angle-build.json} "$out"
cp angle/LICENSE "$out/ANGLE_LICENSE.txt"
cp src/LICENSE "$out/NODE_GLES_LICENSE.txt"
cp "$root/NOTICE" "$out/"
"${CXX:-c++}" -std=c++17 -fPIC -shared -O2 -s -Wl,-z,defs,-Bsymbolic \
    -I"$NODE_INCLUDE" -Isrc/deps -Isrc/deps/angle/include -Isrc/binding \
    src/binding/{webgl_rendering_context,webgl_extensions,webgl_sync,egl_context_wrapper}.cc \
    "$root/bridge.cc" -Wl,-rpath,'$ORIGIN' -L"$out" -lEGL -lGLESv2 -o "$out/libwebgl.so"
cp "$root/webgl.js" "$out"
