# resvg 0.47.0

The crates.io package SHA-256 is `9be183ad6a216aa96f33e4c8033b0988b8b3ea6fd2359d19af5bac4643fd8e81`.

- `src/path.rs` retains floating-point gradient stop opacity and enables ordered dithering for gradient fills and strokes.
- `src/path.rs` `render_pattern_pixmap` rounds the tile pixmap up and fills it with one pattern rect, so a
  fractionally scaled pattern repeats at its exact period instead of drifting by the rounding of each tile.

The upstream `LICENSE-APACHE` and `LICENSE-MIT` files are carried over unchanged.
