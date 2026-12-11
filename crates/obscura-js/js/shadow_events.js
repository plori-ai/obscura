function _eventTreeScopes(node) {
  const scopes = [];
  while (node?.getRootNode) {
    const root = node.getRootNode();
    if (!(root instanceof ShadowRoot)) break;
    scopes.push(root);
    node = root.host;
  }
  return scopes;
}

function _retargetEventNode(node, scopes, against) {
  for (const root of scopes) {
    if (against.includes(root)) break;
    node = root.host;
  }
  return node;
}

function _shadowEventParent(node, originalRoot, event) {
  if (node instanceof ShadowRoot) return event.composed || node !== originalRoot ? node.host : null;
  if (node.nodeType === 9) return event.type === "load" ? null : node.defaultView;
  if (node.nodeType !== 1 && node.nodeType !== 3) return node.parentNode;
  const slot = +_dom("assigned_slot", node._nid);
  return slot >= 0 ? _wrap(slot) : node.parentNode;
}

function _dispatchWithShadowPath(target, event) {
  const originalRoot = target.getRootNode();
  const related = event.relatedTarget;
  const targetScopes = _eventTreeScopes(target);
  const relatedScopes = _eventTreeScopes(related);
  const path = [];
  let lastTarget;
  for (let node = target; node; node = _shadowEventParent(node, originalRoot, event)) {
    const scopes = _eventTreeScopes(node);
    const adjusted = _retargetEventNode(target, targetScopes, scopes);
    const adjustedRelated = _retargetEventNode(related, relatedScopes, scopes);
    if (adjusted === adjustedRelated && target !== related) break;
    path.push({node, scopes, target:adjusted, related:adjustedRelated, atTarget:lastTarget !== adjusted});
    lastTarget = adjusted;
  }
  if (!path.length) return true;

  const outer = path[path.length - 1];
  const clear = _eventTreeScopes(outer.target).length !== 0 || _eventTreeScopes(outer.related).length !== 0;
  const visiblePath = {entries:path, current:null};
  _eventPaths.set(event, visiblePath);
  function invoke(entry, capture) {
    event.target = entry.target;
    if (related !== undefined) event.relatedTarget = entry.related;
    event._inShadowTree = entry.scopes.length !== 0;
    visiblePath.current = entry;
    _domEventInvoke(entry.node, event, capture, entry.atTarget ? 2 : capture ? 1 : 3);
  }

  event._dispatching = true;
  try {
    for (let i = path.length - 1; i >= 0 && !event._propagationStopped; i--) invoke(path[i], true);
    for (const entry of path) {
      if (event._propagationStopped) break;
      if (entry.atTarget || event.bubbles) invoke(entry, false);
    }
    return !event.defaultPrevented;
  } finally {
    event.target = clear ? null : outer.target;
    if (related !== undefined) event.relatedTarget = clear ? null : outer.related;
    event.currentTarget = null;
    event.eventPhase = 0;
    event._dispatching = false;
    event._propagationStopped = false;
    event._immediatePropagationStopped = false;
    _eventPaths.delete(event);
  }
}
