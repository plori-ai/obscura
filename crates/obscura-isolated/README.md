# Isolated renderer pipe

Build with `cargo build --locked --release -p obscura-isolated --features isolated`.
Each process owns one live document. Send one UTF-8 JSON object per line on
stdin, including the final newline. Read one JSON line per command on stdout,
in order. A failure such as `{"ok":false,"error":"invalid command"}` ends the
session. Unknown fields are errors. HTML is limited to 8 MiB. Control lines
after load are limited to 4096 bytes including the newline.

Start with `load`. For example,

```json
{"op":"load","html":"<!doctype html><body style='margin:0'><div tabindex='0' aria-label='amount' aria-valuenow='42' aria-valuetext='42 USD' style='height:240px'>42</div>","width":80,"height":40,"scale":1}
```

Load, resize, scale, mouse and keyboard input, and stop acknowledge with
`{"ok":true}`. Capture returns `ok` and a base64 PNG in `png`. Existing commands
keep their original framing. Successful inspect and wheel replies include
`"version":1`. Clients should tolerate additional reply fields. Example
commands for this document follow.

```jsonl
{"op":"resize","width":80,"height":40}
{"op":"scale","scale":1}
{"op":"input","event":{"type":"mouseMoved","x":10,"y":10}}
{"op":"input","event":{"type":"keyDown","key":"Tab"}}
{"op":"capture"}
```

Mouse types are `mouseMoved`, `mousePressed` and `mouseReleased`. Key types are
`keyDown`, `rawKeyDown` and `keyUp`. Use `{"op":"stop"}` to close the session.

## Inspect

Send `{"op":"inspect"}` after loading or changing the page. After the Tab
above the reply is

```json
{"ok":true,"version":1,"focus":{"tag":"div","label":"amount","box":{"x":0.0,"y":0.0,"width":80.0,"height":240.0}},"scroll":{"x":0.0,"y":0.0,"maxX":0.0,"maxY":200.0},"viewport":{"width":80.0,"height":40.0,"scale":1.0},"text":[{"text":"42","box":{"x":0.0,"y":0.0,"width":16.0,"height":17.0}}],"elements":[{"tag":"div","box":{"x":0.0,"y":0.0,"width":80.0,"height":240.0},"ariaLabel":"amount","ariaValueText":"42 USD","ariaValueNow":"42","title":null}]}
```

* Boxes use CSS pixels relative to the viewport, with the origin at its top
  left. Scale only affects output pixel density. Partially visible runs and
  elements retain their full bounds, so coordinates can be negative.
* `text` contains nonblank shaped text runs intersecting the viewport,
  including transformed SVG glyphs. A wrapped line or a change of inline
  owner can start a new run. Use the boxes for positioning. Text boxes use
  font metrics and advances, so they can extend past the ink.
* `elements` contains visible boxes with the listed ARIA attributes, a direct
  child `<title>` or a `title` attribute. Values are strings or null. A child
  title takes precedence and uses the containing element's box.
* `focus` is null without a focused control with a rendered box. It follows
  the control even when scrolled out of view. The label uses `aria-label`,
  then title, then trimmed DOM text.
* `scroll` gives the document offset and the opposite limits from zero.
  `viewport` gives CSS width, CSS height and the current capture scale.

The renderer samples the native DOM, current layout and scroll state. The
page can change its content and labels. Treat those strings as untrusted
data. Inspection does not run page getters or consult page serialization.
This is a layout snapshot. It cannot read glyphs baked into images, canvas
pixels or paths, or determine final pixel occlusion by other layers. Timers
and animations can advance between inspection and capture.

## Wheel

Send the point and both signed pixel deltas. Positive values move right and
down. The optional modifier mask uses Alt 1, Ctrl 2, Meta 4 and Shift 8.

```json
{"op":"input","event":{"type":"wheel","x":10,"y":10,"deltaX":0,"deltaY":250,"modifiers":0}}
```

The example document has 200 CSS pixels of vertical travel. Its reply is

```json
{"ok":true,"version":1,"scrolled":true,"prevented":false,"remainingDeltaX":0.0,"remainingDeltaY":50.0,"scroll":{"x":0.0,"y":200.0,"maxX":0.0,"maxY":200.0},"containers":[]}
```

The hit target receives a trusted, bubbling, cancelable `WheelEvent` in
pixel mode. A listener calling `preventDefault()` consumes the gesture.
Use `{passive:false}` for canceling listeners on window, document, html or
body. A canceled event returns `prevented:true`, `scrolled:false` and zero
remaining deltas.

Otherwise, movement starts at the nearest eligible scroll container and
continues outward to the document. `scrolled` describes default movement
on either axis. `containers` lists changed nested scroll offsets and limits
from inner to outer, each with the same fields as the document's `scroll`.
Forward only `remainingDeltaX` and `remainingDeltaY` to the outer page.
Scroll notifications are asynchronous.
