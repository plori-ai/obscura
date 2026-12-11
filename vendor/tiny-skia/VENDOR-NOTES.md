# tiny-skia 0.12.0

The crates.io package SHA-256 is `47ffee5eaaf5527f630fb0e356b90ebdec84d5d18d937c5e440350f88c5a91ea`.

- `src/lib.rs` provides the shared Bayer dither table and exports the gradient span entry points.
- `src/pipeline/gradient_span.rs` provides eight-lane gradient arithmetic and packs quantized premultiplied pixels.
- `src/pipeline/highp.rs` applies device-space noise to RGB after premultiplication.
- `src/pipeline/highp.rs` tiles and clamps each bilinear and bicubic tap row and column once instead of once per tap (port of linebender/tiny-skia#177).
- `src/pipeline/lowp.rs` marks the dither stage as requiring high precision.
- `src/pipeline/lowp.rs` loads and stores pixels and mask bytes through the `u16x16` AVX2 8888 and byte helpers when AVX2 is enabled (port of linebender/tiny-skia#175).
- `src/pipeline/mod.rs` registers the dither stage and the gradient span module.
- `src/shaders/gradient.rs` places the optional dither stage after gradient premultiplication.
- `src/shaders/mod.rs` exposes the opt-in for gradient dithering.
- `src/wide/f32x16_t.rs` converts to `u16x16` with AVX2 when available, with the saturation of an `as u16` cast for every input.
- `src/wide/f32x4_t.rs` permits cross-crate inlining of the four-lane operations used by gradient spans.
- `src/wide/f32x8_t.rs` permits cross-crate inlining of the eight-lane operations used by gradient spans.
- `src/wide/i32x4_t.rs` permits inlining the four-lane byte-to-float conversion.
- `src/wide/i32x8_t.rs` permits inlining of byte-to-float conversion into the span blend.
- `src/wide/u16x16_t.rs` adds AVX2 8888 load and store and byte widening; the store keeps the low byte of each channel.
- `src/wide/u32x4_t.rs` permits inlining the four-lane packed pixel operations.
- `src/wide/u32x8_t.rs` permits inlining of the pixel packing and unpacking operations.

The upstream `LICENSE` file is carried over unchanged.
