# Skia build and licences

The default `obscura-cli` build enables `skia` and `render`. The `skia` feature enables the native CPU raster backend in `obscura-render`. A rendering build without the native library is available with `--no-default-features --features render`. The dependency is pinned to `skia-safe = 0.158.0` and `skia-bindings = 0.158.0`, which use Skia `m158.4` at `3b6062db18ae32ce20a6fe09274a114968fa0ca4`. This is the revision used in the initial CPU and pixel comparisons. Keeping it fixed makes those results comparable to the integration experiments. [Skia source revision](https://github.com/rust-skia/skia/tree/3b6062db18ae32ce20a6fe09274a114968fa0ca4) · [Binding package](https://docs.rs/crate/skia-bindings/0.158.0)

The Cargo profile enables the binary cache and, on Linux, embedded FreeType. Normal engine image decoders, encoders, SVG, PDF output and text shaping remain in their existing crates. The native build omits the GPU backends, PDF, JPEG, WebP, SVG, ICU and Skia paragraph layout.

## Offline build from source

Provision the pinned [Skia source archive](https://codeload.github.com/rust-skia/skia/tar.gz/3b6062db18ae32ce20a6fe09274a114968fa0ca4), its repositories at the revisions listed in [DEPS](https://github.com/rust-skia/skia/blob/3b6062db18ae32ce20a6fe09274a114968fa0ca4/DEPS), and a target GN, Ninja, C/C++ compiler, libclang and Python 3. On platforms that need them, provision the target SDK and runtime import libraries as well. Run the source's `tools/git-sync-deps` and `bin/fetch-gn` during provisioning, then retain the populated tree and tools. Cache the Rust packages in `Cargo.lock` and the matching V8 archive before cutting network access. Set `RUSTY_V8_ARCHIVE` to the cached V8 archive for an offline engine build.

On Linux the source configuration uses the embedded FreeType build with its custom font manager. Set the local source and build tools explicitly. The PNG encoder stub supplies the binding API while the full Skia PNG codecs are disabled. The embedded FreeType configuration includes its own PNG support for bitmap fonts, which pulls libpng and zlib into the native archive. The Linux binding script requests Fontconfig at link time, so provision its development library even with the native Fontconfig manager disabled. The evaluation linker eliminated that direct dependency.

```sh
export SKIA_SOURCE_DIR=/absolute/path/to/populated/skia
export SKIA_GN_COMMAND="$SKIA_SOURCE_DIR/bin/gn"
export SKIA_NINJA_COMMAND=/absolute/path/to/ninja
export SKIA_GN_ARGS='skia_use_fontconfig=false skia_enable_fontmgr_custom_directory=false skia_use_wuffs=false skia_use_piex=false skia_use_expat=false skia_use_libpng_decode=false skia_use_libpng_encode=false skia_use_no_png_encode=true skia_use_freetype_svg=false skia_use_freetype_zlib=false'
cargo build --locked --offline --release -p obscura-cli --bins
```

`SKIA_SOURCE_DIR` selects the offline build branch of the binding script. Cargo's `--offline` governs Rust dependency resolution. For an offline CI check, disable network access for the whole job after provisioning. The Linux evaluation used rustc 1.100.0, Clang 18.1.3, GNU ld 2.42, GN 2175 at `b2afae122eeb` and Ninja 1.11.1. Keep the GN arguments and compiler and SDK versions with each platform build manifest. [Binding build script](https://docs.rs/crate/skia-bindings/0.158.0/source/build.rs) · [FreeType GN configuration](https://github.com/rust-skia/skia/blob/3b6062db18ae32ce20a6fe09274a114968fa0ca4/third_party/freetype2/BUILD.gn)

CI provisions the pinned tarball and checks its SHA-256 before running the source tree’s dependency and GN provisioner. The provisioner reads the dependency revisions from the pinned tree and skips the WebAssembly SDK. Commands under `--` receive the resulting local paths; without a command it prints environment assignments for the next CI step. Install Git, tar, Python, Ninja and the platform tools before provisioning.

```sh
python3 scripts/ci/provision_skia.py "$PWD/target/native" -- \
  cargo build --locked --release -p obscura-cli --bins
```

For a completely offline build, run provisioning and cache the locked Cargo packages and target V8 archive first. Use the provisioner again with the same directory, `RUSTY_V8_ARCHIVE` set to the local file, and `cargo build --locked --offline` in the network-disabled build environment. The CI build runs the local Skia source route and retains the existing V8 provisioning.

## Offline build from a binary cache

Cache an audited archive built with the same Skia revision, Rust binding version, target, feature key and native configuration. Linux GNU x86-64 requires key `92f4495fa0fd94959e3b-x86_64-unknown-linux-gnu-ftembed`. Record the source URL, byte size and SHA-256 with the artifact and verify the digest before use. The binding archive needs the generated `bindings.rs` and both native archives. Build with the Linux source recipe to produce a candidate for that cache.

The Linux GNU x86-64 evaluation archive built from the pinned source is 3,838,281 bytes with SHA-256 `fd901573acedce73d9f33b6ff40ffe0c07b558b73f67e2c9036fc2b061dfb20d`. A separate locked offline release build read and installed it through `SKIA_BINARIES_URL`. Use an archive built for the release runner’s C and C++ runtime versions when building distributable packages. The evaluation archive was built on a newer GNU toolchain.

```sh
unset SKIA_SOURCE_DIR SKIA_LIBRARY_SEARCH_PATH FORCE_SKIA_BUILD
export SKIA_BINARIES_URL=file:///absolute/path/to/cached/skia-binaries.tar.gz
cargo build --locked --offline --release -p obscura-cli --bins
```

Use a network-disabled build environment for the cache route too. The binding build falls back to a source build if a normal archive lookup fails. Inspect the build-script output for a successful archive install and the expected key.

The upstream archive used in the initial raster trial was `skia-binaries-92f4495fa0fd94959e3b-x86_64-unknown-linux-gnu-jpegd-jpege-pdf.tar.gz`, 4,327,420 bytes, SHA-256 `146d150a7e7065cf1d6207b21a419ae02f1222ee87a572b5fa2e659e6deb83de`. Its key includes JPEG and PDF and it uses system FreeType. It is reference evidence for the trial configuration. The release has no matching archive for the minimal Cargo profile. [Trial archive](https://github.com/rust-skia/skia-binaries/releases/download/0.158.0/skia-binaries-92f4495fa0fd94959e3b-x86_64-unknown-linux-gnu-jpegd-jpege-pdf.tar.gz) · [Upstream release assets](https://github.com/rust-skia/skia-binaries/releases/tag/0.158.0)

| CI target | Candidate route |
| --- | --- |
| Linux x86-64 | Native pinned source build with embedded FreeType. Cache the resulting archives after link audit and tests. The release runner builds on Ubuntu 22.04 to retain its glibc ABI floor. |
| Linux arm64 | Native arm64 build using the same source configuration and an arm64 compiler and V8 archive. Its cache key includes `aarch64-unknown-linux-gnu-ftembed`. The release runner builds natively on Ubuntu 22.04 arm64. |
| macOS | Pinned source build with the target Xcode SDK and CoreText. The provisioner applies the common codec flags. Keep a separate archive for each tested architecture. |
| Windows | Pinned source build with the target MSVC/Windows SDK, LLVM and DirectWrite. The release workflow resolves `VCINSTALLDIR` from the runner's Visual Studio installation. The provisioner applies the common codec flags. Match the selected MSVC runtime mode when caching. |

## Native link audit

The Linux GNU x86-64 evaluation executable is 144,338,984 bytes. The frozen release-render baseline is 140,645,272 bytes. The increase is 3,693,712 bytes (2.63%). Both use the normal Cargo release profile. `libstdc++.so.6` is the only new direct ELF dependency. The two executables directly depend on `libc.so.6`, `libm.so.6`, `libgcc_s.so.1` and `ld-linux-x86-64.so.2`. The Skia executable also contains embedded FreeType, libpng and zlib symbols. Its C++ ABI requirements reach `GLIBCXX_3.4.31`.

Across three alternating 0.5-second video runs on each of five workloads, the peak renderer `VmHWM` was 148,440 KiB for the baseline, 149,668 KiB with the new library linked and the existing backend selected, and 151,316 KiB with the colour-filter and Canvas 2D classes selected. All three maxima occurred on the same portrait page. Those increases are 1,228 KiB (0.83%) and 2,876 KiB (1.94%). The guest used two CPUs and a 764,067,840-byte memory cap.

| Input | Licence and status |
| --- | --- |
| `libskia` and `libskia-bindings` | Skia BSD-3-Clause with bundled notices. Rust binding glue MIT. Preserve both notices. |
| Embedded FreeType | Choose the FreeType License (FTL) and retain its notices. This software uses the FreeType font engine. FreeType is available under an alternative GPL licence. The 2026-12-06 owner decision permits FreeType under FTL. |
| Embedded FreeType bitmap dependencies | The executable contains libpng under the PNG Reference Library License v2 and zlib under the Zlib licence. The separately configured Skia image codecs are outside the raster adapter. |
| `libstdc++`, `libgcc_s` | GNU runtime libraries under GPL-3.0 with the GCC Runtime Library Exception. `libgcc_s` is present in the baseline. The 2026-12-06 owner decision permits both runtimes under the exception. |
| `libc`, `libm`, Linux loader | glibc, primarily LGPL-2.1-or-later. All three are present in the baseline and are linked dynamically under the owner-approved system glibc exception. |
| Existing static JavaScript runtime | The native V8 archive is in both executables. V8 uses BSD-3-Clause and the Rust binding uses MIT. The baseline contains the archive's ICU 77 code (Unicode licence and component notices), simdutf (MIT option) and LLVM C++ runtime symbols (Apache-2.0 with LLVM exceptions). Retain the archive's bundled notices. [V8 terms](https://chromium.googlesource.com/v8/v8/+/HEAD/LICENSE) · [ICU 77 notices](https://github.com/unicode-org/icu/blob/release-77-1/LICENSE) · [simdutf MIT licence](https://github.com/simdutf/simdutf/blob/master/LICENSE-MIT) · [LLVM terms](https://llvm.org/LICENSE.txt) |
| Existing static TLS cryptography | The `ring` 0.17.14 native archive is in both executables. The crate is Apache-2.0 and ISC with notices for incorporated code. |
| Trial system font stack | Fontconfig uses an MIT-style licence. System FreeType permits FTL. Its closure on the trial host includes Expat (MIT), zlib (Zlib), bzip2 (BSD-style), libpng (libpng licence) and Brotli (MIT). Skia's source recipe disables its Fontconfig backend. The existing engine can still load Fontconfig at runtime. |
| macOS runtime and frameworks | libc++ and compiler-rt are Apache-2.0 with LLVM exceptions for the corresponding upstream code. The Apple SDK supplies ApplicationServices, CoreText and the remaining system runtime under its platform terms. Verify actual Mach-O imports and the SDK runtime notices. |
| Windows runtime and system imports | The MSVC CRT and redistributable are governed by Microsoft's licence terms. The bindings request `usp10`, `ole32`, `user32`, `gdi32`, `fontsub` and `advapi32` from the SDK. Verify the final PE imports, the actual font stack and runtime redistribution terms. |

The Rust dependencies newly introduced by the feature are under the existing permissive allowlist. This feature introduces no identified MPL components. The native notices are under `licenses/skia` and are included in the generated release notices. The packaged binding terms are included with the Rust dependency notices. [Skia licence](https://github.com/rust-skia/skia/blob/3b6062db18ae32ce20a6fe09274a114968fa0ca4/LICENSE) · [FreeType licences](https://freetype.org/license.html) · [GCC Runtime Library Exception](https://www.gnu.org/licenses/gcc-exception-3.1.html) · [glibc copying terms](https://sourceware.org/git/?p=glibc.git;a=blob_plain;f=COPYING.LIB;hb=HEAD)

## Runtime selection

The process reads `OBSCURA_RASTER_SKIA` once on its first raster operation. For example, `OBSCURA_RASTER_SKIA=fills,linear-gradients obscura fetch ...` selects those two classes. Available names are `fills`, `borders`, `linear-gradients`, `radial-gradients`, `conic-gradients`, `patterns`, `images`, `color-filters`, `blur`, `drop-shadow`, `box-shadow`, `blend`, `clips-masks`, `glyphs` and `canvas`. `all` is suitable for exercising all experimental routes. The compiled default selects `color-filters,canvas`. Set `OBSCURA_RASTER_SKIA=color-filters` to switch Canvas 2D back to tiny-skia, `OBSCURA_RASTER_SKIA=canvas` to switch colour filters back, or `OBSCURA_RASTER_SKIA=` to switch both.

For a measurement harness that forwards only the binary, set `OBSCURA_RASTER_SKIA_DEFAULT` while compiling. An explicit runtime `OBSCURA_RASTER_SKIA` value, including an empty value, overrides the compiled setting.

The Skia raster surface borrows the paint destination as `RGBA8888` with premultiplied alpha and a row stride of four bytes times the destination width. The surface lifetime is bounded by the mutable buffer borrow. Images built from a borrowed engine pixmap and A8 clips currently own copies of their sources.
