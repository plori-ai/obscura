# Rendering video from a local HTML page

## Page contract

Set `window.DUR` to the duration in seconds, `window.FPS` to a frame rate from 1 through 60, including fractional rates, and `window.READY` to a promise that settles after the page has initialized its resources. Its resolved value may be undefined. The renderer waits up to 30 seconds for readiness. It calls `window.seek(i / FPS)` with the window receiver, awaits its return value, and captures the page. Each time must give the same picture in any seek order. Use local files, size the page to its viewport, and use page time for animations.

Optionally set `window.AUDIO` to an `AudioBuffer` or a promise of one.
After `READY`, the renderer reads it and mixes the buffer from page time
zero alongside local audio tracks. A rejected promise or invalid value
fails with `audio_failed`.

```sh
obscura render render-repros/video-frame-invalidation.html video.mp4 --width 640 --height 360 --stats
obscura render --check render-repros/video-frame-invalidation.html --width 640 --height 360
obscura render --stills video.mp4 --out sheet.jpg
```

`--from S` includes the first frame with a page timestamp at or after S. `--to S` excludes S and later times. The default captures the whole page. Output duration is the number of captured frames divided by FPS. Draft keeps the CSS viewport and halves each output dimension, rounding up. Use repeatable `--font-dir DIR` to register additional fonts.

## Local assets

Keep the page and its assets together in a directory containing only files the page may read. During offline `obscura render`, including `--check`, a trusted page can use `fetch()` or asynchronous `XMLHttpRequest` to GET local files. Use a relative path such as `assets/model.glb` or an absolute `file:` URL. The target must be a regular file in the original document directory or a subdirectory after resolving symlinks. Missing files, paths that leave that directory and other methods fail.

Wait for loads in `window.READY` before drawing. For example, inside an async setup function, use `const model = await new GLTFLoader().loadAsync('./assets/model.gltf')`. Keep any external buffers and textures alongside the model at the paths it references. Local fetch responses support the usual body readers, including `response.body.getReader()`. The loader buffers the file and does not provide a total length for progress events.

This file access is specific to offline video. Chrome and ordinary Obscura browsing, including `obscura fetch` and CDP, reject `fetch()` of `file:` URLs.

## Typed CSS values

A seek function can update inline style through `attributeStyleMap`. For example, `tile.attributeStyleMap.set("margin-left", CSS.px(24 * t))` sets a position for the requested time. Read the declared unit with `tile.attributeStyleMap.get("margin-left").unit`. A stylesheet rule exposes the same declaration interface through `rule.styleMap`. Use `tile.computedStyleMap().get("margin-left")` to read the result of the cascade.

Use `CSS.registerProperty({name: "--size", syntax: "<length>", inherits: false, initialValue: "12px"})` once during page setup. A declaration such as `width: var(--size)` then uses the registered length and inheritance rules.

## Canvas and inline SVG

Draw each canvas frame in `window.seek(t)`. The 2D context supports saved drawing state, transforms, paths and dashes, clipping, gradients, patterns, blending, shaped text and image drawing. Read a pixel with `getImageData()` or export the canvas with `toDataURL("image/png")`. Await image decoding and font readiness before measuring text or drawing the first frame. The [line chart](../render-repros/canvas-line-chart.html), [particles](../render-repros/canvas-particles.html) and [clipped image](../render-repros/canvas-clipped-image.html) each implement a repeatable seek.

Inline SVG accepts presentation attributes and author CSS. Inspect the geometry with `getBBox()`, `getCTM()`, `getTotalLength()` and `getPointAtLength()`. The [SVG paint example](../render-repros/svg-paint-cascade.html) shows a stylesheet overriding a presentation attribute. See the [rendering differences](Rendering-differences.md) for the tested limits.

## WebGL for local video

Use only trusted pages and shaders. The Linux x86-64 render archives include a `webgl/` directory next to the executable. Keep them together in a location writable only by the installer. The offline `render` child runs native graphics code and a shader JIT in the same process as the page. It has no security sandbox for shaders. Browsing, including screenshots taken through CDP or `fetch`, returns null for WebGL.

To add the directory to a local release build, run these commands from the repository root. The script needs a C++17 compiler, Node-API headers (tested with Node 24), curl, patch, tar and sha256sum. Set `NODE_INCLUDE` to the absolute directory containing `node_api.h` if the headers are separate from Node. The script verifies the two pinned npm archives and builds the adapter. On Ubuntu 22.04, install `g++ curl ca-certificates patch libnode-dev` for the adapter build.

```sh
cargo build --release -p obscura-cli --bins --features render
tools/webgl/build.sh target/release/webgl
target/release/obscura render render-repros/video-webgl.html triangle.mp4 --width 320 --height 180
python3 tools/webgl/test.py
```

Request `canvas.getContext("webgl2")` or `canvas.getContext("webgl")` in the main document. Check for null if the runtime is absent or surface creation fails. Initialize programs once, then draw the default framebuffer in each `seek`. Presentation copies the drawing buffer to the canvas surface before paint. With `preserveDrawingBuffer: false`, the GL buffer is cleared after presentation and the canvas retains the last presented picture. The [triangle fixture](../render-repros/video-webgl.html) demonstrates CSS scaling, clipping and a foreground layer.

ANGLE uses the bundled SwiftShader Vulkan device by default. On Linux each render job writes its own temporary SwiftShader configuration. The worker count comes from Rust’s available parallelism, accounting for CPU affinity and cgroup quota. Set a positive integer such as `OBSCURA_WEBGL_THREADS=2` to override it. The installation can be read-only. On a host with at least eight available CPUs, `python3 tools/webgl/threads.py` checks the worker counts. To evaluate another installed Vulkan implementation, set `VK_ICD_FILENAMES` to its absolute ICD manifest path at startup. Check the driver with `gl.getParameter(gl.RENDERER)`. See [rendering differences](Rendering-differences.md#webgl-video) for the supported scope.

On Debian 13 slim the tested runtime package set is `libstdc++6 libxext6 ffmpeg fontconfig fonts-dejavu-core`. The driver links X11 client libraries even for surfaceless rendering. It runs without a display or a Node process.

### Three.js video fixtures

Generate the offline pages in a new directory using Python 3.12 or newer. Preparation downloads and verifies the MIT-licensed Three.js 0.187.0 archive and the Helvetiker font JSON from the matching r187 examples. The font includes its Magenta licence. The resulting pages use local ES modules and addons.

```sh
python3 render-repros/webgl/prepare.py /tmp/webgl-scenes
target/release/obscura render --check /tmp/webgl-scenes/gltf.html --width 320 --height 180
target/release/obscura render /tmp/webgl-scenes/room.html room.mp4 --width 320 --height 180
```

The [loader examples](../render-repros/webgl/scene.js) use `GLTFLoader.load` for a binary model (`model.html`) and a glTF with an external buffer and PNG texture (`gltf.html`). Try `hdr.html` for `HDRLoader`, `font.html` for `FontLoader` with `TextGeometry`, and `files.html` for JSON and text through `FileLoader`.

On Linux, run `python3 tools/webgl/lifecycle.py` to sample renderer RSS across 600 frames of texture, buffer and framebuffer churn. The fixture also loses and restores the context during initialization. A buffer over 256 MiB or texture or renderbuffer storage estimated above that size reports `OUT_OF_MEMORY`. This limit applies per request. Keep total allocations within the job’s memory budget.

## Clips and audio

```html
<img data-clip="clip.mp4" data-clip-start="2" data-clip-offset="0.5" width="640" height="360">
<audio src="voice.wav" data-start="1.5" data-volume="0.8"></audio>
```

FFmpeg decodes clips at the displayed image size and page frame rate. The original image source applies before the clip starts and after its last frame. While `checkVisibility({checkOpacity: true, checkVisibilityCSS: true})` is false for the image, the renderer reads no picture for it and resumes decoding at the current frame when the image becomes visible. A picture that repeats the previous one, which happens when the clip's frame rate is below the page frame rate, keeps the previous raster, so the frame can reuse the pixels painted before. Audio start times use the same page clock. The renderer resamples to 48 kHz, applies track gains and delays, mixes without normalization, and trims AAC output to the video interval. Render pages use the browser's offline network policy.


Use `OfflineAudioContext` to synthesize scheduled music in a page.
`startRendering()` resolves to an `AudioBuffer` with the requested channels,
sample rate and length. It supports oscillators, buffer sources, delay,
stereo panning, gain, biquad filters, convolution, wave shaping, compression
and analysis. `decodeAudioData()` accepts PCM and IEEE float WAV files.
Assign the resulting promise to `window.AUDIO`. The mixer cuts the
soundtrack to the selected video interval and fills any part after the
buffer ends with silence.

## Encoded output

Install `ffmpeg` with libx264 on PATH. The engine prepares opaque sRGB pixels over white and converts them to 8-bit limited-range BT.601 Y′CbCr. Raw frames contain tightly packed Y, U, and V planes in that order. Chroma is centered over each 2 × 2 luma block, with each chroma dimension rounded up. The stream carries BT.709/sRGB primaries, the sRGB transfer function, the SMPTE 170M matrix, and TV range. The encoder uses the superfast preset at CRF 24 for standard and CRF 27 for draft. Two slice threads, one reference frame, up to two B-frames in constant mode, and zero rate-control and synchronization lookahead limit encoder memory while clip decoding runs. Odd output extents use H.264 4:4:4 to preserve the requested dimensions.

`--frame-rate` selects how frames reach the encoder. `constant` (the default) sends every frame as raw video and FFmpeg numbers the frames. `variable` omits a frame whose encoder input bytes equal those of the last frame written, and the earlier frame is shown longer. The engine sends frames in NUT, FFmpeg's own container, with each frame's index as its presentation time in a time base of one frame (`1/fps`, reduced as FFmpeg reduces the `-framerate` value), and the MP4 keeps those times. Variable mode encodes without B-frames so decode order follows presentation order. Writing the first and last frame gives the interval its exact duration. A held frame is written again after `floor(fps / 10)` frames (at least one), which caps the hold at one frame at rates below 20 fps. At source rates of at least 10 fps, the hold keeps the instantaneous frame rate at or above 10 fps. The encoder forces keyframes at 250-frame intervals on the source clock, matching the maximum frame distance of the constant-rate encoder. Upload services that require an average of at least 23 frames per second, such as the Instagram and TikTok publishing APIs, can reject a file with long holds. `--oracle` also converts each delivered frame in full and fails if the bytes sent to the encoder differ, which verifies the frames the engine reports as unchanged.

Each captured timestamp contributes one frame to the pipe. When the post-seek picture inputs match, the renderer writes the retained I420 planes again. `--oracle` also fully repaints the post-seek state, compares the delivered pixels and prints a SHA-256 of each delivered RGBA frame on stderr. The oracle also reports the changed pixels missed by the paint recording and by the placement prediction, along with their covered and excess areas. Use `obscura render page.html out.mp4 --to 3 --oracle --stats` for per-frame results and totals for the recording’s logical bytes and thread CPU. `--stats` prints frame counts by change class, conversions, stage means, pipe-write time and encoder drain time on stderr. Both times are expressed per output frame. On Linux, each stage mean has a second column with the CPU time of the rendering thread, so a stage that waits on a pipe shows wall time without CPU time. The encoder, each clip decoder and the engine process then print one line each with user and system CPU seconds, voluntary and involuntary context switches, minor page faults and peak resident memory.

Set `OBSCURA_RECORDED_DAMAGE=1` to drive incremental video repaint from the difference between successive paint recordings. Set it to `0` to use placement prediction, the default. For example, run `OBSCURA_RECORDED_DAMAGE=1 obscura render page.html out.mp4 --oracle --stats` to verify recorded-damage delivery against a fresh repaint.
The frame session reports changed rectangles in output pixels through `VideoFrame::damage`. The encoder expands their rows to whole chroma pairs and keeps the previous Y, U and V samples on other rows. The first picture covers the full output. Later pictures include the row pairs whose pixels changed. `--stats` counts isolated source rasters, blurred coverage rasters and saved-source hits. It also reports peak resident cache entries (isolated sources, coverage masks and reused gradient images), their pixel bytes, the sums of replayed and damaged pixels across the timeline, and the number of isolated group pixels composited. Full repaints are counted by reason. Examples include the first frame, an unscoped layout change, a scaled or offset capture, or a changed effect whose ink the renderer cannot bound. Two further lines give the causes of unscoped layout changes and style probe refusals.

For a scoped change, damage includes the previous and current ink of each affected subtree. A changed node without a box of its own, such as an inline element, damages the text and placed descendants of its nearest placed ancestor. An in-flow box whose rectangle, parent or presence differs between the frames, or that a layout frame lists as changed, damages the text of its containing block, because it can move or restyle that text without changing another placement. A backdrop reader whose output meets damage is repainted together with its input, and a reader whose output cannot be bounded makes the frame a full repaint. A change inside an affine layer damages the layer’s projected output. When a descendant starts or stops blending, its enclosing stacking context can also change. Replay uses the frame’s original coordinates and replaces the pixels inside the damage rectangles. The unanchored damage sum measures their area.

A scoped frame whose changes produce no damage repeats the previous frame without painting, exactly as a frame whose picture inputs did not change. This applies when the list of changed nodes is complete and each change lies inside a subtree that has no boxes in both frames, or belongs to an element that shows no ink in either frame (opacity 0, or ink outside the captured area) and cannot move other boxes: the frame has no layout change, or the element is absolutely or fixed positioned in both frames. `--stats` counts both kinds of repeated frame as frames without damage and gives the number found by the damage pass separately.

The `svg trees parsed` line counts complete inline SVG documents parsed for paint or for their overflow bounds. The `svg rasters` line counts inline SVG rasters rendered, their total pixels, uses of retained rasters, and rendered rasters that could not enter the cache. A full frame repaint can reuse an inline SVG raster when the standalone SVG document and its raster inputs match.
An inline SVG with a fixed viewport can also reuse independent isolated groups and a snapshot of unchanged leading root children, including a prefix within one run of drawing commands. For visible overflow, reuse requires the same raster size and origin from the whole SVG. The `svg splits` line counts split paints, reasons for whole-document paints on cache misses, and peak bytes charged to retained SVG rasters.


## Command results

The last line on stdout is JSON. Render success gives `ok`, `frames`, `duration_s`, `width`, `height`, `wall_s`, `out`, `out_bytes`, and `audio`. Stills success gives `ok`, `out`, and `times`. Stills require `ffprobe` and accept an ordered comma-separated `--at` list. By default the sheet contains eight images sampled at eighths of the video duration. Cells keep the size of the video or shrink together until the sheet has about 1.15 megapixels, so fewer times give larger cells.

Check success gives `ok`, `duration_s`, `fps`, `frames`, `findings`, and `warnings`. Each finding has `code`, `message`, and, when the source position is known, `line`. The check scans inline styles and scripts and adjacent CSS and JavaScript files for transitions, animations, timers, wall clocks and unseeded randomness. It checks document size and compares repeated captures at the first and third quarters of the timeline in two orders. Two captures of one time must be identical in every pixel. The comparison is exact because the engine's capture of a time does not depend on the order of earlier seeks. Findings identify CSS transitions or animations, timers, wall clocks, unseeded randomness, network URLs, video elements, size mismatches, and nondeterministic pictures.

A `network_url` finding names one URL that the page would load from the network, with the scheme `http`, `https`, `ws`, `wss` or `ftp`, or a scheme-relative `//` reference. The check reports every such request that the page makes while it loads and during the check's seeks, and every such reference in the parsed document where the browser would fetch it: `src` and `srcset` of `img`, `source`, `script`, `iframe`, `frame`, `embed`, `audio`, `video` and `track`, `poster`, `<input type="image" src>`, `<object data>`, `background` on `body` and table elements, `data-clip`, `<link href>` and `imagesrcset` when `rel` contains `stylesheet`, `icon`, `preload`, `modulepreload`, `prefetch`, `preconnect`, `dns-prefetch` or `manifest`, and SVG `href` or `xlink:href` on `image`, `use`, `feImage` and `script`. It also reports CSS `url()`, `image-set()` and `@import` references, including `@font-face` sources, in `style` attributes, `<style>` elements, and the local style sheets that the page links or imports. Relative references resolve against the document base URL. Namespace strings, `<a href>`, `<form action>`, text, comments, template contents, strings in scripts, and files that the page does not load are not findings. The message names the URL, and for a reference also the file, and a reference finding carries its line. Each URL is reported once. Current limits: `WebSocket` and `navigator.sendBeacon` open no network connection in this engine, so they produce no request finding; a request that starts while a `READY` promise is pending is lost when `READY` then rejects; the engine warms every `url()` of a style sheet, including `@namespace` URLs and rules that match no element, so these appear as requests; and the image loader fetches a scheme-relative reference in a `file:` page over `https`, which Chrome resolves to a `file:` URL.

When the check has no findings, it also checks text layout. Warnings have code `text_layout`, a `message` and the first affected `time` in seconds. Warnings leave the exit code and `ok` unchanged. A failed seek fails the check.

By default the check samples about every 0.5 seconds, up to 40 evenly spaced frames including the first and last. It reports up to 12 warnings in order of severity. After 10 seconds it stops with a warning that identifies the unchecked interval. It looks for

- text that the frame or an ancestor with hidden overflow cuts,
- text that a later-painted box covers in part,
- text on top of other text,
- text that goes past the edge of the painted box behind it, or that touches a border of that box when it has a border on all four sides. For SVG text, the box is the `rect`, `circle` or `ellipse` behind the text, found by position,
- text smaller than 2.6% of the shorter side of the frame, in one warning.

The message names the text, its element, the box or the other text, the side, the distance in pixels, and the time range. Similar problems share one warning. A problem counts only when two neighbouring samples show it at nearly the same size and place, so cross-fades, entrances and moving text give no warning. The distances are measured from the ink of the letters, not from the line box. The check reads text nodes in HTML and SVG. It does not read text in a canvas, an image, a pseudo-element or a shadow tree, or text that is turned or less than 30% opaque, and it does not report lines, icons or boxes that overlap each other.

### Check every frame

```sh
obscura render --check --all-frames video.html --width 1280 --height 720
```

This mode seeks every frame at the page frame rate. It reads the layout after resources settle, without painting another copy of each picture. It uses the command deadline. `text_check.frames` counts inspected frames. Compare it with `frames` to verify coverage. The same HTML and SVG limits apply, including text drawn into canvas or 3D scenes.

Each warning identifies an `element`, a `rule`, and the first and last zero-based frames (`frame` and `last_frame`, inclusive). `time` is the first frame divided by the frame rate. Consecutive occurrences share one entry. The first 12 runs are retained and `text_check.truncated` records whether more occurred. An interrupted layout read adds a warning giving the first unchecked time.

The rules are `frame` for a clipped frame edge, `cut` for clipping inside an ancestor, `box` for a box edge, `cover` for partial or full coverage by a painted box, `text` for overlapping words, `small` for small text and `jump` for a sudden position change. The check includes single frames. It ignores text hidden behind a whole scene or another complete text layer and sustained movement through an edge or cover. Inspect transitions where clipping or layering may be intentional.

A jump moves the same unobstructed line by at least its font size or 12 pixels, whichever is larger, then returns near its previous position or settles after a hold. A changed caption, missing line or ambiguous copy breaks the comparison.

Rust callers receive the same decision in `VideoFrame::change`. `RenderSession::frame_after_seek` accepts a resource-update callback that runs once after the page seek resolves. The callback receives the requested time and a `VideoResources` handle for tracked script and image updates. A `Nothing` frame shares the previous pixels. `Composite` covers verified transform, opacity or filter changes on an unchanged source. A changed blur radius still requires reapplying the filter. `Paint` requires rasterizing the source. `Layout` includes geometric changes, changes in stacking or containing blocks, and any change the session cannot classify. The session can reuse isolated sources on composite changes. When paint changes, the session keeps independent groups whose contributors and ancestors are unaffected. A scoped layout change can retain geometry-only sources outside the affected subtree after their bounds match. Unclassified changes discard group sources.

Successful commands exit 0. Usage errors exit 2. Runtime failures and checks with findings exit 1 and include `error.code` and `error.message`. Codes are `usage`, `page_not_found`, `engine_failed`, `not_ready`, `contract`, `seek_failed`, `frame_missing`, `clip_failed`, `audio_failed`, `encode_failed`, and `timeout`. `engine_failed` means the rendering process could not load the page or register `--font-dir` fonts, or it ended abnormally; the message states the cause, such as the signal that ended it or, when the kernel stopped it at a cgroup memory limit, the limit in bytes. A build without the `render` feature also reports `engine_failed`. The hard deadline defaults to 1800 seconds and accepts a positive `OBSCURA_RENDER_TIMEOUT_S`. `SIGINT`, `SIGTERM`, `SIGHUP` and `SIGQUIT` stop the command with `timeout`. On Linux, interruption also terminates and reaps media subprocesses.

The command keeps its working files, including the growing video, in a new directory under the system temporary directory (`TMPDIR` when set), and removes that directory when it exits, also after a failure, a signal or the deadline. The output path receives only the finished file: the command renames the file into place when both directories are on one file system, and otherwise copies it to a hidden temporary name in the output directory and renames that copy. A failed or interrupted command leaves the output directory unchanged. A `SIGKILL` sent to the command itself prevents this cleanup.

## Command forms

A wrapper that offers `render`, `stills` and `check` as separate commands maps each one to `obscura render` with the arguments unchanged:

| Command | Engine arguments |
| --- | --- |
| `render PAGE OUT.mp4 [--width W] [--height H] [--quality standard\|draft] [--from S] [--to S]` | `obscura render PAGE OUT.mp4 [the same options]` |
| `stills VIDEO.mp4 [--at T[,T...]] [--out SHEET.jpg]` | `obscura render --stills VIDEO.mp4 [the same options]` |
| `check PAGE [--width W] [--height H]` | `obscura render --check PAGE [the same options]` |

Defaults are `--width 1920`, `--height 1080`, `--quality standard`, `--from 0`, `--to` the page duration, `--out sheet.jpg`, and eight `--at` times at eighths of the video duration. `--to` must not exceed the page duration. `--frame-rate`, `--stats`, `--oracle` and `--font-dir` are engine options in addition to these. The last stdout line is the JSON result described above, also for argument errors (`usage`, exit 2, with nothing else on stdout or stderr). `--help` and `obscura --version` print only their text and exit 0, with no result object. Set `OBSCURA_RENDER_TIMEOUT_S` for the deadline. The wrapper should replace its own process with the engine (for example with `exec`), so that signals reach the engine directly.

## Comparison limits

Clip pixels enter the renderer directly from the decoder. Each decoded picture becomes the image's raster without an image-format decode, and the image's intrinsic size is the size of the clip box. Comparing the finished MP4 with a renderer that captures JPEG screenshots includes both rendering differences and JPEG conversion artifacts. The repaint oracle compares raw engine pixels and shares process-wide font lookups with the ordinary paint path.

During a clip, the image's `src` is an internal page-relative name for the current decoded frame. Scripts should use `data-clip` to identify the source media file. Local images outside the clip path use the engine's ordinary image loader.

The checker records blocked image and font requests when the resource loader handles them, including requests from detached images.
