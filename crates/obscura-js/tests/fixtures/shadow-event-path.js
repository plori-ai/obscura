(() => {
  const host = document.body.appendChild(document.createElement("section"));
  const projected = host.appendChild(document.createElement("b"));
  const root = host.attachShadow({mode:"closed"});
  const slot = root.appendChild(document.createElement("slot"));
  const inner = root.appendChild(document.createElement("button"));
  const seen = [];
  slot.addEventListener("light", e => seen.push(e.target === projected, e.composedPath().includes(slot)));
  document.addEventListener("light", e => seen.push(!e.composedPath().includes(slot)));
  projected.dispatchEvent(new Event("light", {bubbles:true}));
  let outside;
  host.addEventListener("key", e => { outside = e.target === host && e.eventPhase === Event.AT_TARGET; });
  const e = new KeyboardEvent("key", {composed:true, view:window, isComposing:true});
  inner.dispatchEvent(e);
  const moved = new Event("move", {bubbles:true, composed:true});
  projected.addEventListener("move", () => root.appendChild(projected));
  projected.dispatchEvent(moved);
  return [moved.target === projected, seen, outside, e.target === host, e instanceof UIEvent, e.isComposing,
    new FocusEvent("focus", null).detail, new CompositionEvent("end") instanceof UIEvent];
})()
