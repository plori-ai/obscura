# Rendering differences

The counts below cover 60 classic testharness files per directory from SVG, CSSOM View and Canvas. They count assertions Chromium passes, including assertions an engine timeout prevents from reporting. The corpus column counts pages whose HTML or script contains related syntax. The 34 pages include four authored video scenes. None of the four contains these indicators. These small-sample counts describe the fixtures only. Estimates cover implementation and regression tests.

| Area | Chromium-passing subtests still missing | Estimated work | Corpus pages with related syntax (of 34) | Observed behavior and tests |
|---|---:|---|---:|---|
| SVG animation intervals | Outside this sample | Interval dependencies and event dispatch in the SVG timeline and DOM bindings, roughly 120–230 lines across two modules | 0 | Event-based starts on non-SVG elements and queries between multiple scheduled starts can select the wrong interval. [Eventbase timing](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/animations/eventbase-non-svg-element.html) · [Start time](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/animations/scripted/SVGAnimationElement-getStartTime.html) |
| Discretionary hyphens in DOM ranges | 6 | Retain the displayed hyphen in the inline line breaker and its source cluster in range measurement, roughly 80–160 lines across 2 modules | 0 | At a soft-hyphen break, a range covering the displayed hyphen can measure 0 px where Chromium measures 10 px. [getBoundingClientRect-shy.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/getBoundingClientRect-shy.html) |
| Glyphless SVG fonts in HTML | 1 | Font size adjustment and line metrics in the HTML inline layout module, roughly 40–80 lines | 0 | A glyphless SVG font with zero font-size-adjust can leave a nonzero HTML line box. [Zero font-size-adjust](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/fonts/zero-font-size-adjust-no-glyphs-font.html) |
| Table scrolling geometry | 6 | 3–6 days | 0 | Table captions and the table wrapper can contribute different extents to scrollWidth and scrollHeight. [table-scroll-props.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/table-scroll-props.html) |
| CSS zoom and scrolling geometry | 3 | 1–2 weeks | 0 | Effective CSS zoom and its effect on scroll ranges are incomplete. [Element-currentCSSZoom.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/Element-currentCSSZoom.html) [scroll-zoom.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/scroll-zoom.html) |
| Scroll containers and alignment | 1 | 3–7 days | 0 | scrollIntoView can scroll an overflow ancestor outside the containing-block chain. [scrollintoview-containingblock-chain.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/scrollintoview-containingblock-chain.html) |
| CSSOM box geometry and hit order | 1 | 2–4 days | 0 | Overlapping negative margins can put the inner element first in the hit order. [negativeMargins.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/negativeMargins.html) |

Two bounding-box assertions pass in test order but have different decoded names in Chromium and Obscura. Exact-name comparison therefore records two missing assertions. The coordinate values agree. [Bounding boxes for transformed graphics](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/types/scripted/SVGGraphicsElement.getBBox-08.html)

## Local file fetches in offline video

Chrome rejects `fetch()` of a `file:` URL even with `--allow-file-access-from-files`. Obscura intentionally allows GET requests for [local assets](Video-rendering.md#local-assets) during offline video rendering. The resolved file must stay under the original page directory. Browsing through the CLI or CDP retains Chrome’s restriction. The [CLI tests](../crates/obscura-cli/tests/webgl.rs) exercise both paths. The [Three.js fixtures](Video-rendering.md#threejs-video-fixtures) use this access to load models, textures and fonts.

## WebGL video

The [WebGL fixture](../render-repros/video-webgl.html) draws through the [Linux x86-64 video runtime](Video-rendering.md#webgl-for-local-video). The same page gets a null context in browsing mode and on installations without that runtime. The packaged [surface checks](../tools/webgl/test.py) exercise both versions. Extension coverage is limited to selected driver-backed capabilities. Query `getSupportedExtensions()` before use. Wide-gamut drawing buffers, XR and some WebGL overloads and error cases remain incomplete. The [lifecycle fixture](../render-repros/webgl/lifecycle.html) exercises explicit loss and restoration. Automatic recovery from device failures is incomplete. The [upload fixture](../render-repros/webgl/uploads.html) covers 2D sources including RGB565, RGBA4444 and RGB5_A1. DOM sources for 3D uploads, 32-bit packed DOM pixel formats and decoded video frames remain unsupported. For example, try passing a canvas to `texImage3D` or a video element to `texImage2D`. A stencil buffer may include a depth buffer even when depth was disabled in the request. The context reports the allocated bits.

## Drawing surfaces and geometry APIs

A dashed shape with a declared pathLength can paint a different dash length under CSS zoom. A non-scaling stroke can change thickness under nested or CSS viewport transforms. These properties occur on 0 of the 34 corpus pages. The SVG paint path needs to map authored path distances to measured path lengths and construct the stroke in viewport coordinates before clipping, roughly 150–350 lines. [Zoomed path length](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/shapes/reftests/pathlength-005.html) · [Viewport transform](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/painting/reftests/non-scaling-stroke-003.html) · [Nested transform](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/painting/reftests/non-scaling-stroke-004.html)

An SVG foreignObject with a backdrop filter can miss pixels behind its SVG viewport or from earlier SVG siblings. The embedded HTML surface currently starts transparent. [Backdrop filter on foreignObject](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/backdrop-filter-svg-foreignObject.html)

When a CSS transform magnifies an SVG image, the transformed group can sample the image at its original resolution and soften a hard edge. [View fragment under magnification](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/coordinate-systems/view-transform-viewBox.html)

When a CSS transform magnifies a box whose transformed descendant extends beyond it, the descendant's edge can be softened by about one pixel: the magnified layer source is rasterized at its native density and sampled bilinearly, where Chrome draws the edge sharp. Rasterize magnified layer sources at their projected density, with clip and mask surfaces converted to the same density. [Nested transforms fixture](../render-repros/nested-transforms.html), test `transformed_descendant_ink_can_extend_beyond_the_parent_layer_source` in `crates/obscura-render/tests/projected_effects.rs`

HTML image layout can round a fractional height in `getBoundingClientRect()`. For example, an SVG with natural dimensions 0.008 × 0.011 displayed at a CSS width of 73 px reports a height of 100 px. Chromium reports 100.375 px. [SVG intrinsic sizing](https://www.w3.org/TR/SVG2/coords.html#SizingSVGInCSS)

A zero-height inline image can report the line top as its client rectangle’s y-coordinate. Chromium places the bottom edge of a baseline-aligned image on the line baseline. [CSS 2 inline height and alignment](https://www.w3.org/TR/CSS22/visudet.html#line-height)

SVG text ranges use glyph cells. The first glyph on a path, sideways baselines and font-dependent advances can differ in both character and range geometry. [Start positions](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/text/scripted/getstartpositionofchar-dominant-baseline-shift.html) · [Range geometry](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom-view/cssom-getBoundingClientRect-003.html)

The reference page for isolated foreignObject content blends a lime HTML box against a transparent document. Blending against the opaque canvas can turn that reference box magenta. The SVG test pages render the expected lime. [HTML descendants](https://github.com/web-platform-tests/wpt/blob/03f14d478/svg/extensibility/foreignObject/isolation-with-html.html) · [SVG descendants](https://github.com/web-platform-tests/wpt/blob/03f14d478/svg/extensibility/foreignObject/isolation-with-svg.html)

SVG animation elements sample the document clock. The SVG root can pause, resume or seek that clock. Animated values remain separate from content attributes and can be read through the SVG DOM. The [seekable SVG fixture](../render-repros/svg-smil-clock.html) animates rectangle geometry and a translation across five sample times.

Capture its five frames as 320 × 180 RGBA images and compare each frame with a fresh repaint.

```sh
target/release/obscura video-frames render-repros/svg-smil-clock.html \
  --width 320 --height 180 --frames 0,30,60,90,120 --oracle > /tmp/svg-smil.rgba
```

Canvas paths, text, gradients and images draw into a retained 8-bit premultiplied sRGB surface. Pixel reads return straight RGBA. The canvas uses tiny-skia for path coverage and Swash for hinted monochrome glyphs. At fractional positions, path and text edge coverage can differ from Chromium's Skia rasterizer. This affects the edges in the [line chart](../render-repros/canvas-line-chart.html), [particle field](../render-repros/canvas-particles.html) and [clipped image](../render-repros/canvas-clipped-image.html). The [SVG cascade fixture](../render-repros/svg-paint-cascade.html) exercises author rules, presentation attributes and inherited stroke and fill values.

| Area | Current boundary | Estimated work and evidence |
|---|---|---|
| Canvas readback and exports | PNG export and sRGB byte readback are implemented. JPEG and WebP export, ICC profiles, P3 compositing and float16 surfaces need additional codec or surface paths. | 1–3 weeks. No original fixture requested one of these formats or spaces. The conversion test also requires capabilities from the Chromium build. [Canvas color-space export](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/element/wide-gamut-canvas/2d.color.space.toDataURL.convert.html) |
| Images from other origins | Drawing accepts loaded same-origin resources, data URLs and images loaded through the opt-in file-document transport. Other-origin images can be omitted. Full support needs origin-clean state shared by all draw, copy and export operations and private ownership of unreadable pixels. | 1–2 weeks. No original fixture drew an other-origin image. [Bitmap origin cleanliness](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/element/manual/imagebitmap/createImageBitmap-origin.sub.html) |
| Offscreen canvases and bitmaps | Offscreen drawing uses a document-backed canvas. Worker transfer, a distinct offscreen context prototype, bitmap resizing and orientation options have incomplete support. | 1–2 weeks for worker ownership and transfer, 2–4 days for bitmap options. No original fixture used these APIs. [Context prototype](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/offscreen/canvas-context/2d.canvas.context.type.prototype.html), [bitmap orientation](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/element/manual/imagebitmap/createImageBitmap-flipY.html) |
| Geometry and delivery timing | DOMMatrix transforms, multiplication, inversion and point projection accept 4×4 matrices. Axis-angle helpers, DOMQuad, visual viewport events and observer delivery order have incomplete coverage. | Several days for geometry interfaces and 1–2 weeks for rendering-opportunity scheduling. No original fixture queried a 4×4 matrix, DOMQuad or these observers. [Geometry interfaces](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/geometry/DOMMatrix-attributes.html), [resize observer event loop](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/resize-observer/eventloop.html), [viewport event order](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/visual-viewport/resize-event-order.html) |
| Additional canvas inputs and text options | Canvas, image elements and bitmaps are supported as drawing sources. Direct video-frame and SVG image-element drawing and the full set of text metrics, letter spacing and kerning options need more work. | About 1–2 weeks for frame-source lifetime and sampling and 3–7 days for additional text shaping and metrics. No original fixture supplied a video frame or set a canvas text-spacing property. [Video image source](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/element/manual/wide-gamut-canvas/canvas-display-p3-drawImage-video.html), [text spacing](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/canvas/element/text/2d.text.drawing.style.letterSpacing.measure.html) |
| SVG bounds and hit testing | Geometry queries use paths for primitive shapes. CSS ancestor projection uses the prepared viewport transform. Text, referenced content, rounded rectangle corners and stroke-sensitive pointer hits have incomplete coverage. | Share glyph clusters, stroke geometry and referenced instances between the SVG text and geometry modules, roughly 180–350 lines. No original fixture queried SVG bounds, screen transforms or pointer hits. [SVG screen transforms](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/svg/types/scripted/SVGGraphicsElement.getScreenCTM.html) |

SVG geometry keyframes interpolate absolute lengths and percentages through the shared CSS animation, transition and Web Animation tracks. Font-relative units and general CSS math in geometry keyframes still require length resolution in the SVG viewport context. Obscura also exposes iterationComposite. Chromium 152 exposes that option when experimental Web Platform features are enabled. The 34-page corpus contained no such keyframes. Resolving their length expressions in the SVG animation and style modules takes roughly 60–130 lines. [SVG geometry fixture](../render-repros/svg-geometry-keyframes.html).

## CSS and Web Animations

On a sample of 34 seek-driven pages, none declared a CSS animation or transition or called Web Animations. The same held for three model-authored examples. These source counts describe video content authored with an explicit seek function. Timing and interpolation differences can affect pages that use native animation. None of these 34 pages used view transitions or CSS timing-function declarations. Static transforms occurred on five of the 34 pages, filters on four, and shadows on three.

| Feature | Observable difference | Required change | Reproductions |
|---|---|---|---|
| Property composition | Accumulating incompatible intrinsic-size endpoints can leave width clamped to the containing block. Interpolating scrollbar-color can return an empty value. | Resolve intrinsic sizes during layout and interpolate the two scrollbar colors separately. | [effect-value-iteration-composite-operation](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/animation-model/keyframe-effects/effect-value-iteration-composite-operation.html), [scrollbar-interpolation](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/animation-model/animation-types/scrollbar-interpolation.html) |
| Background layer compositing | In the gradient-and-image reproduction, both engines report `multiply, normal`. The image over the green half of the gradient paints red in Obscura and black in Chrome. | Use the sampled background-blend-mode list when compositing the background layers. | [background-blend-mode-gradient-image](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/compositing/background-blending/background-blend-mode-gradient-image.html) |
| Motion paths and SVG geometry | Motion along a referenced SVG shape currently requires a path with a `d` attribute. For example, at 50% of the perimeter of an 80 × 80 px referenced rectangle with a top-left anchor, the box remains at the origin. Chrome puts it at (80, 80). Responsive interpolation of incompatible path command sequences needs additional geometry support. | SVG shape-to-path conversion and segment interpolation | [d](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/d.html), [shapeOutside](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/shapeOutside.html) |
| Custom properties and cascade | Registered scalar, length and color tracks can drive dependent declarations. Registration with a repeated type such as `<length>+` is rejected. With an author-layer width of 100px in a 240px container, animate from `revert` to 200px. At 25% Obscura reports 125px and Chrome reports 240px. In the same fixture `revert-layer` and `revert-rule` both produce 125px. | Registration grammar, typed list interpolation and cascade provenance at each keyframe offset | [revert-rule-keyframes](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/revert-rule-keyframes.html) |
| Playback, replacement and events | Reparenting a target can emit an extra animationstart event. Changing a timeline or detaching a CSS effect from markup can leave a replaceable animation active. | Resolve CSS effect ownership at the rendering opportunity and dispatch replacement events in composite order. | [cancel-events-on-remove](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/cancel-events-on-remove.html), [update-and-send-events-replacement](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/timing-model/timelines/update-and-send-events-replacement.html) |
| Tree scope and generated boxes | Discovery and style targeting differ across frames and generated boxes. Dialog backdrops and list markers need their own animation targets and event routing. | Scope-aware animation target IDs and generated box lifecycle hooks | [animation-important-001](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/animation-important-001.html), [animationevent-marker-pseudoelement](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/animationevent-marker-pseudoelement.html), [dialog-backdrop-animation](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/dialog-backdrop-animation.html), [getAnimations-iframe](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/Animatable/getAnimations-iframe.html), [constructor](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/Animation/constructor.html), [getAnimations](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/DocumentOrShadowRoot/getAnimations.html), [animation-on-pseudo-to-display-none](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/animation-on-pseudo-to-display-none.html) |
| Timeline ranges and scroll sources | Scroll and view timelines lack sampling from scroll position and view intersection. Typed range offsets can also produce different validation results. | Scroll and view timeline sources, geometry-based sampling and attachment range conversion | [animation-range-invalid](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/Animation/animation-range-invalid.html), [scroll-timeline-overallProgress.tentative](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/Animation/scroll-timeline-overallProgress.tentative.html) |
| CSSOM and keyframes | A calculated time depending on a container query unit can be rejected as an animation-delay. | Evaluate typed time expressions with the current query container size. | [animation-delay-computed](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/parsing/animation-delay-computed.html) |
| Responsive values | An inherited font adjustment, individual translation or mixed length-percentage can retain the previous basis. A viewport-relative filled effect can have the wrong width after its containing frame resizes. | Refresh keyframe dependencies on the current font, viewport and containing block before serializing the sampled style. | [translate](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/translate.html), [font-size-adjust](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/font-size-adjust.html), [text-size-adjust](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/text-size-adjust.html), [to-style-change](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/to-style-change.html), [fill-forwards-viewport-units](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/responsive/fill-forwards-viewport-units.html) |
| Committing styles | A committed transform list can serialize as a matrix, and a single-axis translation can acquire a trailing zero component. | CSSOM serialization from the committed individual transform or operation list | [commitStyles](https://github.com/web-platform-tests/wpt/blob/03f14d478/web-animations/interfaces/Animation/commitStyles.html) |
| Geometry inside skipped content | A hidden container collapses. Reading the bounds of its 30 px child returns 0 px, while Chrome returns 30 px. A geometry query needs to lay out the requested descendant while preserving containment. Viewport-driven skipping for the auto value also needs visibility tracking. | Visibility-dependent subtree geometry and forced layout for queried descendants | Set `content-visibility: hidden` on a div containing a child with `height: 30px` and read both bounding rectangles. |
| View transition selectors | Invalid selectors can return an empty DOM query result. Valid view transition pseudo-elements can fail a selector feature query. The selector parser and CSSOM must agree on the pseudo-element tree, name or wildcard, class qualifiers, and the permitted trailing pseudo-class. | Shared selector grammar and error propagation through DOM queries and CSSOM | [pseudo-elements-invalid-with-classes](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/parsing/pseudo-elements-invalid-with-classes.html), [pseudo-elements-invalid](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/parsing/pseudo-elements-invalid.html), [pseudo-elements-valid](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/parsing/pseudo-elements-valid.html) |
| View transition properties and rules | Navigation transition at-rules have incomplete descriptor validation and CSSOM serialization. | Parse navigation and types descriptors and expose the rule through the stylesheet CSSOM. | [at-rule-cssom](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/navigation/at-rule-cssom.html) |
| View transition capture and lifecycle | Author animations, inherited styles and hit testing on generated transition boxes can differ. An auxiliary window opened for a cross-document transition can leave its opener waiting for a page reveal. | Apply the author cascade to the generated tree, retarget hits to the originating element, and transfer the old capture across same-origin navigation with page-swap and page-reveal events. | [event-pseudo-name](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/event-pseudo-name.html), [only-child-new](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/only-child-new.html), [pseudo-get-computed-style-clean-style](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/pseudo-get-computed-style-clean-style.html), [style-inheritance](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/style-inheritance.html), [no-css-animation-while-render-blocked](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/no-css-animation-while-render-blocked.html), [hit-test-pseudo-element-element-from-point](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/hit-test-pseudo-element-element-from-point.html), [web-animation-pseudo-incorrect-name](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/web-animation-pseudo-incorrect-name.html), [at-rule-opt-in-auto](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/navigation/at-rule-opt-in-auto.html), [reveal-after-aborted-navigation](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-view-transitions/navigation/reveal-after-aborted-navigation.html) |

A same-document view transition captures named boxes before invoking its update callback. After the callback settles, the renderer captures the new view and samples the group geometry and image fades on the document clock. The new image refreshes when its source changes. Scripts can await `updateCallbackDone`, `ready` and `finished`, pause or seek the generated effects, and call `skipTransition()`. The [frame fixture](../render-repros/test_view_transition.py) exercises seeking, skipping, pausing and a changed new image.

For embedders, `ViewSnapshot::capture` takes a prepared render, a capture scope and a byte budget. It returns an optional snapshot with the retained RGBA byte count in `bytes`. `groups()` yields names and viewport rectangles. `same_viewport()` checks whether two captures share the same viewport dimensions. `composite()` paints into the requested surface region using per-group progress for geometry, the old fade and the new fade. The browser runtime budgets 64 MiB across retained transition images.

The capture clock begins after document readiness. Seeking back can reproduce an existing declarative effect. A callback that mutates state on each invocation, a transition created by a past mutation, or an effect completed during loading can depend on the capture order. The embedding application must initialize a fresh document and replay prior state changes when that history matters.

An opacity transition over a solid background can differ by one 8-bit channel level due to compositing precision. A blue rectangle over white at opacity 0.5 shows the rounding difference and tracing the blend and writeback is estimated at 1–2 days.

### CSS-owned effect objects

Replacing the keyframes of a CSS animation through its effect can leave the stylesheet track in control of paint. For a linear width animation from 20px to 40px, replace its keyframes with 60px and 80px and seek to the midpoint. The computed width can be 30px where Chrome reports 70px. A transition from 0px to 100px can return an empty array from `effect.getKeyframes()`. The transition controller needs to expose its native endpoints, and the animation effect must retain script-edited keyframes independently of the originating rule. [CSS animation keyframe replacement test](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-animations/KeyframeEffect-setKeyframes.tentative.html)


### Filter endpoints

Local SVG filter fragments survive a discrete keyframe switch. The painter can apply a sequential chain of Gaussian blur, drop shadow, saturation, hue rotation and linear alpha attenuation. External SVG documents, branching primitive graphs and other color transformations still require an SVG filter graph. [Filter interpolation tests](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/filter-interpolation-001.html)

## Intersecting 3D planes

Obscura orders flat layers in a preserved 3D scene. Two planes that cross can each be in front over part of their overlap. Obscura draws a whole plane at a time, so one color covers the overlap. Chrome splits the planes at their intersection. The [crossing-plane fixture](../render-repros/intersecting-planes.html) shows the difference.

For scenes with more than 512 planes at different inclinations, the renderer bounds sorting work by comparing depths along a single viewing ray. Parallel planes use that ordering at every scene size. The [dense scene fixture](../render-repros/dense-depth-order.html) places a tilted navy plane wholly in front of a coral plane.

Splitting intersecting planes requires polygon clipping, texture sampling and compositing of translucent fragments. The estimated change is one to two weeks. Removing the dense-scene limit also requires an overlap index to bound candidate comparisons in sparse scenes, estimated at two to four days.

## CSS images and decorations

Embedders can set the CSS image resolution with `RenderResourceCache::set_image_device_scale(dppx)` before preparing the document. A new preparation reselects affected `image-set()` candidates when the resolution changes. Bitmap candidates use their declared density for their natural size. The CDP device-scale override updates JavaScript's device pixel ratio. The image cache retains its default resolution, so the same page can report a ratio of 2 and draw its 1x candidate. [CSS Images 4, image sets](https://drafts.csswg.org/css-images-4/#image-set-notation)

The following cases compare the same assertion in Obscura and Chrome. Authored frequencies cover 34 deterministic video pages and three additional model-generated pages.

- A specified gradient stop containing `calc(2 * sign(1lh) * 3px)` keeps its numeric factors separate. Chrome serializes the specified stop as `calc(6px * sign(1lh))`. Both compute to 6px with a positive line height. Matching this spelling requires grouping independent numeric factors in the shared CSS calculation tree. None of the 37 video pages uses `sign()`. [CSS calculation simplification and serialization](https://drafts.csswg.org/css-values-4/#calc-simplification)

- Under `zoom: 2`, a 100px element still reports a 100px bounding rectangle. Hit tests past that edge miss plain and clipped elements. The shared layout-to-viewport transform needs effective zoom. An SVG rectangle sized through CSS can return its outer SVG as the hit target even without clipping. Its attribute-sized equivalent returns the rectangle. SVG hit testing needs computed dimensions and the graphics element’s fill, stroke or viewport reference box. One corpus page uses a clip path. None uses these combinations. [Path with zoom](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/clip-path/clip-path-path-with-zoom-hittest-001.html) · [Shape with zoom](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/clip-path/animations/clip-path-shape-hittest.html) · [SVG geometry boxes](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/hit-test/clip-path-svg-geometry-box.html)

- In eight vertical or sideways rounded-float comparisons, the shaped float and every surrounding inline block have Chrome's bounding rectangles. The references use absolutely positioned boxes with logical insets. Those insets still map to horizontal sides in vertical writing modes. In four references a rectangular float also starts 40px too high. The shared positioning and ordinary float layout need the inherited writing mode and direction. None of the 37 video pages uses a shaped float. [Vertical rounded float](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-shapes/shape-outside/shape-box/shape-outside-border-box-border-radius-005.html)
- Shape lengths in `ex` need the selected font’s x-height. A computed shape in `ch` and the used width of a box can round the same zero-glyph advance differently. A shape position containing `sibling-index()` needs the element’s index during style resolution and invalidation when earlier siblings change. None of the 37 video pages uses these shape values. [Font-relative radii](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-shapes/shape-outside/values/shape-outside-ellipse-005.html) · [Shape and box units](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-shapes/shape-outside/values/shape-outside-computed-shape-000.html) · [Computed shape positions](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-shapes/parsing/shape-outside-computed.html)

- The four physical corner-shape longhands and their physical shorthands share computed superellipse values. Logical corner names still need the inherited writing mode and direction during declaration expansion and interpolation. [Logical corner declarations](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/corner-shape/corner-shape-valid.html) · [Computed corners](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/corner-shape/corner-shape-computed.html)
- Hit testing needs the painted corner contour and the expanded overflow clip when an element has a shaped border. A hit in a cut-away corner can select the element, while a hit in the expanded clip can miss its child. [Corner hits](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/corner-shape/corner-shape-hittest.html) · [Expanded border clip](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/border-shape/border-shape-overflow-clip-margin-hit-test-ref-boxes.html)
- An animated border-image width can reject a numeric calculation whose sign depends on the root font size. Each side needs dimension checking at parse time and scalar evaluation in the element's length context before interpolation. [Border image width calculation](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/border-image-width-interpolation-math-functions.html)

## Further paint limits and coverage

The following tests exercise the related properties. The pixel references exercise the rendered geometry and color. The parsing cases exercise CSSOM.

- A local background sized against scrollable content can use a shorter positioning area when a trailing nonbreaking-space line follows a forced break. The test’s 208px content extent is measured as 106px. Inline line construction and the scrollable-overflow calculation must include the second line. [Local background size](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-backgrounds/background-attachment-350.html)
- An SVG used as a border image can resolve a light-dark fill to black in both color schemes. SVG image decoding needs the embedding element’s preferred color scheme and a corresponding raster cache key. [Border-image color scheme](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-borders/border-image-color-scheme.html)

- Row and column backgrounds can fill the whole table part when a cell has a shaped border. The table background pass needs to paint those layers inside each cell’s contour, using the cell’s reference box. [Cell-specific border shapes](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-backgrounds/background-clip/clip-border-shape-table-part-background.html)

- The ellipsis marker of a text-clipped line paints in black instead of the clipped background. The marker glyphs need the same per-glyph fill as the text they truncate. [Ellipsis text](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-backgrounds/background-clip/clip-text-ellipsis.html)

- A bevelled overflow edge shared by a parent background and its child can show a fringe of the parent color. The transformed variant also needs the clip in the child’s projected coordinate system. [Bevelled overflow](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/corner-shape/corner-shape-bevel-overflow.html) · [Transformed child](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/corner-shape/corner-shape-bevel-overflow-composite.html)

- Clip paths on fragmented inline elements and multi-column boxes can use the wrong reference box. The clipping pass needs the fragment’s position and dimensions at each break. [Clipped inline fragment](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/clip-path/clip-path-inline-001.html) · [Clipped column](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/clip-path/clip-path-columns-shape-001.html)

- The border and SVG renderers can give different coverage to equivalent contours. The differences include joins between unequal-width rounded sides, SVG viewports with visible stroke overflow, and the inner edge of inset shadows. [Unequal border widths](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/border-radius-greater-than-width.html) · [SVG stroke reference](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/border-shape/border-shape-stroke-from-border.html) · [Shaped inset shadow](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-borders/border-shape/border-shape-two-shapes-shadow.html)

- A clipped inline can sample backdrop pixels from the wrong area. Its positioned descendant needs the fragment’s containing block and the clipped ancestor’s backdrop. [Clipped inline backdrop](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/filter-effects/backdrop-filter-backdrop-root-clip-path-2.html)

- A mask with `mask-clip: no-clip` can extend beyond the element’s border box. Painting it requires including the unbounded layer in the mask’s raster bounds. None of the 37 video pages declares a CSS mask. [Mask extending beyond a box](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/mask-image/mask-clip-7.html)

- **Mask borders and compositing.** The prefixed mask-box-image source fails feature detection and the border needs nine-slice alpha compositing. The inline CSS object also retains values for the unsupported unprefixed mask-border-source. SVG mask luminance and multiple referenced masks need additional pixel coverage. Authored frequency was 0/34 and 0/3 for CSS masks and mask borders. [mask-position-8.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-masking/mask-image/mask-position-8.html)

- **Inline placement and table-cell references.** The two round/stretch border-image tiles match Chrome when compared at their box origins. The second inline block starts one device pixel farther left at 800 × 600, producing 1,152 different pixels on the test page. The reference builds the pattern with table cells; its gradient-filled cells paint black in Obscura. Matching the full reference requires the inline whitespace advance and table-cell background positioning. No corpus page uses a border image. [Mixed border repeats](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-backgrounds/border-image-repeat-round-stretch-001.html) · [Table-cell reference](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-backgrounds/reference/border-image-repeat-round-stretch-001-ref.html)

- **Gradient geometry.** An explicit radial radius in container units needs the selected query container’s dimensions at raster time. None of the 37 video pages uses container units in gradients. [Container radius](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-images/radial-gradient-container-relative-units-004.html)

- **Zoomed SVG masks.** A CSS gradient mask on a zoomed SVG rectangle needs the SVG user-space transform when resolving the mask. No corpus page uses that combination. [Zoomed SVG mask](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-masking/mask-image/mask-image-svg-gradient-zoomed.html)

### Rounded overflow and mask edges

In the [positioned mask fixture](../render-repros/positioned-image-mask.html), the interior and rectangular clip boundary match Chrome. At a 104 × 104 viewport and device scale 1, 73 pixels differ on the two rounded left corners, with a maximum RGB-channel difference of 28. Matching raster coverage requires shared edge sampling across the overflow clip and shape painter. Three of 34 corpus pages and one of three model-written pages use a radius. None combine it with a CSS mask.

The same fixture also exposes a containing-block difference if the child height changes from 96px to 100%. Its absolutely positioned parent stretches to 96px using opposing insets. Chrome gives the child that height, while Obscura resolves it to zero. Percentage resolution in the layout pass needs the stretched parent’s definite block size. None of the 37 authored pages combines a CSS mask with this pattern.

## Transforms, filters, layout and CSSOM

The following web-platform-tests contain a test that passes in Chromium and differs in Obscura. Each group identifies the implementation work that remains. A file can exercise more than one behavior.

### Orthogonal and RTL layout

Changing writing mode between a containing block and its child can change which edge, dimension or percentage basis layout uses. Map inline/block track and margin axes, available space, and the absolute-position containing box across writing modes during layout.

- [align-self-default-overflow-htb-ltr-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-default-overflow-htb-ltr-vrl.html)
- [align-self-default-overflow-vrl-ltr-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-default-overflow-vrl-ltr-htb.html)
- [align-self-htb-ltr-vlr.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-htb-ltr-vlr.html)
- [align-self-htb-rtl-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-htb-rtl-htb.html)
- [align-self-htb-rtl-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-htb-rtl-vrl.html)
- [align-self-vlr-ltr-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-vlr-ltr-htb.html)
- [align-self-vlr-ltr-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-vlr-ltr-vrl.html)
- [justify-self-default-overflow-vrl-ltr-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-default-overflow-vrl-ltr-htb.html)
- [justify-self-default-overflow-vrl-rtl-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-default-overflow-vrl-rtl-htb.html)
- [justify-self-htb-ltr-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-htb-ltr-vrl.html)
- [justify-self-htb-rtl-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-htb-rtl-htb.html)
- [justify-self-vlr-ltr-vlr.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-vlr-ltr-vlr.html)
- [justify-self-vlr-ltr-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-vlr-ltr-vrl.html)
- [justify-self-vlr-rtl-vlr.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-vlr-rtl-vlr.html)
- [justify-self-vrl-rtl-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/justify-self-vrl-rtl-htb.html)
- [safe-justify-self-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/safe-justify-self-vrl.html)
- [stretch-intrinsic-size-htb-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/stretch-intrinsic-size-htb-vrl.html)
- [justify-self-vlr-ltr-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/justify-self-vlr-ltr-htb.html)
- [justify-self-vlr-rtl-vlr.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/justify-self-vlr-rtl-vlr.html)
- [justify-self-vrl-ltr-vlr.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/justify-self-vrl-ltr-vlr.html)
- [justify-self-vrl-rtl-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/justify-self-vrl-rtl-vrl.html)
- [flex-abspos-staticpos-align-self-vertWM-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/abspos/flex-abspos-staticpos-align-self-vertWM-004.html)
- [flexbox-justify-content-wmvert-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flexbox-justify-content-wmvert-002.html)
- [orthogonal-positioned-grid-descendants-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/abspos/orthogonal-positioned-grid-descendants-003.html)
- [grid-content-alignment-with-span-vertical-lr-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-content-alignment-with-span-vertical-lr-001.html)
- [grid-self-alignment-stretch-vertical-lr-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-lr-002.html)
- [grid-self-alignment-stretch-vertical-lr-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-lr-006.html)
- [grid-self-alignment-stretch-vertical-lr-011.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-lr-011.html)
- [grid-self-alignment-stretch-vertical-lr-012.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-lr-012.html)
- [grid-self-alignment-stretch-vertical-rl-011.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-rl-011.html)
- [grid-self-alignment-stretch-vertical-rl-013.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-rl-013.html)
- [grid-self-alignment-stretch-vertical-rl-015.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-self-alignment-stretch-vertical-rl-015.html)
- [grid-items-minimum-width-vertical-lr-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-items/grid-items-minimum-width-vertical-lr-001.html)
- [grid-items-minimum-width-vertical-rl-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-items/grid-items-minimum-width-vertical-rl-001.html)
- [grid-items-percentage-margins-vertical-lr-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-items/grid-items-percentage-margins-vertical-lr-001.html)
- [grid-items-percentage-margins-vertical-lr-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-items/grid-items-percentage-margins-vertical-lr-002.html)

### Animated size constraints

Animated size constraints can expose negative lengths or use a different basis for relative and intrinsic endpoints. Resolve size endpoints in their font, viewport and intrinsic formatting context. Clamp extrapolated widths and minimums at the property boundary and preserve the sizing keyword during composition.

- [height-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/height-composition.html)
- [max-width-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/max-width-composition.html)
- [min-width-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/min-width-composition.html)
- [min-width-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/min-width-interpolation.html)
- [width-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/width-composition.html)
- [width-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/width-interpolation.html)

### Intrinsic sizing geometry

Percentage constraints, replaced elements and intrinsic contributions can produce different used dimensions. Propagate preferred sizes, constraints and aspect ratios through intrinsic contributions, percentage basis resolution and replaced elements in layout.

- [abspos-intrinsic-height-inset-percentage-child.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/abspos-intrinsic-height-inset-percentage-child.html)
- [aspect-ratio-automatic-minimum.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/aspect-ratio-automatic-minimum.html)
- [block-aspect-ratio-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/aspect-ratio/block-aspect-ratio-003.html)
- [flex-aspect-ratio-053.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/aspect-ratio/flex-aspect-ratio-053.html)
- [quirks-mode-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/aspect-ratio/quirks-mode-003.html)
- [clone-intrinsic-size.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/clone-intrinsic-size.html)
- [fit-content-contribution-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/fit-content-contribution-001.html)
- [intrinsic-percent-replaced-033.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/intrinsic-percent-replaced-033.html)
- [intrinsic-size-fallback-video.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/intrinsic-size-fallback-video.html)
- [keyword-sizes-for-intrinsic-contributions-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/keyword-sizes-for-intrinsic-contributions-002.html)
- [keyword-sizes-on-abspos.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/keyword-sizes-on-abspos.html)
- [keyword-sizes-on-inline-block.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/keyword-sizes-on-inline-block.html)
- [margin-collapse-with-indefinite-block-size-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/margin-collapse-with-indefinite-block-size-001.html)
- [aspect-ratio-2.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/aspect-ratio-2.html)
- [auto-margins-1.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/auto-margins-1.html)
- [block-height-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/block-height-004.html)
- [block-height-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/block-height-005.html)
- [block-height-007.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/block-height-007.html)
- [flex-item-height-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/flex-item-height-002.html)
- [flex-line-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/flex-line-004.html)
- [flex-stretch-min-max-cross-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/flex-stretch-min-max-cross-001.html)
- [indefinite-4.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/indefinite-4.html)
- [parsing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/parsing.html)
- [replaced-stretch-height-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/replaced-stretch-height-001.html)
- [stretch-block-size-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/stretch-block-size-002.html)
- [stretch-inline-size-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/stretch-inline-size-002.html)
- [stretch-min-block-size-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/stretch/stretch-min-block-size-001.html)
- [svg-intrinsic-size-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/svg-intrinsic-size-008.html)

### Transform function animation

Some mixed transform lists, singular matrices and axis-angle keyframes produce a different sampled matrix or axis. Preserve transform function identity and singular matrix fallbacks through parsing, keyframe composition and matrix decomposition in transform interpolation.

- [backface-visibility-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/backface-visibility-no-interpolation.html)
- [list-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/list-interpolation.html)
- [matrix-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/matrix-interpolation.html)
- [rotate-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/rotate-composition.html)
- [rotate-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/rotate-interpolation.html)
- [transform-interpolation-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-001.html)
- [transform-interpolation-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-002.html)
- [transform-interpolation-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-006.html)
- [transform-interpolation-007.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-007.html)
- [transform-interpolation-inline-value.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-inline-value.html)
- [transform-interpolation-verify-reftests.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-interpolation-verify-reftests.html)
- [transform-matrix-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/transform-matrix-composition.html)
- [translate-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/animation/translate-interpolation.html)

### Box alignment geometry

Block content and out-of-flow boxes can use different alignment offsets or dimensions. Use the alignment container’s writing mode, available space and baseline when placing aligned blocks and absolutely positioned children.

- [align-self-static-position-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/align-self-static-position-002.html)
- [default-overflow-with-scroll.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/default-overflow-with-scroll.html)
- [safe-align-self-htb.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/abspos/safe-align-self-htb.html)
- [justify-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/animation/justify-no-interpolation.html)
- [row-gap-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/animation/row-gap-interpolation.html)
- [align-content-block-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-block-002.html)
- [align-content-block-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-block-003.html)
- [align-content-block-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-block-005.html)
- [align-content-block-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-block-008.html)
- [align-content-block-display-coverage.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-block-display-coverage.html)
- [align-content-table-cell-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-table-cell-004.html)
- [align-content-table-cell.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/align-content-table-cell.html)
- [justify-self-auto-margins-1.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/blocks/justify-self-auto-margins-1.html)
- [parse-justify-items-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/default-alignment/parse-justify-items-006.html)
- [space-evenly-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/distribution-values/space-evenly-001.html)

### Contained intrinsic sizing

Contained sizes can differ on controls, scrolling boxes and animated fallback values. Resolve containment fallbacks for controls, scrolling boxes and intrinsic grid contributions. Preserve paired fallbacks and auto markers in composition.

- [contain-intrinsic-size-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/animation/contain-intrinsic-size-interpolation.html)
- [contain-intrinsic-size-022.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/contain-intrinsic-size-022.html)
- [contain-intrinsic-size-029.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/contain-intrinsic-size-029.html)
- [contain-intrinsic-size-030.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/contain-intrinsic-size-030.html)
- [contain-intrinsic-size-032.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/contain-intrinsic-size-032.html)

### Top-layer rendering

The overlay property, dialog backdrops and discrete changes to top-layer membership have incomplete support. Maintain the document top layer and its UA overlay value through dialog and popover opening, closing, discrete animation, and backdrop style generation.

- [overlay-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/overlay/animation/overlay-interpolation.html)
- [overlay-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/overlay/overlay-invalid.html)
- [overlay-user-agent-rules.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/overlay/overlay-user-agent-rules.html)
- [sticky-dialog.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky-dialog.html)

### Filter function animation

Some filter keyframes produce a different sampled list, particularly when an endpoint is inherited, neutral or context-dependent. Resolve keyframe lists, currentColor, SVG URL references and mixed-unit filter operations at sampling time before serializing the result in the filter expression and composition code.

- [backdrop-filter-interpolation-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/backdrop-filter-interpolation-001.html)
- [backdrop-filter-interpolation-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/backdrop-filter-interpolation-004.html)
- [color-interpolation-filters-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/color-interpolation-filters-no-interpolation.html)
- [filter-interpolation-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/filter-interpolation-001.html)
- [filter-interpolation-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/filter-interpolation-002.html)
- [filter-interpolation-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/animation/filter-interpolation-004.html)

### Intrinsic flex sizes

Automatic minimums, fractional flex factors, replaced content and nested flex containers can produce different main or cross sizes. Carry automatic minimums, aspect ratios, fractional flex factors and definite cross sizes through flex-basis measurement and distribution during layout.

- [balance-flex-grow.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/balance/balance-flex-grow.html)
- [flex-aspect-ratio-img-column-011.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-aspect-ratio-img-column-011.html)
- [flex-aspect-ratio-img-column-017.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-aspect-ratio-img-column-017.html)
- [flex-basis-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-basis-001.html)
- [flex-basis-009.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-basis-009.html)
- [flex-factor-less-than-one.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-factor-less-than-one.html)
- [flex-grow-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-grow-002.html)
- [flex-item-compressible-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-item-compressible-001.html)
- [flex-item-contains-strict.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-item-contains-strict.html)
- [flex-minimum-height-flex-items-031.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-minimum-height-flex-items-031.html)
- [flex-shrink-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flex-shrink-001.html)
- [flexbox_flex-basis.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flexbox_flex-basis.html)
- [hittest-overlapping-order.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/hittest-overlapping-order.html)
- [image-as-flexitem-size-001v.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/image-as-flexitem-size-001v.html)
- [image-as-flexitem-size-005v.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/image-as-flexitem-size-005v.html)
- [image-as-flexitem-size-007.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/image-as-flexitem-size-007.html)
- [row-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/intrinsic-size/row-008.html)
- [percentage-size-quirks-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/percentage-size-quirks-004.html)
- [radiobutton-min-size.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/radiobutton-min-size.html)

### Alignment baselines

First and last baselines of orthogonal or spanning items can affect track size, overflow and cross-axis alignment differently. Add a last baseline alongside first_baselines in Taffy LayoutOutput. Propagate both from inline descendants, clamp the relevant baseline at the overflow edge, and group grid items by first or last alignment during track sizing.

- [synthesized-baseline-flexbox-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/baseline-rules/synthesized-baseline-flexbox-001.html)
- [align-items-baseline-vert-rl-column-horz-grid-item.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/align-items-baseline-vert-rl-column-horz-grid-item.html)
- [grid-align-baseline-grid-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-align-baseline-grid-003.html)
- [grid-align-baseline-overflow-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-align-baseline-overflow-001.html)
- [grid-column-axis-self-baseline-synthesized-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-column-axis-self-baseline-synthesized-001.html)
- [grid-column-axis-self-baseline-synthesized-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-column-axis-self-baseline-synthesized-004.html)
- [baseline-alignment-affects-intrinsic-size-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/layout-algorithm/baseline-alignment-affects-intrinsic-size-002.html)

### Aspect ratio values and interpolation

An aspect ratio can lose its pair of components or report an incorrect sampled value. Resolve CSS-wide and calculated preferred ratios, degenerate keyframes and replacements against their containing box.

- [aspect-ratio-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/animation/aspect-ratio-interpolation.html)

### Stylesheets and CSS rules

CSSRule subclasses, stylesheet enablement and loading, and MediaList mutation have missing or different observable behavior. Implement stylesheet load and disabled state, typed CSSRule subclasses, rule ownership, media-list mutation and serialization in CSSOM.

- [CSSCounterStyleRule.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/CSSCounterStyleRule.html)
- [CSSStyleRule.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/CSSStyleRule.html)
- [HTMLLinkElement-disabled-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/HTMLLinkElement-disabled-001.html)
- [HTMLLinkElement-disabled-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/HTMLLinkElement-disabled-002.html)
- [HTMLStyleElement-load-event.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/HTMLStyleElement-load-event.html)
- [cssimportrule.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/cssimportrule.html)
- [cssom-pagerule.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/cssom-pagerule.html)
- [medialist-interfaces-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/medialist-interfaces-001.html)
- [medialist-interfaces-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/medialist-interfaces-002.html)
- [medialist-interfaces-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/medialist-interfaces-004.html)

### Positioned box geometry

Used offsets can differ for positioned inline containers, fixed boxes and automatic margins. Resolve inline containing blocks, auto insets, margins and fixed-position coordinates from one containing rectangle during layout and expose the used offsets in CSSOM.

- [position-absolute-fieldset.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-fieldset.html)
- [position-absolute-in-inline-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-in-inline-001.html)
- [position-absolute-in-inline-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-in-inline-002.html)
- [position-absolute-margin-auto-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-margin-auto-001.html)
- [position-absolute-table-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-table-001.html)
- [position-relative-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-relative-001.html)
- [position-relative-015.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-relative-015.html)
- [position-relative-016.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-relative-016.html)
- [inline-level-absolute-in-block-level-context-009.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/static-position/inline-level-absolute-in-block-level-context-009.html)
- [inline-level-absolute-in-block-level-context-014.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/static-position/inline-level-absolute-in-block-level-context-014.html)
- [getComputedStyle-insets-fixed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-insets-fixed.html)
- [getComputedStyle-insets-relpos-inline.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-insets-relpos-inline.html)

### Sizing declarations

Some sizing keywords and arithmetic expressions have different acceptance or resolved serialization. Validate sizing keywords and math in each sizing grammar, preserve them through the cascade and serialize their used values in CSSOM.

- [height-valid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/height-valid.html)
- [max-height-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/max-height-computed.html)
- [max-height-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/max-height-invalid.html)
- [max-height-valid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/max-height-valid.html)
- [max-width-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/max-width-invalid.html)
- [min-height-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/min-height-invalid.html)
- [min-width-valid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/min-width-valid.html)
- [width-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/width-invalid.html)
- [width-valid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/parsing/width-valid.html)

### Intrinsic grid sizes and alignment

Some intrinsic track sizes, gaps, percentage margins and alignment results differ from Chromium. Resolve track contributions, alignment, percentage gaps and auto margins against definite grid area sizes during layout and computed-style serialization.

- [grid-align.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-align.html)
- [grid-alignment-style-changes-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-alignment-style-changes-002.html)
- [grid-content-alignment-and-self-alignment-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-content-alignment-and-self-alignment-002.html)
- [grid-computed-value-display-floated-items-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-model/grid-computed-value-display-floated-items-001.html)
- [grid-gutters-and-tracks-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-model/grid-gutters-and-tracks-001.html)
- [grid-template-columns-mixed-calc.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/grid-template-columns-mixed-calc.html)
- [grid-content-distribution-must-account-for-track-sizing-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/layout-algorithm/grid-content-distribution-must-account-for-track-sizing-002.html)
- [auto-track-sizing-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/subgrid/auto-track-sizing-004.html)
- [standalone-axis-size-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/subgrid/standalone-axis-size-003.html)

### Positioned declarations and interpolation

Some inset, positioning and stacking values differ in validity, inheritance or animation sampling. Validate positioned declarations and preserve CSS-wide keywords, logical insets and auto through sampling and used-value serialization.

- [right-composition.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/animations/right-composition.html)
- [inset-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/parsing/inset-computed.html)
- [inset-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/parsing/inset-invalid.html)
- [z-index-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/parsing/z-index-invalid.html)
- [z-index-positioned-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/parsing/z-index-positioned-computed.html)

### CSS declarations and supports

Declaration enumeration, shorthand reconstruction, custom properties and supports queries have remaining differences. Enumerate supported declaration names, serialize CSS-wide and custom values, and enforce property presence, token and priority rules in CSSStyleDeclaration and CSS.supports.

- [CSS-supports.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/CSS-supports.html)
- [cssom-getPropertyValue-common-checks.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/cssom-getPropertyValue-common-checks.html)
- [cssstyledeclaration-csstext.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/cssstyledeclaration-csstext.html)
- [cssstyledeclaration-nested.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/cssstyledeclaration-nested.html)
- [escape.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/escape.html)
- [getComputedStyle-calc.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-calc.html)
- [getComputedStyle-property-order.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-property-order.html)
- [getComputedStyle-visibility-unset.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-visibility-unset.html)
- [serialize-custom-props.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/serialize-custom-props.html)
- [style-set-cssText.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/style-set-cssText.html)
- [style-set-property.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/style-set-property.html)
- [variable-names.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/variable-names.html)

### Gap declarations

Equal row and column gaps, legacy grid aliases and some percentage gaps have different serialization. Expand the row and column gaps, validate each component’s length or percentage and reconstruct both standard and legacy shorthands in CSSOM.

- [gap-parsing-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/gaps/gap-parsing-002.html)
- [grid-column-gap-parsing-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/gaps/grid-column-gap-parsing-001.html)
- [grid-row-gap-parsing-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/gaps/grid-row-gap-parsing-001.html)

### Flex declarations

Some flex input values are accepted or serialized differently, and some computed flex properties are missing. Validate the flex and flex-flow grammars atomically, retain their longhands, and expose supported computed properties in CSSStyleDeclaration.

- [flex-line-count-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/balance/flex-line-count-computed.html)
- [flex-basis-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/parsing/flex-basis-invalid.html)
- [flex-flow-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/parsing/flex-flow-invalid.html)
- [flex-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/parsing/flex-invalid.html)
- [flex-wrap-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/parsing/flex-wrap-invalid.html)

### Alignment declarations

Some alignment longhands and shorthand pairs serialize differently in inherited or computed declarations. Retain alignment syntax through shorthand parsing, explicit inheritance and computed longhand serialization.

- [column-gap-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/parsing/column-gap-computed.html)
- [grid-gap-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/parsing/grid-gap-computed.html)
- [grid-gap-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/parsing/grid-gap-invalid.html)
- [grid-gap-shorthand.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/parsing/grid-gap-shorthand.html)
- [grid-row-gap-valid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-align/parsing/grid-row-gap-valid.html)

### Transform declarations

Some transform declarations with typed math, axis vectors and depth serialize differently from Chromium. Retain typed math and relative axes/depth through specified, computed and used values during style resolution.

- [scale-parsing-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/parsing/scale-parsing-computed.html)
- [translate-getComputedStyle.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/translate-getComputedStyle.html)

### Absolute children of flex containers

The static position of absolute children in a flex container can use the wrong alignment or edge. Resolve flex alignment into a two-axis static position for out-of-flow children using the containing block and writing mode.

- [flex-abspos-staticpos-justify-content-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/abspos/flex-abspos-staticpos-justify-content-004.html)
- [dynamic-grid-flex-abspos.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/dynamic-grid-flex-abspos.html)

### Absolute grid positioning

Some absolutely positioned grid descendants have different containing edges, static positions or used margins. Use the resolved grid area in both axes for the static position, insets and margins of positioned grid descendants during layout.

- [grid-column-axis-alignment-positioned-items-009.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-column-axis-alignment-positioned-items-009.html)
- [grid-row-axis-alignment-positioned-items-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-row-axis-alignment-positioned-items-001.html)
- [grid-row-axis-alignment-positioned-items-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-row-axis-alignment-positioned-items-008.html)
- [grid-row-axis-alignment-positioned-items-014.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/alignment/grid-row-axis-alignment-positioned-items-014.html)

### 3D geometry and hit testing

Overlapping projected quads, non-transformable inline boxes and ancestors that flatten a 3D context can produce different bounds or a different hit target. Apply transform reference boxes, grouping properties and ancestor flattening to projected quads and front-to-back hit ordering during layout and hit testing.

- [3d-point-mapping-overlapping.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/3d-point-mapping-overlapping.html)
- [3d-point-mapping-preserve-3d.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/3d-point-mapping-preserve-3d.html)
- [perspective-origin-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/perspective-origin-001.html)
- [preserve-3d-flat-grouping-properties.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/preserve-3d-flat-grouping-properties.html)
- [transform-hit-testing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-transforms/transform-hit-testing.html)

### Sticky positioning

Nested sticky boxes and overconstrained scrollport edges can give different viewport coordinates. Compute sticky constraints in the scroll container’s writing mode and compose nested offsets before geometry and hit testing.

- [position-sticky-bottom-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky/position-sticky-bottom-006.html)
- [position-sticky-horizontal-rtl-overconstrained.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky/position-sticky-horizontal-rtl-overconstrained.html)
- [position-sticky-nested-right.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky/position-sticky-nested-right.html)
- [position-sticky-right.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky/position-sticky-right.html)
- [position-sticky-top-and-bottom-overconstrained.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/sticky/position-sticky-top-and-bottom-overconstrained.html)

### Discrete compositing transitions

A discrete isolation transition from its initial value can switch before the halfway point. Capture the used isolation and blending keywords when starting a discrete transition and preserve its before-change keyword until the computed switch point.

- [isolation-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/compositing/isolation/animation/isolation-no-interpolation.html)

### CSS color values

System colors and computed color spaces can serialize differently from Chromium. Preserve the computed color space and system color identity in the shared color parser and CSSOM serializer.

- [getComputedStyle-resolved-colors.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-resolved-colors.html)

### Computed styles of pseudo-elements

Generated, ungenerated and native-control pseudo-elements can still report different resolved values and property lists. Resolve supported pseudo-element selectors and inherit their computed styles and used lengths, including when they produce no layout box.

- [flexbox-with-pseudo-elements-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-flexbox/flexbox-with-pseudo-elements-003.html)
- [backdrop-inherit-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/backdrop-inherit-computed.html)
- [getComputedStyle-pseudo.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/getComputedStyle-pseudo.html)

### Remembered intrinsic sizes

Skipped content can use its declared fallback instead of the last remembered intrinsic size. Remember the last eligible content box for content-visibility auto. Reuse that size when its contents are skipped and clear it when the property changes.

- [auto-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/auto-005.html)
- [auto-011.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/auto-011.html)
- [auto-015.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/contain-intrinsic-size/auto-015.html)

### Grid declarations and shorthands

Certain named lines, implicit tracks and area shorthands still differ in validation or declaration round trips. Parse full explicit and implicit grids into longhands including names, repetitions and area strings. Reconstruct grid and grid-template only when all longhands round-trip.

- [grid-row-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-grid/parsing/grid-row-invalid.html)

### Background position shorthands

Setting a background-position longhand can leave shorthand serialization inconsistent with its layer lists. Reconstruct background position from its horizontal and vertical layer lists.

- [style-background-position-longhands.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/style-background-position-longhands.html)

### Caret hit testing

Caret hit testing in a flex container can return a different text position. Map a viewport point to the nearest positioned text fragment and expose its DOM offset.

- [caretPositionFromPoint-in-flex-container.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/caretPositionFromPoint-in-flex-container.html)

### SVG filter declarations

SVG filter presentation properties have differences in value acceptance, inheritance and color serialization. Validate SVG presentation declarations and propagate currentColor and color-interpolation-filters to the primitives, then serialize the computed value.

- [inheritance.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/inheritance.html)

### Stacking contexts and clipping

Isolated or grouped descendants can stack or clip in a different order. Create an isolated stacking context for grouping effects and order its descendants consistently for paint and hit testing.

- [isolation-establishes-stacking-context.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/compositing/isolation/isolation-establishes-stacking-context.html)
- [mix-blend-mode-plus-lighter-svg-basic.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/compositing/mix-blend-mode/mix-blend-mode-plus-lighter-svg-basic.html)

### Filter rasterization

Filter regions and complex SVG primitive graphs can produce different pixels. Resolve each supported filter primitive against the painted source and apply the region, coordinate system and color space to the resulting pixels.

- [filter-cb-abspos-inline-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/filter-cb-abspos-inline-001.html)
- [svg-shorthand-drop-shadow-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/filter-effects/svg-shorthand-drop-shadow-001.html)

### Canvas compositing

The clear compositing operation can read back as source-over. Add the missing Porter–Duff operation to the canvas property setter and to its compositing operation.

- [canvas-composite-modes.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/compositing/canvas-composite-modes.html)

### Font shorthands

Some font shorthand values and their longhand declarations serialize differently from Chromium. Serialize font longhands and check whether their current values and priorities can round-trip through the shorthand.

- [style-font-shorthand.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/cssom/style-font-shorthand.html)

## Rust style helpers

`obscura_render::style::specified_value(name, value)` returns the CSSOM spelling of a supported transform, filter or layout declaration. `style::expand_layout_shorthand(name, value)` returns the ordered longhands of a grid template, placement alignment or contained intrinsic size. `style::serialize_grid(values)` reconstructs the grid shorthand from its longhands when they can round-trip.

Use `obscura_render::style::specified_image_value(name, value)` for specified CSSOM validation and serialization. It returns `Option<String>`. `style::image_shorthand_components(name, value)` expands background, mask and border-image declarations into an `Option<BTreeMap<&'static str, String>>`. Computed values use the element’s font, color, used color scheme, viewport and base URL.

`obscura_render::css::sample_animation_easing(value, progress, before)` samples a CSS timing function. Invalid values return `None`. The before flag selects the boundary value for a step. `AnimationTimelineState::register_waapi_with_easing` forwards the timing function to the document timeline’s registered effect. The composition module reads, combines and applies image and shape values. The public gradient enum retains its fields. Internally, the shape outline carries the command sequence used by both sampling and painting.

The before-change style is retained when the cascade changes, including changes through CSSOM and generated boxes. Some properties still give different transition and keyframe results. Outline color and offset need composition entries. Transform lists that reduce to a planar matrix can serialize as a 3D matrix. The transform parser also discards the axis of a zero skew. A transition from `skewX(0deg) rotate(0deg)` to `skewY(0deg) rotate(360deg)` therefore rotates through 180 degrees at halfway. Preserving the skew functions lets matrix interpolation start at the first mismatched pair. [Skew and rotation interpolation](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-transforms/animation/transform-interpolation-verify-reftests.html) Padding can retain an earlier longhand when a shorthand sets an initial or inherited value. The matrix result also reproduces through Web Animations. The padding result reproduces with transitions disabled. None of the 37 seek-driven pages authors a CSS transition. [Outline color](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-ui/animation/outline-color-interpolation.html) · [Transform lists](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-transforms/animation/list-interpolation.html) · [Padding](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-box/animation/padding-interpolation.html)

### CSS color values

`obscura_render::color::CssColor` represents a CSS color with its color space and missing channels. `CssColor::parse(value, dark_scheme, current_color)` returns an optional color. `channels()` returns its interpolation space and four optional components, including alpha. A missing component remains `None`. `to_css()` serializes its computed value. Use `interpolate(other, space, hue_direction, progress)` for a single premultiplied sample and `interpolator(other, space, hue_direction)` for repeated samples of the same endpoints. `InterpolationSpace::parse()` accepts predefined spaces including linear Display P3. `to_rgba8()` returns unpremultiplied sRGB bytes for an eight-bit paint target. Foreground and background colors, border and outline colors, gradient stops, shadows, drop-shadow filters, canvas styles and SVG paint share this representation or use its paint conversion.

`render-repros/css-color-spaces.html` paints four swatches using inherited Display P3, premultiplied transparent red, relative sRGB and Lab.

### Color, font and text conformance

The following differences were observed against Chrome on the same web-platform-tests files. The frequency column counts authored syntax in 37 seek-driven reference pages and in their three model-authored examples. It does not count engine defaults or dynamically constructed strings.

| Difference | Scope of the remaining change | Pages / examples | Reproductions |
|---|---|---|---|
| List markers and generated content can expose both images in a light-dark() value. | Resolve list-style-image and content against the used color scheme through the shared image value implementation. | 0/37 and 0/3 (advanced colors) | [light-dark-image](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-color/light-dark-image.html) |

### Inline text and ruby rendering

| Feature | Visible difference | Reference test |
|---|---|---|
| Initial letters in vertical text and columns | A raised or dropped letter can reserve the wrong area in neighbouring vertical lines or across a column break. | [Initial-letter-breaking-vrl.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-inline/initial-letter/Initial-letter-breaking-vrl.html) |
| Ruby line breaking | The bases and annotations form one unbreakable row in cases where Chrome can break between base characters. | [basic.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ruby/break-within-bases/basic.html) |
| Ruby baseline | A ruby base with zero line height can sit above the surrounding text baseline. The horizontal offsets for start, center and space-between match in this example. | [ruby-align-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ruby/ruby-align-001.html) |
| First-letter position after an inside marker | A styled first letter can start at the list-item edge when Chrome places it after the marker text. | [first-letter-skip-marker.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-pseudo/first-letter-skip-marker.html) |
| First-line painting | The background of a first line can stop before an inside list marker. | [first-line-and-marker.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-pseudo/first-line-and-marker.html) |
| Discretionary hyphens | At a break in joining script, a custom hyphen and adjacent glyphs can have different shapes and positions. | [hyphenate-character-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text/hyphens/hyphenate-character-005.html) |
| Automatic hyphenation | The line breaker has no language dictionary for automatic hyphens. English words can remain on one line where Chrome chooses a dictionary break. | [hyphens-punctuation-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text/hyphens/hyphens-punctuation-001.html) |
| Shaping at inline boundaries | An inline box boundary can interrupt or preserve joining differently when its edges or baseline change. | [boundary-shaping-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text/boundary-shaping/boundary-shaping-006.html) |

### Font render parameters

Text follows Chrome's font render parameters on Linux. A face found through fontconfig takes fontconfig's `antialias`, `autohint`, `hinting` and `hintstyle` for its family and pixel size. A web font, or a face found by character fallback, takes the renderer defaults with full hinting, the headless default. Slight or no hinting gives subpixel glyph origins in quarter pixels and unrounded advances. Medium hinting gives whole-pixel advances with unrounded kerning. Full hinting gives whole-pixel origins, advances and kerning. In HTML, `text-rendering: geometricPrecision` uses unhinted outlines and subpixel advances for installed faces with antialiasing enabled and for downloaded fonts without an antialiasing preference. [Installed and web fonts](../render-repros/text-font-render-paths.html) · [Geometric text rendering](../render-repros/text-geometric-precision.html)

| Difference | Scope of the remaining change | Reproduction |
|---|---|---|
| fontconfig `rgba` (subpixel rendering) draws colour-fringed LCD glyphs in Chrome; the engine draws grayscale glyphs. | LCD mask rendering and blending in the glyph rasterizer and paint, about 150-300 lines. | `rgba=rgb` in fonts.conf |
| fontconfig `antialias=false` draws monochrome glyphs with strong hinting in Chrome; the engine draws antialiased glyphs. | A monochrome mask path and strong hinting in the glyph rasterizer, about 80-150 lines. | `antialias=false` in fonts.conf |
| A device scale factor above 1 turns on subpixel positioning and linear advances for installed faces in Chrome. | Pass the device scale factor to the render parameters. | Screenshots at a scale factor of 2 |
| Rotated or skewed text is drawn unhinted by Chrome; the engine hints glyphs before the transform. | Choose the hinting from the device transform of the glyph. | `transform: rotate(10deg)` on text |
| Element boxes that shrink to their text (absolute or inline-block) round their width to whole pixels; Chrome keeps 1/64 px. Range and inline text rectangles keep 1/64 px. | Layout geometry in layout units instead of rounded pixels. | `getBoundingClientRect()` of an absolutely positioned span |
| Text painted as its own item, such as generated text with `background-clip: text`, starts at a whole-pixel box origin, so with subpixel positioning its glyphs can sit up to half a pixel from the same text painted in its line. | Inline box geometry in layout units instead of rounded pixels. | `.host::after{content:'Generated';background:linear-gradient(red,blue);background-clip:text;color:transparent}` under hintstyle slight |
| SVG `<text>` is shaped and drawn by the SVG renderer, which does not use these parameters. | Route SVG text through the HTML text engine. | `<text font-family="sans-serif">` in an inline SVG |

## CSS values, selectors and the object model

The renderer exposes the supported property names through `obscura_render::style::supported_property_names()`. `style::computed_property_names()` enumerates the names exposed by computed declarations. `style::computed_flow_aliases()` maps logical queries to physical values for each writing mode and direction. The registry identifies longhands and repeated Typed OM entries through `is_computed_longhand` and `is_repeated_typed_property`. `style::specified_math_value(property, value)` serializes typed arithmetic for a supported numeric property and returns `None` for invalid math. Other values pass to their property parser.

`style::resolve_intrinsic_size(property, css, intrinsic_px, length_px)` evaluates a `calc-size()` value. Both callbacks return `Option<f32>` in CSS pixels. The intrinsic callback measures the named keyword for the box and axis. The length callback resolves the resulting calculation with the same percentage basis. Either callback can return `None` while that basis is indefinite.

`obscura_render::css::discrete_media_feature(feature, media)` returns 1 or 0 for a boolean result, −1 for an unknown condition and −2 when a different feature evaluator must handle the input.

Each reproduction contains an assertion that Chrome passes and Obscura either fails or does not report.

| Area | Observed difference | Reproduction |
|---|---|---|
| Intrinsic layout | Transitions with intrinsic size endpoints can jump when the sampled calculation needs the layout box’s intrinsic contribution. | [interpolate-size-height-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/calc-size/animation/interpolate-size-height-interpolation.html) · [interpolate-size-which-value.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/calc-size/animation/interpolate-size-which-value.html) |
| Math and substitution | Some calculations with relative units or substitution during animation resolve at a different stage. | [signs-abs-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/signs-abs-computed.html) |
| Computed property enumeration | An XML element can enumerate fewer computed properties than Chromium. | [all-prop-initial-xml.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/all-prop-initial-xml.html) |
| Pseudo-element property restrictions | Some declarations on markers, first letters and first lines affect the wrong computed property or animation sample. | [marker-supported-properties-in-animation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-pseudo/parsing/marker-supported-properties-in-animation.html) |
| Declaration enumeration | Iteration over computed and specified declarations omits properties, so a script that iterates them can skip a cascade check entirely. | [all-prop-revert-layer.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/all-prop-revert-layer.html) |
| Typed values | Some compound values are reified as a different CSSStyleValue type, or accepted by a property with a different grammar. | [padding.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-typed-om/the-stylepropertymap/properties/padding.html) |
| Conditional declarations | Feature detection and declaration exposure disagree for some properties and values. | [conditional-CSSGroupingRule.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-conditional/js/conditional-CSSGroupingRule.html) |
| Pseudo-element rules | Computed pseudo-element styles can differ for highlight inheritance, selection backgrounds and generated content. | [highlight-pseudos-inheritance-computed-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-pseudo/highlight-cascade/highlight-pseudos-inheritance-computed-001.html) |
| Style scope | Scoped rules can match the wrong element after a subtree mutation or a change to a scope limit. | [scope-invalidation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/scope-invalidation.html) |
| Container conditions | Some container conditions use different font metrics, axes or pseudo-element containers during style resolution. | [container-units-typed-om.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-conditional/container-queries/container-units-typed-om.html) |
| Media features | Media query thresholds in ch and ic units use an estimate of the initial font's advance instead of its measured glyphs. A media query whose text contains an escaped code point at the end of input can serialize differently. | [relative-units-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/mediaqueries/relative-units-005.html), [mq-escaped-serialization.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/mediaqueries/mq-escaped-serialization.html) |
| Math operand validation | Conditional values and font-relative lengths can miss an invalidation when the queried style or selected font changes. | [if-invalidation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/if-invalidation.html) |
| Nested rules | Some nested rule mutations and grouping declarations change the CSSOM serialization or the resulting cascade. | [serialize-group-rules-with-decls.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-nesting/serialize-group-rules-with-decls.html) |
| View transition lifecycle | `PageSwapEvent` construction and active view-transition capture, event timing and animation have incomplete bindings. | [reveal-after-aborted-navigation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-view-transitions/navigation/reveal-after-aborted-navigation.html) |
| Scroll-state queries | Scroll-state container conditions can fail the initial support check before the query test registers its assertions. | [at-container-scrollable-parsing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-conditional/container-queries/scroll-state/at-container-scrollable-parsing.html) |
| Custom property substitution | Some declarations with variable references yield a different token sequence or inherited computed value. | [test_variable_legal_values.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-variables/test_variable_legal_values.html) |
| Registered list sampling | Some list-valued custom property transitions have different samples, especially for mismatched endpoints. | [custom-property-transition-mismatched-list.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-properties-values-api/animation/custom-property-transition-mismatched-list.html) |
| Selector matching | Selector serialization or matching can differ at shadow and document boundaries. | [focus-in-focus-event-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/selectors/focus-in-focus-event-001.html) |
| Registration | Computed registered values can differ when registration, inheritance or a referenced custom property changes. | [at-property.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-properties-values-api/at-property.html) |
| Color and font declarations | The typed declaration map can reject a CSS-wide keyword for unicode-bidi. Some font and color declarations also fail typed validation. | [unicode-bidi.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-typed-om/the-stylepropertymap/properties/unicode-bidi.html) |
| Animation sampling | An animation endpoint containing a custom property or a calculated value can remain at an endpoint at intermediate progress. | [variables-animation-math-functions.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-variables/variables-animation-math-functions.html) |
| Layer and origin rollback | A logical property can lose its preceding value after `revert`. Import rules with a supports condition can serialize differently. | [Logical rollback](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/revert-val-005.html) · [Conditional imports](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/parsing/supports-import-parsing.html) |
| Variable cycles and rollback | Cyclic variable references and CSS-wide keywords in fallback expressions can select a different inherited or initial value. | [variable-cycles.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-variables/variable-cycles.html) |
| Grid and positional declarations | Some grid track and positional declarations accept incompatible dimensions or expose different computed values. | [grid-template-columns-rows.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-typed-om/the-stylepropertymap/properties/grid-template-columns-rows.html) |
| Counter declarations | Counter declarations can accept numeric dimensions where a name or integer is required. | [counter-set.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-typed-om/the-stylepropertymap/properties/counter-set.html) |
| Harness prerequisites | The layered import test times out before completing its order checks. The recorded assertion does not distinguish stylesheet loading from harness scheduling. | [layer-import.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/layer-import.html) |
| Text fragments | A first-letter range next to punctuation can have a measured width of 80px where Chromium measures 48px. | [first-letter-punctuation-and-space.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-pseudo/first-letter-punctuation-and-space.html) |
| Transition declarations | The `transition-property` grammar can accept a dimension in a typed declaration. | [transition-property.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-typed-om/the-stylepropertymap/properties/transition-property.html) |
| SVG presentation attributes | An SVG `stroke-width` presentation attribute that references a custom property can return an empty computed value. | [variable-presentation-attribute.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-variables/variable-presentation-attribute.html) |
| View transition CSSOM | `CSSViewTransitionRule` is unavailable. Some view-transition class declarations differ during validation. | [at-rule-cssom.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-view-transitions/navigation/at-rule-cssom.html) |
| Layer imports | A valid import qualified with a cascade layer can be absent from the CSSOM rule list. | [layer-import-parsing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/parsing/layer-import-parsing.html) |
| Attribute substitution | Typed `attr()` can leave a preceding declaration in effect after substitution fails. CSS-wide keywords in fallback arguments also differ. | [attr-css-wide-keywords.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/attr-css-wide-keywords.html) |

### Pixel reproductions

| Observed difference | Reproduction |
|---|---|
| An empty generated inline string can introduce a line box. An invalid `attr()` fallback that suppresses the pseudo can therefore shift the following text. | [Untyped attribute fallback](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-values/attr-notype-fallback.html) |
| A percentage in a calculated minimum or maximum width can change a float's intrinsic contribution. | [Minimum width](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-values/calc-min-width-block-intrinsic-1.html) · [Maximum width](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-values/calc-max-width-block-intrinsic-1.html) |
| An embedded CDATA stylesheet can be lost during XHTML navigation. This changes the reference rendering for cascade rollback and integer rounding. | [Layer rollback](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/revert-layer-001.html) · [Calculated stacking order](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-values/calc-positive-fraction-001.html) |
| A linked data-URL stylesheet can be missing from the cascade, including when two sheets apply at different layer priorities. | [Layered stylesheets](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/layer-stylesheet-sharing.html) · [Important declarations](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/layer-stylesheet-sharing-important.html) |
| Resetting all properties can expose different font metrics, bidirectional text order or visited-link colors. An absolutely positioned box can be placed below its intended static position when its siblings inherit inline display. | [Initial family](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/all-prop-initial-color.html) · [Bidi](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/all-prop-001.html) · [Visited links](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/all-prop-initial-visited.html) · [Inherited display](https://github.com/web-platform-tests/wpt/blob/03f14d478/css/css-cascade/all-prop-002.html) |

## HTML rendering and native controls

| Behavior | Owning implementation and estimated change | Corpus source mentions | Reproduction |
|---|---|---|---|
| A native text input can shrink below its normal line height. List boxes can render hidden options or omit option styling, and textarea scrollbars can affect intrinsic width. | Select/listbox and text entry intrinsic measurement and internal text drawing in render/dom, inline and paint, 3 modules, 170–320 lines. | 0/34 form controls | [select-4-option-optgroup-display-none.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-display/select-4-option-optgroup-display-none.html) · [fit-content-textarea-with-scrollbar.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-overflow/fit-content-textarea-with-scrollbar.html) · [listbox-option-display-contents.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/bindings/the-select-element-0/listbox-option-display-contents.html) · [input-line-height.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/form-controls/input-line-height.html) · [text-transform.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/form-controls/text-transform.html) |
| Figure margins, relative boldness, list type markers and the physical alignment of fixed-width block children can differ. | List marker type/formatting, relative boldness, figure margins and physical block alignment in render/style, html_hints, layout and paint, 4–6 modules, 80–180 lines. | figure 0/34, bold 1/34, list type 0/34, align 0/34 | [div-align.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/flow-content-0/div-align.html) · [figure.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/flow-content-0/figure.html) · [li-type-supported.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/lists/li-type-supported.html) · [ol-type-supported.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/lists/ol-type-supported.html) · [ul-type-supported.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/lists/ul-type-supported.html) · [b-strong-styles.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/phrasing-content-0/b-strong-styles.html) |
| Cell widths, nowrap handling and the height of a table row can differ from Chromium. | Intrinsic cell widths, nowrap and row height in table layout, 2 modules, 100–210 lines. | 0/34 tables | [table-cell-nowrap-with-fixed-width.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-cell-nowrap-with-fixed-width.html) · [table-cell-width-s.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-cell-width-s.html) · [table-cell-width.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-cell-width.html) · [table-row-height.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-row-height.html) |
| Table borders and transformed rows can paint at different positions. | Table border painting and row stacking contexts in table layout and paint, 2 modules, 75–155 lines. | 0/34 tables | [table-border-1.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-border-1.html) · [tr-transform-and-will-change.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/tr-transform-and-will-change.html) |
| A positioned descendant of a native list box can leave small color differences in the painted text. | Check glyph-mask blending and resolve absolute option descendants in render/inline, paint and control layout, 3 modules, 40–95 lines. | 0/34 form controls | [listbox-abspos-descendant.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/bindings/the-select-element-0/listbox-abspos-descendant.html) |

## Reference rendering differences

| Behavior | Change and estimated size | Corpus source mentions | Reproduction |
|---|---|---:|---|
| A reverted background can become transparent when it should reveal a declaration from an earlier cascade layer. | Layer-aware declaration selection and inline cascade in css.rs, 2 modules, 80–160 lines. | 0/34 | [revert-layer-005.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/revert-layer-005.html) [revert-layer-009.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/revert-layer-009.html) [revert-layer-012.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/revert-layer-012.html) |
| An absolutely positioned box with two automatic sizes can lose its block size after its contents determine the inline size. | Absolute-child measurement in Taffy block layout, 1 module, 20–45 lines. | 0/34 | [abspos-007.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-sizing/aspect-ratio/abspos-007.html) |
| An attribute value with an undeclared CSS namespace prefix can produce a different fallback color. | Attribute substitution and invalid-at-computed-value handling in the CSS value resolver, 2 modules, 45–90 lines. | 0/34 | [attr-namespace-non-existing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-values/attr-namespace-non-existing.html) |
| Column rows with a specified column height, a gap or a spanning descendant can leave gaps in the painted area. | Column row construction and spanner placement in dom.rs, 2 layout functions, 160–300 lines. | 0/34 | [column-height-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-006.html) [column-height-012.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-012.html) [column-height-013.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-013.html) [column-height-018.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-018.html) [column-height-021.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-021.html) [column-height-022.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-022.html) |
| Center self-alignment on an absolutely positioned box can use too much available space. | Static-position rectangle and alignment in absolute layout, 2 modules, 60–110 lines. | 0/34 | [position-absolute-center-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-position/position-absolute-center-001.html) |
| A relatively positioned table caption can use the wrong containing block. | Table-wrapper geometry and positioned captions, 2 layout functions, 35–75 lines. | 0/34 | [caption-relative-positioning.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-tables/caption-relative-positioning.html) |
| An inherited outline offset can use the child font size in place of the computed parent length. | Computed outline length and inheritance in style and layout, 2 modules, 25–60 lines. | 0/34 | [outline-010.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/outline-010.html) |
| A block nested in an inline can fragment differently when a forced column break starts a parallel flow. | Fragmentation in inline and multicolumn layout, 2 modules, 90–180 lines. | 0/34 | [block-in-inline-000.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/block-in-inline-000.html) |
| Antialiased green glyphs on an identical green background can darken the green channel by one unit. | Glyph coverage compositing in inline.rs and paint.rs, 2 modules, 15–45 lines. | 0/34 | [revert-val-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/revert-val-002.html) [unset-val-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/unset-val-001.html) [import-conditional-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-cascade/import-conditional-001.html) |

## DOM documents, ranges and events

The corpus column counts the seek-driven pages whose source mentions the related markup or API. The estimated lines include regression coverage.

| Behavior | Change and estimated size | Corpus pages | Reproduction |
|---|---|---:|---|
| Element and ShadowRoot can omit customElementRegistry. Initializing a subtree with a scoped registry can miss upgrades or use a different registry during construction. | Element and ShadowRoot registry associations, fragment construction and CustomElementRegistry.initialize, 3 modules, 180–330 lines. | 0/34 | [element-mutation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/registries/element-mutation.html) |
| Hit testing over a shadow descendant can return the document element or expose an element outside the queried tree. | Hit test result and DocumentOrShadowRoot tree-scope projection, 2 modules, 80–160 lines. | 0/34 | [DocumentOrShadowRoot-prototype-elementFromPoint.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/DocumentOrShadowRoot-prototype-elementFromPoint.html) |
| Manual assignment, nested fallback and delivery of slotchange differ when assigned nodes move or disconnect. | Native slot assignment and JS slotchange delivery, 2 modules, 120–260 lines. | 0/34 | [imperative-slot-api-slotchange.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/imperative-slot-api-slotchange.html) |
| Some event constructors, legacy fields, listener error delivery and transitions across realms can have different values or ordering. | Event subclasses, EventTarget bindings and dispatch, 2 modules, 180–350 lines. | 0/34 | [synthetic-events-cancelable.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/events/non-cancelable-when-passive/synthetic-events-cancelable.html) |
| Changes to a custom control or disabled ancestor can miss form callbacks. ElementInternals.shadowRoot can expose the wrong state during construction. | ElementInternals and form ownership and disabledness updates, 3 modules, 150–300 lines. | 0/34 | [form-disabled-callback.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/form-associated/form-disabled-callback.html) |
| Scroll completion and prefixed animation and transition event delivery can differ. | Scroll completion scheduler, animation events and dispatch, 3 modules, 100–220 lines. | 0/34 | [scrollend-fires-to-text-input.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/events/scrolling/scrollend-fires-to-text-input.html) |
| Collections, form ownership and script access can traverse the wrong tree scope. | Document and shadow-root query and ownership hooks, 2 modules, 100–220 lines. | 0/34 | [Document-prototype-currentScript.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/Document-prototype-currentScript.html) |
| Construction and connection ordering can differ during parsing, adoption, range insertion and attribute reflection. | CustomElementRegistry, mutation reactions and CSSStyleDeclaration callbacks, 3 modules, 140–300 lines. | 0/34 | [HTMLOutputElement.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/reactions/HTMLOutputElement.html) |
| Some synthetic clicks can leave a form, link or input with a different activation or event sequence. | Click dispatch and form or link activation, 2 modules, 70–160 lines. | 0/34 | [Event-dispatch-single-activation-behavior.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/events/Event-dispatch-single-activation-behavior.html) |
| Changing a namespaced attribute can affect inline style, slot assignment, form state or frame navigation as though it had no namespace. | DOM attribute mutation hooks in Node bindings and native tree, 2 modules, 65–150 lines. | 0/34 | [namespaced-attribute-mutations.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/namespaced-attribute-mutations.html) |
| Byte-order marks and parent document fallback can select the wrong decoder or expose the wrong characterSet on a frame document. | Navigation byte decoder and frame document encoding, 2 modules, 80–170 lines. | 0/34 | [utf-32-from-win1252.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/encoding/utf-32-from-win1252.html) |
| CSS property assignment can produce the wrong style text or omit attributeChangedCallback. | CSSStyleDeclaration mutation and attribute change delivery, 2 modules, 45–110 lines. | 0/34 | [CSSStyleDeclaration.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/reactions/CSSStyleDeclaration.html) |
| Fragment navigation or scroll restoration can leave the shadow scroll container at its initial offset. | Fragment target lookup and scroll restoration, 2 modules, 80–170 lines. | 0/34 | [scroll-to-the-fragment-in-shadow-tree.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/scroll-to-the-fragment-in-shadow-tree.html) |
| Parser-time slot assignment and shadow subtree serialization can disagree when the host or its children are still being parsed. | HTML fragment parser, slot assignment and getHTML, 3 modules, 90–180 lines. | 0/34 | [declarative-shadow-dom-slot-assignment.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/declarative/declarative-shadow-dom-slot-assignment.html) |
| Splitting or replacing text between surrogate code units can lose an unpaired surrogate when data crosses into Rust. | CharacterData op and native DOM text representation, 2 modules, 100–240 lines. | 0/34 | [CharacterData-surrogates.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/CharacterData-surrogates.html) |
| Constructor exceptions and namespace-specific element creation can return a different wrapper or exception. | Document.createElementNS and the HTML construction stack, 2 modules, 80–160 lines. | 0/34 | [HTMLElement-constructor.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/HTMLElement-constructor.html) |
| Hit testing, focus matching, selection and fragment scrolling can resolve to the wrong tree scope. | Tree-scope projection in focus, selection and hit testing, 3 modules, 100–220 lines. | 0/34 | [test-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/untriaged/user-interaction/ranges-and-selections/test-002.html) |
| Some valid non-ASCII attribute names and an empty doctype name can raise InvalidCharacterError. | DOM name validators for attribute, qualified-name and doctype creation, 2 modules, 50–105 lines. | 0/34 | [name-validation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/name-validation.html) |
| Parsing a template in an SVG namespace or assigning an empty string to the document element’s innerHTML can create the wrong child nodes. | Fragment context selection and template content construction, 2 modules, 60–130 lines. | 0/34 | [svg-template.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/domparsing/svg-template.html) |
| A text frame can report text/html for document.contentType, and a data URL frame can time out during navigation. | Frame navigation and document MIME initialization, 2 modules, 50–120 lines. | 0/34 | [contenttype_datauri_02.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/Document-contentType/contentType/contenttype_datauri_02.html) |
| A duplicate ID can resolve to the element inserted first even when another matching element precedes it in tree order. | DomTree ID index and Document.getElementById, 2 modules, 45–100 lines. | 34/34 | [Document-getElementById.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/Document-getElementById.html) |
| An explicit XML namespace declaration that repeats an inherited binding can disappear from the attribute list during parsing. | Preserve local declarations and their source order in the XML reader and DOM adapter, 2 modules, 45–90 lines. | 0/34 | [XMLSerializer-serializeToString.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/domparsing/XMLSerializer-serializeToString.html) |
| An unbound prefix can stop parsing before the partial element that Chromium retains. The error text and column can differ. | XML reader errors and DOM error insertion, 2 modules, 50–110 lines. | 0/34 | [DOMParser-parseFromString-xml-parsererror.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/domparsing/DOMParser-parseFromString-xml-parsererror.html) |
| An internal entity with the same name as one from an XHTML DTD can expand to the external value. | XML reader entity lookup and DOM adapter, 2 modules, 20–45 lines. | 0/34 | [DOMParser-xml-character-entities.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/domparsing/DOMParser-xml-character-entities.html) |
| An empty namespace declaration can disappear during XML serialization. HTML innerHTML can escape a greater-than sign in comment data. | XML namespace declaration retention and HTML comment serialization, 2 modules, 35–85 lines. | 0/34 | [XMLSerializer-serializeToString.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/domparsing/XMLSerializer-serializeToString.html) |
| A style rule using ::part() followed by :state() can miss an exposed shadow part whose custom state matches. | Part pseudo-element matching and state invalidation in the selector and style engine, 2 modules, 45–100 lines. | 0/34 | [state-pseudo-class.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/custom-elements/state/state-pseudo-class.html) |
| An inherited style from a shadow host can be missing on the root’s child. | Style inheritance across the shadow host boundary, 2 modules, 45–100 lines. | 0/34 | [test-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/shadow-dom/untriaged/styles/test-008.html) |
| A form submission in ISO-2022-JP can time out before the unencodable-character fallback is observed. | Form submission encoding and target-frame navigation, 2 modules, 80–160 lines. | 0/34 | [iso2022jp-encode-form-errors-stateful.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/encoding/legacy-mb-japanese/iso-2022-jp/iso2022jp-encode-form-errors-stateful.html) |
| Appending text to a connected empty script can omit the script preparation step. | Node insertion steps and script preparation, 2 modules, 40–90 lines. | 0/34 | [Node-appendChild-text-in-script.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/insertion-removing-steps/Node-appendChild-text-in-script.html) |
| A body event handler forwarded to a window can expose its source text in a document that has no browsing context. | HTML body event handler binding and Document.defaultView, 2 modules, 30–70 lines. | 0/34 | [DOMImplementation-createDocument-no-browsing-context.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/DOMImplementation-createDocument-no-browsing-context.html) |
| A stepped transition can expose its starting position during transitionstart after a state-preserving move. | Transition::value and an initial active-interval stepping test, 2 modules, 20–45 lines. | 0/34 | [css-transition-trigger.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/moveBefore/css-transition-trigger.html) |
| Language-dependent selector matching can fail after a state-preserving move. | Language selector parsing and ancestor matching, 2 modules, 45–100 lines. | 0/34 | [moveBefore-lang.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/nodes/moveBefore/moveBefore-lang.html) |
| Calling a NodeFilter from a detached iframe can raise a cross-origin access exception. | TreeWalker filter callback and detached realm lookup, 2 modules, 40–90 lines. | 0/34 | [TreeWalker-acceptNode-filter-cross-realm-null-browsing-context.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/dom/traversal/TreeWalker-acceptNode-filter-cross-realm-null-browsing-context.html) |

## HTML elements and presentational hints

| Surface | Observed difference | Reproduction |
|---|---|---|
| Child document layout and events | An iframe margin attribute can leave the child body at its default margin. | [pixel-length-attributes.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/pixel-length-attributes.html) |
| Computed dimensions and ratios | A computed percentage height or margin on an element without a box can report auto or zero pixels. An image or canvas can omit its attribute-derived aspect ratio from computed style. | [dimension-attributes.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/dimension-attributes.html) · [picture-aspect-ratio.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/attributes-for-embedded-content-and-images/picture-aspect-ratio.html) |
| Form ownership and activation | Named form access, form reset and submitter activation can fail to reach the expected control or browsing context. | [form-double-submit-requestsubmit.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-0/form-double-submit-requestsubmit.html) · [reset-form.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/resetting-a-form/reset-form.html) |
| Document collections | Named document properties and live collections can miss updates or include elements from other namespaces. | [document.images.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.images.html) · [nameditem-05.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-05.html) |
| Table presentation | Table rules, cell borders, nested forms and inherited cell alignment can differ from Chromium. | [table-rules-computed-style.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-rules-computed-style.html) · [table-attribute.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-attribute.html) |
| Widget layout and default style | A content-sized control can retain its fixed default width. Fieldset, legend, button, details and link default styles also differ in some layouts. | [legend-display.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/legend-display.html) · [field-sizing-input-number.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/field-sizing-input-number.html) |
| Media readiness and text tracks | Media readiness and seek events can time out. External WebVTT cues, track events and cue-list mutation are incomplete. | [getter.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/interfaces/TextTrackCueList/getter.html) · [event_loadeddata.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/event_loadeddata.html) |
| Select state | The selected option and customizable select content can become stale after an option moves or is deselected. | [select-value-selectedOption.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/select-value-selectedOption.html) · [selectedcontent-insertion-removal.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/selectedcontent-insertion-removal.html) |
| Input editing and constraints | Text selection offsets, input state transitions, focus and some numeric constraint boundaries can differ. | [textfieldselection-setSelectionRange.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/textfieldselection/textfieldselection-setSelectionRange.html) · [time-focus-dynamic-value-change.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-input-element/time-focus-dynamic-value-change.html) |
| Image selection and map hits | Viewport resize can leave the previous image candidate selected. Lazy image events, empty sources, decode promises and image-map hit testing also differ. | [src-then-lazy-load.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/update-the-image-data/src-then-lazy-load.html) · [usemap-casing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/usemap-casing.html) |
| Targeted navigation | Popup form submissions and downloads can fail to complete when their test waits on a child browsing context. | [rel-form-target.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-target/rel-form-target.html) · [rel-base-target.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-target/rel-base-target.html) |
| Direction and language inheritance | Language and direction can resolve incorrectly across slots, disconnected subtrees and changes to the document element. | [dir-slots-directionality.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/dir-slots-directionality.html) · [the-lang-attribute-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/the-lang-attribute-006.html) |
| Dataset deletion and activation | Deleting an invalid dataset key or calling click from a click listener can mutate attributes or dispatch an extra click. | [click-in-progress-flag.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/elements-in-the-dom/click-in-progress-flag.html) · [dataset-delete.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/dataset-delete.html) |
| Canvas context arguments | Calling getContext without the required identifier can return normally. | [context.arguments.missing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-canvas-element/context.arguments.missing.html) |

<details>
<summary>WPT files with remaining Chrome-passing assertions</summary>

**Child document layout and events**

- [rendering/pixel-length-attributes.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/pixel-length-attributes.html)
- [rendering/replaced-elements/svg-embedded-sizing/svg-in-iframe-auto.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/svg-embedded-sizing/svg-in-iframe-auto.html)
- [rendering/replaced-elements/svg-embedded-sizing/svg-in-iframe-percentage.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/svg-embedded-sizing/svg-in-iframe-percentage.html)
- [rendering/replaced-elements/svg-embedded-sizing/svg-in-object-auto.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/svg-embedded-sizing/svg-in-object-auto.html)
- [semantics/embedded-content/the-embed-element/embed-document.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-embed-element/embed-document.html)
- [semantics/embedded-content/the-object-element/object-events.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-object-element/object-events.html)

**Computed dimensions and ratios**

- [rendering/dimension-attributes.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/dimension-attributes.html)
- [rendering/replaced-elements/attributes-for-embedded-content-and-images/canvas-aspect-ratio.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/attributes-for-embedded-content-and-images/canvas-aspect-ratio.html)
- [rendering/replaced-elements/attributes-for-embedded-content-and-images/img-aspect-ratio-lazy.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/attributes-for-embedded-content-and-images/img-aspect-ratio-lazy.html)
- [rendering/replaced-elements/attributes-for-embedded-content-and-images/picture-aspect-ratio.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/attributes-for-embedded-content-and-images/picture-aspect-ratio.html)

**Form ownership and activation**

- [semantics/forms/attributes-common-to-form-controls/formAction_document_address.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/attributes-common-to-form-controls/formAction_document_address.html)
- [semantics/forms/form-submission-0/form-double-submit-requestsubmit.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-0/form-double-submit-requestsubmit.html)
- [semantics/forms/resetting-a-form/reset-form.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/resetting-a-form/reset-form.html)
- [semantics/forms/the-button-element/button-click-resets-with-commandfor.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-button-element/button-click-resets-with-commandfor.html)
- [semantics/forms/the-button-element/button-events.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-button-element/button-events.html)
- [semantics/forms/the-form-element/form-elements-form-owner.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-form-element/form-elements-form-owner.html)

**Document collections**

- [dom/documents/dom-tree-accessors/document.forms.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.forms.html)
- [dom/documents/dom-tree-accessors/document.getElementsByName/document.getElementsByName-liveness.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.getElementsByName/document.getElementsByName-liveness.html)
- [dom/documents/dom-tree-accessors/document.getElementsByName/document.getElementsByName-namespace.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.getElementsByName/document.getElementsByName-namespace.html)
- [dom/documents/dom-tree-accessors/document.images.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.images.html)
- [dom/documents/dom-tree-accessors/document.links.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.links.html)
- [dom/documents/dom-tree-accessors/document.scripts.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.scripts.html)
- [dom/documents/dom-tree-accessors/document.title-not-in-html-svg.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/document.title-not-in-html-svg.html)
- [dom/documents/dom-tree-accessors/nameditem-01.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-01.html)
- [dom/documents/dom-tree-accessors/nameditem-04.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-04.html)
- [dom/documents/dom-tree-accessors/nameditem-05.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-05.html)
- [dom/documents/dom-tree-accessors/nameditem-06.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-06.html)
- [dom/documents/dom-tree-accessors/nameditem-img-name-dynamic.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-img-name-dynamic.html)
- [dom/documents/dom-tree-accessors/nameditem-tree-order.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/documents/dom-tree-accessors/nameditem-tree-order.html)
- [dom/historical.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/historical.html)

**Table presentation**

- [rendering/non-replaced-elements/tables/form-in-tables.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/form-in-tables.html)
- [rendering/non-replaced-elements/tables/table-attribute.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-attribute.html)
- [rendering/non-replaced-elements/tables/table-border-color-not-inherited.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-border-color-not-inherited.html)
- [rendering/non-replaced-elements/tables/table-rules-computed-style.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-rules-computed-style.html)
- [rendering/non-replaced-elements/tables/table-valign-baseline-ascii-case-insensitive.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/tables/table-valign-baseline-ascii-case-insensitive.html)

**Widget layout and default style**

- [rendering/non-replaced-elements/flow-content-0/form-margin-quirk.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/flow-content-0/form-margin-quirk.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-block-size.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-block-size.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-calculating-min-max-content.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-calculating-min-max-content.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-content-before-legend.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-content-before-legend.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-display-ruby.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/fieldset-display-ruby.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/legend-display.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/legend-display.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/legend-grid-flex-multicol.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/legend-grid-flex-multicol.html)
- [rendering/non-replaced-elements/the-fieldset-and-legend-elements/min-inline-size.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/non-replaced-elements/the-fieldset-and-legend-elements/min-inline-size.html)
- [rendering/replaced-elements/attributes-for-embedded-content-and-images/textarea-placeholder-scroll.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/replaced-elements/attributes-for-embedded-content-and-images/textarea-placeholder-scroll.html)
- [rendering/the-css-user-agent-style-sheet-and-presentational-hints/no-help-cursor-on-links-wrapped-in-svg.historical.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/the-css-user-agent-style-sheet-and-presentational-hints/no-help-cursor-on-links-wrapped-in-svg.historical.html)
- [rendering/the-details-element/details-display.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/the-details-element/details-display.html)
- [rendering/widgets/button-layout/display-other.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/button-layout/display-other.html)
- [rendering/widgets/field-sizing-input-number.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/field-sizing-input-number.html)
- [rendering/widgets/field-sizing-textarea.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/field-sizing-textarea.html)
- [rendering/widgets/shadow-dom.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/shadow-dom.html)
- [rendering/widgets/textarea-cols-rows.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/rendering/widgets/textarea-cols-rows.html)

**Media readiness and text tracks**

- [semantics/embedded-content/media-elements/event_canplay_noautoplay.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/event_canplay_noautoplay.html)
- [semantics/embedded-content/media-elements/event_loadeddata.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/event_loadeddata.html)
- [semantics/embedded-content/media-elements/event_loadstart.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/event_loadstart.html)
- [semantics/embedded-content/media-elements/interfaces/TextTrackCue/onenter.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/interfaces/TextTrackCue/onenter.html)
- [semantics/embedded-content/media-elements/interfaces/TextTrackCue/onexit.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/interfaces/TextTrackCue/onexit.html)
- [semantics/embedded-content/media-elements/interfaces/TextTrackCueList/getter.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/interfaces/TextTrackCueList/getter.html)
- [semantics/embedded-content/media-elements/interfaces/TextTrackList/onaddtrack.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/interfaces/TextTrackList/onaddtrack.html)
- [semantics/embedded-content/media-elements/media_fragment_seek.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/media_fragment_seek.html)
- [semantics/embedded-content/media-elements/no-autoplay-audio-history-back-does-not-play.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/no-autoplay-audio-history-back-does-not-play.html)
- [semantics/embedded-content/media-elements/offsets-into-the-media-resource/currentTime.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/offsets-into-the-media-resource/currentTime.html)
- [semantics/embedded-content/media-elements/ready-states/autoplay-hidden.optional.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/ready-states/autoplay-hidden.optional.html)
- [semantics/embedded-content/media-elements/track/track-element/src-empty-string.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/src-empty-string.html)
- [semantics/embedded-content/media-elements/track/track-element/track-cue-mutable.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-cue-mutable.html)
- [semantics/embedded-content/media-elements/track/track-element/track-mode-not-changed-by-new-track.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-mode-not-changed-by-new-track.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-align-text-line-position.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-align-text-line-position.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-bom.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-bom.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-degenerate-cues.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-degenerate-cues.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-empty-cue.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-empty-cue.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-settings.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-settings.html)
- [semantics/embedded-content/media-elements/track/track-element/track-webvtt-timings-no-hours.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/media-elements/track/track-element/track-webvtt-timings-no-hours.html)
- [semantics/embedded-content/the-video-element/video-loading-lazy-in-scroller.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-video-element/video-loading-lazy-in-scroller.html)

**Select state**

- [semantics/forms/the-select-element/customizable-select/option-disabled-invalid-nesting.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/option-disabled-invalid-nesting.html)
- [semantics/forms/the-select-element/customizable-select/option-form-ancestor-select.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/option-form-ancestor-select.html)
- [semantics/forms/the-select-element/customizable-select/option-list.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/option-list.html)
- [semantics/forms/the-select-element/customizable-select/select-value-selectedOption.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/select-value-selectedOption.html)
- [semantics/forms/the-select-element/customizable-select/selectedcontent-insertion-removal.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/selectedcontent-insertion-removal.html)
- [semantics/forms/the-select-element/customizable-select/selectedcontent-movebefore.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/selectedcontent-movebefore.html)
- [semantics/forms/the-select-element/customizable-select/selectedcontent-nested.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/customizable-select/selectedcontent-nested.html)
- [semantics/forms/the-select-element/select-validity.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-select-element/select-validity.html)

**Input editing and constraints**

- [semantics/forms/constraints/form-validation-validity-stepMismatch.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/constraints/form-validation-validity-stepMismatch.html)
- [semantics/forms/textfieldselection/selection-not-application-textarea.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/textfieldselection/selection-not-application-textarea.html)
- [semantics/forms/textfieldselection/textfieldselection-setSelectionRange.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/textfieldselection/textfieldselection-setSelectionRange.html)
- [semantics/forms/the-input-element/hidden.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-input-element/hidden.html)
- [semantics/forms/the-input-element/input-valueasnumber.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-input-element/input-valueasnumber.html)
- [semantics/forms/the-input-element/time-focus-dynamic-value-change.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/the-input-element/time-focus-dynamic-value-change.html)

**Image selection and map hits**

- [semantics/embedded-content/the-img-element/decode/image-decode-with-quick-attach.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/decode/image-decode-with-quick-attach.html)
- [semantics/embedded-content/the-img-element/empty-src-no-current-request.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/empty-src-no-current-request.html)
- [semantics/embedded-content/the-img-element/image-loading-lazy-negative-margin.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/image-loading-lazy-negative-margin.html)
- [semantics/embedded-content/the-img-element/invalid-src.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/invalid-src.html)
- [semantics/embedded-content/the-img-element/null-image-source.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/null-image-source.html)
- [semantics/embedded-content/the-img-element/srcset/srcset-w-reselect-on-resize.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/srcset/srcset-w-reselect-on-resize.html)
- [semantics/embedded-content/the-img-element/update-the-image-data/src-then-lazy-load.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/update-the-image-data/src-then-lazy-load.html)
- [semantics/embedded-content/the-img-element/usemap-casing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-img-element/usemap-casing.html)
- [semantics/embedded-content/the-object-element/usemap-casing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-object-element/usemap-casing.html)

**Targeted navigation**

- [semantics/forms/form-submission-target/rel-base-target.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-target/rel-base-target.html)
- [semantics/forms/form-submission-target/rel-form-target.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/forms/form-submission-target/rel-form-target.html)
- [semantics/text-level-semantics/the-a-element/a-download-click-404.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/text-level-semantics/the-a-element/a-download-click-404.html)
- [semantics/text-level-semantics/the-a-element/a-download-click-redirect-to-javascript.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/text-level-semantics/the-a-element/a-download-click-redirect-to-javascript.html)
- [semantics/text-level-semantics/the-a-element/a-download-click.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/text-level-semantics/the-a-element/a-download-click.html)

**Direction and language inheritance**

- [dom/elements/global-attributes/dir-slots-directionality.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/dir-slots-directionality.html)
- [dom/elements/global-attributes/lang-attribute-document-element-replacement.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/lang-attribute-document-element-replacement.html)
- [dom/elements/global-attributes/the-lang-attribute-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/the-lang-attribute-001.html)
- [dom/elements/global-attributes/the-lang-attribute-006.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/the-lang-attribute-006.html)
- [dom/elements/global-attributes/the-lang-attribute-007.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/the-lang-attribute-007.html)

**Dataset deletion and activation**

- [dom/elements/elements-in-the-dom/click-in-progress-flag.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/elements-in-the-dom/click-in-progress-flag.html)
- [dom/elements/global-attributes/dataset-delete.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/dom/elements/global-attributes/dataset-delete.html)

**Canvas context arguments**

- [semantics/embedded-content/the-canvas-element/context.arguments.missing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/html/semantics/embedded-content/the-canvas-element/context.arguments.missing.html)

</details>

## Text decoration, logical properties and box layout

| Area | Observed difference | Reproduction |
|---|---|---|
| Zero-length animation endpoints | An animation mixing a percentage and a zero length can return 0px where Chrome preserves a zero percentage. | [text-underline-offset-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/animations/text-underline-offset-interpolation.html) · [text-decoration-thickness-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/animations/text-decoration-thickness-interpolation.html) |
| Decoration skipping declarations | Some invalid combinations of skip-spaces keywords remain on the specified declaration. | [text-decoration-skip-spaces-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/parsing/text-decoration-skip-spaces-invalid.html) |
| Flow-relative sizes and edges | Logical sizes, margins and insets can resolve against the wrong physical side. Reading individual longhands after setting the shorthand can return an empty value. | [logical-box-size.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/logical-box-size.html) · [logical-box-margin.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/logical-box-margin.html) · [logical-box-inset.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/logical-box-inset.html) |
| Logical border property descriptors | Reading a logical border width, style or color can succeed while the computed declaration lacks its property descriptor. | [getComputedStyle-listing.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/getComputedStyle-listing.html) |
| Logical corners and borders | The logical corner radii and paired border shorthands can differ from their physical counterparts. | [logical-box-border-radius.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/logical-box-border-radius.html) · [logical-box-border-shorthands.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-logical/logical-box-border-shorthands.html) |
| CSS user interface | Some cursor and caret declarations accept invalid values. Control-related declarations can return a different computed value. | [cursor-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/parsing/cursor-invalid.html) · [caret-color-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/parsing/caret-color-invalid.html) · [interactivity-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/parsing/interactivity-computed.html) |
| Inherited outline animation endpoints | Outline color and offset transitions can sample the element’s own initial value when a keyframe specifies inherit. | [outline-color-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/animation/outline-color-interpolation.html) · [outline-offset-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/animation/outline-offset-interpolation.html) |
| Column values and animation | Column shorthands with a height component can fail validation. Rule width and fill transitions can stay at an endpoint. | [columns-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/parsing/columns-computed.html) · [column-rule-width-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/animation/column-rule-width-interpolation.html) · [discrete-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/animation/discrete-no-interpolation.html) |
| Column fragmentation | The bounds reported for a block fragmented across columns can differ. | [getclientrects-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/getclientrects-003.html) · [multicol-gap-percentage-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/multicol-gap-percentage-001.html) |
| Markers and counters | Image markers can fail feature detection. Some list and counter declarations accept invalid values or change discretely at the wrong time. | [list-style-image-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/animations/list-style-image-interpolation.html) · [css-lists-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/css-lists-no-interpolation.html) · [counter-reset-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/parsing/counter-reset-invalid.html) |
| Physical box shorthands | Setting margin or padding can leave the specified longhands empty. Animated padding can resolve to a different length. | [margin-shorthand.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-box/parsing/margin-shorthand.html) · [padding-shorthand.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-box/parsing/padding-shorthand.html) · [padding-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-box/animation/padding-interpolation.html) |
| Margin trimming | An invalid combination of margin-trim values can remain on the specified declaration. | [margin-trim.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-box/parsing/margin-trim.html) |
| Programmatic scroll snapping | A programmatic scroll can stop at the requested coordinate before reaching the target snap position. Some scroll-padding and scroll-margin logical longhands are missing. | [scrollTo-scrollBy-snaps.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-scroll-snap/scrollTo-scrollBy-snaps.html) · [inheritance.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-scroll-snap/inheritance.html) |
| Containment | Size containment can leave descendants contributing to intrinsic grid sizing. Some content visibility transitions fail their support checks. | [contain-size-grid-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-size-grid-004.html) · [content-visibility-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/content-visibility/content-visibility-interpolation.html) |
| Display pairs | Some valid outer and inner display combinations fail parsing. Invalid pairs can be accepted, and the specified form can serialize incorrectly. | [display-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-display/parsing/display-computed.html) |
| Vertical flow | Orthogonal children can have incorrect bounds, and native text inputs can keep a horizontal aspect ratio in vertical writing modes. | [orthogonal-parent-shrink-to-fit-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-writing-modes/orthogonal-parent-shrink-to-fit-001.html) · [text-input-block-size.optional.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-writing-modes/forms/text-input-block-size.optional.html) |
| Vertical scrollbar gutters | A stable scrollbar gutter can reserve the wrong dimension in a vertical writing mode. | [scrollbar-gutter-vertical-lr-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-overflow/scrollbar-gutter-vertical-lr-001.html) |
| Scrollable overflow | Scroll extents can omit descendant spacing. Some overflow declarations also fail animation support checks. | [scrollable-overflow-padding.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-overflow/scrollable-overflow-padding.html) · [overflow-no-interpolation.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-overflow/overflow-no-interpolation.html) |
| Generated content | Invalid attr() values can be accepted. A generated quotation with alternative text can fail parsing. | [content-invalid.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/parsing/content-invalid.html) · [content-computed.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/parsing/content-computed.html) |
| Table formatting | Column widths, percentage heights in cells and bounds for positioned tables can differ. | [html5-table-formatting-2.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-tables/html5-table-formatting-2.html) · [absolute-tables-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-tables/absolute-tables-001.html) |
| Inline script observation during table construction | Inline scripts that select the last table fixture while the document is being parsed can see the final fixture repeatedly. The harness then reports duplicate assertion names. | [percentage-sizing-of-table-cell-children.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-tables/height-distribution/percentage-sizing-of-table-cell-children.html) |
| Custom counter styles | Some extended styles use different padding, fallback values or affixes. | [dependent-builtin.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-counter-styles/counter-style-at-rule/dependent-builtin.html) · [descriptor-pad.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-counter-styles/counter-style-at-rule/descriptor-pad.html) |
| Predefined counter styles | Some non-Latin numbering systems or marker suffixes produce different text. | [css3-counter-styles-202.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-counter-styles/cjk-earthly-branch/css3-counter-styles-202.html) · [css3-counter-styles-205.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-counter-styles/cjk-heavenly-stem/css3-counter-styles-205.html) |
| Fragmented box decorations | Block borders, padding and background images can differ where nested content breaks between columns. | [background-image-000.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/background-image-000.html) · [background-image-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/background-image-001.html) |
| Rows of columns | The number or block size of column rows can differ when their content spans multiple rows. | [column-height-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-001.html) · [column-height-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/column-height-002.html) |
| Counter scopes | Some counter scopes produce different nested numbers. | [contain-content-011.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-content-011.html) · [counter-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/counter-004.html) |
| Breaks in columns | A break within a nested block can fall in the wrong column. | [avoid-border-break.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/avoid-border-break.html) · [block-in-inline-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/block-in-inline-001.html) |
| Positioned column content | A positioned descendant can use the wrong column as its containing fragment. | [abspos-in-offset-relpos.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/abspos-in-offset-relpos.html) · [abspos-in-opacity-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-break/abspos-in-opacity-001.html) |
| Column baselines | A line containing a multicolumn box can use a different baseline. | [baseline-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/baseline-001.html) · [baseline-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-multicol/baseline-002.html) |
| List marker boxes | Inside and outside markers can differ in their advance, alignment or styling. | [marker-text-matches-armenian.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/content-property/marker-text-matches-armenian.html) · [marker-text-matches-georgian.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-lists/content-property/marker-text-matches-georgian.html) |
| Intrinsic containment | A size-contained element can include a child’s contribution on the contained axis. | [contain-inline-size-bfc-floats-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-inline-size-bfc-floats-001.html) · [contain-inline-size-bfc-floats-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-inline-size-bfc-floats-002.html) |
| Root containment | A contained root or body can propagate its background or overflow differently. | [contain-body-bg-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-body-bg-003.html) · [contain-body-bg-004.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-contain/contain-body-bg-004.html) |
| Outline geometry | Negative offsets and nonrectangular outline bounds can cover different pixels. | [outline-002.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/outline-002.html) · [outline-008.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-ui/outline-008.html) |
| Propagated decorations | A decoration can continue across a formatting boundary or miss part of a descendant. | [text-decoration-propagation-04.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/text-decoration-propagation-04.html) · [text-decoration-propagation-05.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/text-decoration-propagation-05.html) |
| Vertical glyphs | Upright glyphs, combined digits and emphasis marks can use a different baseline. | [text-decoration-inset-orthogonal-block-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-text-decor/text-decoration-inset-orthogonal-block-001.html) · [baseline-with-orthogonal-flow-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-writing-modes/baseline-with-orthogonal-flow-001.html) |
| Orthogonal sizing | The available inline size of an orthogonal child can differ. | [grid-orthogonal-writing-mode-with-scrollable-descendant.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-overflow/grid-orthogonal-writing-mode-with-scrollable-descendant.html) · [abs-pos-border-offset-003.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-writing-modes/abs-pos-border-offset-003.html) |
| Content replacement | A generated image or gradient can produce different replacement dimensions or pixels. | [element-replacement-gradient.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/element-replacement-gradient.html) · [element-replacement-root-canvas-bg-from-body.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/element-replacement-root-canvas-bg-from-body.html) |
| Generated attributes | Attribute substitution can select a different generated string. | [attr-case-sensitivity-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/attr-case-sensitivity-001.html) · [attr-chained-pseudo-001.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/attr-chained-pseudo-001.html) |
| Generated inline boxes | An inline pseudo-element can occupy a different position in a line. | [pseudo-element-inline-box.html](https://github.com/web-platform-tests/wpt/blob/03f14d4780c4d981bc84c65679b18e9327a1affe/css/css-content/pseudo-element-inline-box.html) |

Three seekable pages exercise decorated text, a numbered list across columns, and upright and sideways text in a vertical line. Generic font selection affects the advances on all three. The vertical fixture also shows differing upright glyph positions. [Decorated text](../render-repros/video-decorated-text.html) · [Counter-numbered columns](../render-repros/video-counter-columns.html) · [Vertical text](../render-repros/video-vertical-block.html)

## Platform interface shapes

These differences remain in what page script can read about the interfaces themselves. `crates/obscura-browser/tests/webidl_shape.rs` checks the attributes, names and source text that do match.

| Behavior | Change needed | Reproduction |
|---|---|---|
| The `length` of many operations and constructors differs from Chrome's, which is the number of required arguments of the shortest IDL overload (for example `clearTimeout.length` is 1 instead of 0 and `Image.length` is 2 instead of 0). | The required argument counts from the interface definitions; the JavaScript parameter lists do not carry them. | `clearTimeout.length`, `CSS.supports.length` |
| `queueMicrotask` becomes a non-enumerable property of the global after its first use on a navigated document. | The runtime's wrapper deletes and re-adds the property over V8's own function; the engine needs its own Window operation for it. | `Object.getOwnPropertyDescriptor(window, 'queueMicrotask').enumerable` after any script ran |
| Several HTML element interfaces share one prototype and one constructor (`HTMLElement`, `HTMLDivElement` and others are `Element`), so their prototypes compute `Symbol.toStringTag` per instance and `for...in` over an element lists members of other element interfaces. `Document` serves `HTMLDocument` and `XMLDocument` the same way. | Distinct interface objects and prototypes per element interface. | `HTMLDivElement === Element`, `Object.getOwnPropertyDescriptor(Element.prototype, Symbol.toStringTag)` |
| `@@iterator` of iterable interfaces is a separate function instead of the `entries` or `values` operation (or `Array.prototype.values` for indexed collections), and iterators have no `X Iterator` prototype. | Iterable declarations implemented as Web IDL defines them. | `URLSearchParams.prototype[Symbol.iterator] === URLSearchParams.prototype.entries`, `Object.prototype.toString.call(new URLSearchParams()[Symbol.iterator]())` |
| `NodeFilter` is a plain object with a `Symbol.toStringTag`; in Chrome it is a function without `prototype`. `Notification.permission` is a data property instead of a static accessor. | Callback interface object and static attribute definitions. | `typeof NodeFilter`, `Object.getOwnPropertyDescriptor(Notification, 'permission')` |

