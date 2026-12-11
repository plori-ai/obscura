# Licences of the native code in the `v8` crate

The `v8` crate builds V8 and the C, C++ and Rust libraries V8 depends on from
source and links them into the executable. The crate's own `Cargo.toml`
declares only the MIT licence of its Rust bindings, and the published crate
contains none of the licence files of the bundled libraries. The files in this
directory are those licence files, copied unchanged from the upstream
repositories at the commits that the `rusty_v8` tag pins as submodules.
`scripts/ci/third_party_licenses.py` adds them to `THIRD-PARTY-LICENSES` and
fails when the `v8` version in the dependency graph differs from the version
below.

- `v8` crate version: 150.4.0
- `rusty_v8` tag: https://github.com/denoland/rusty_v8/tree/v150.4.0

| Directory | Upstream repository | Commit |
| --- | --- | --- |
| `v8` | https://github.com/denoland/v8 | `ac1e23989121713ca642f6650b34deff7b686896` |
| `icu` | https://chromium.googlesource.com/chromium/deps/icu | `ee5f27adc28bd3f15b2c293f726d14d2e336cbd5` |
| `abseil-cpp` | https://chromium.googlesource.com/chromium/src/third_party/abseil-cpp | `d16e32215c3ab90ba57c2e904a5344d85c7353e4` |
| `fp16` | https://github.com/Maratyszcza/FP16 | `3d2de1816307bac63c16a297e8c4dc501b4076df` |
| `libc++` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libcxx | `5abc7f839700f0f17338434e1c1c6a8c87c00c11` |
| `libc++abi` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libcxxabi | `8f11bb1d4438d0239d0dfc1bd9456a9f31629dda` |
| `libunwind` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libunwind | `d6c7a21e978f0adaa43accaad53bc64f0b64f6ec` |
| `fast_float` | https://chromium.googlesource.com/external/github.com/fastfloat/fast_float | `05087a303dad9c98768b33c829d398223a649bc6` |
| `llvm-libc` | https://chromium.googlesource.com/external/github.com/llvm/llvm-project/libc | `9309c117ebae84dd2f9df1ef99de4782162527d5` |
| `simdutf` | https://chromium.googlesource.com/chromium/src/third_party/simdutf | `f7356eed293f8208c40b3c1b344a50bd70971983` |
| `highway` | https://chromium.googlesource.com/external/github.com/google/highway | `2607d3b5b0113992fe84d3848859eae13b3b52c1` |
| `dragonbox` | https://chromium.googlesource.com/external/github.com/jk-jeon/dragonbox | `beeeef91cf6fef89a4d4ba5e95d47ca64ccb3a44` |

Not yet covered here:

- `partition_alloc` (commit `ff3b8b885b8374cbd3902642d94dc737bda93d5d`) has no
  licence file at its repository root; it is Chromium code under Chromium's
  BSD-style licence. Whether the `v8` crate links it into the executable has
  not been checked.
- V8 builds Temporal support (`v8_enable_temporal_support = true` in the
  crate's `.gn`). Its Rust implementation, `temporal_capi` and the crates it
  depends on, are Cargo dependencies of the `v8` crate, so cargo-about lists
  their licences with the other Rust crates. Whether any of the crates
  vendored under the crate's `third_party/rust` are also compiled in has not
  been checked.
- Licence files in subdirectories of these repositories (for example V8's
  `third_party/` headers) are not copied; V8's top-level `LICENSE` lists the
  externally maintained parts it contains.

To refresh after a `v8` upgrade, read the submodule commits of the new
`rusty_v8` tag and copy each repository's top-level licence files again.
