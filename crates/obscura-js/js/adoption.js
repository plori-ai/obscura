const _adoptionMembers = new Map();
const _adoptionBindings = new WeakMap();
const _getAdoptionBinding = WeakMap.prototype.get.bind(_adoptionBindings);
const _applyAdoptionMember = Reflect.apply;
var _hasAdoptionBindings = false;

function _localAddress(node) {
  return _hasAdoptionBindings && _getAdoptionBinding(node) || null;
}

// Web IDL interface checks test the platform object, not the realm of its prototype: a node adopted from another realm keeps its wrapper.
function _implementsInterface(value, iface) {
  if (value instanceof iface) return true;
  if (!_localAddress(value) || _nodeCacheGet(value._nid) !== value) return false;
  const local = _elementClassFor(value._nid);
  return local === iface || iface.prototype.isPrototypeOf(local.prototype);
}

function _isLocalElement(value) {
  return _nodeCacheGet(value?._nid) === value && +_dom('node_type', value._nid) === 1;
}

function _isPlatformElement(value) {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return false;
  const binding = _localAddress(value);
  if (binding && binding.view !== _adoptionView) return !!Reflect.apply(binding.view.documentMember('isElement'), value, []);
  if (_isLocalElement(value)) return true;
  const member = binding ? undefined : _documentRealmMember(value, 'isElement');
  return !!member && !!Reflect.apply(member, value, []);
}

function _adoptionAuthority(node) {
  const binding = _localAddress(node);
  if (binding) return binding.view;
  if (_nodeCacheGet(node._nid) === node) return _adoptionView;
  const resolve = _documentRealmMember(node, 'adoptionView');
  return resolve && Reflect.apply(resolve, node, []);
}

const _adoptionView = {
  points: _rangePointSets,
  iterators: _iterators,
  step(step, root, node) {
    if (_nodeCacheGet(root._nid) !== root || _nodeCacheGet(node._nid) !== node) return null;
    return _wrap(+_dom(step, root._nid, node._nid));
  },
  updateCustomState(node, command, name) { _dom(command, node._nid, name); },
  upgradeCandidates(root, names) {
    return _domParse("shadow_including_elements", root._nid, JSON.stringify(names)).map(_wrapEl);
  },
  documentMember(name) { return _documentMembers[name]; },
  observe(observer) {
    if (!_host.__mutationObservers.includes(observer)) _host.__mutationObservers.push(observer);
  },
  noteObservedDocument(node) { _documentsWithObservers.add(_nodeDocumentOf(node)); },
  unobserve(observer) {
    if (observer._targets.some(entry => entry.view === this)) return;
    const index = _host.__mutationObservers.indexOf(observer);
    if (index >= 0) _host.__mutationObservers.splice(index, 1);
  },
  serializeXML(node) { return _domParse("serialize_xml", node._nid); },
  mutationEpoch() { return _domMutationEpoch; },
  collection(root, op, names) {
    const doc = names && (root.nodeType === 9 ? root : _nodeDocumentOf(root));
    const parameters = names && JSON.stringify([names[0], names[1], doc.contentType === "text/html"]);
    const ids = _domParse(op, root._nid, parameters);
    if (!ids) throw new TypeError("Illegal invocation");
    return ids.map(_wrapEl);
  },
  childIds(node) { return _childListIds(node); },
  nodeFor(id) { return _wrap(id); },
  attributeNames(node) { return _domParse("attribute_names", node._nid) || []; },
  attributeInfo(node, name) { return _domParse("attribute_metadata", node._nid, name); },
  reference(node) {
    const nid = node._nid;
    if (_nodeCacheGet(nid) !== node) throw new TypeError('Not a current DOM node');
    const doc = _nodeDocumentOf(node);
    const url = doc === document && _host.__virtualUrl || _nativeDocumentUrl(doc);
    return [nid, url, _nativeNodeBaseUri(node), _realmFrameId];
  },
  member(key, receiver, args) {
    return _applyAdoptionMember(_adoptionMembers.get(key), receiver, args);
  },
  frame() { return _realmFrameId; },
  receive(pairs, source, root, doc, oldDocument) {
    const rootId = root._nid;
    const reactions = [];
    for (const [oldId, id] of pairs) {
      const retained = source.release(oldId);
      if (!retained) continue;
      const {node, binding, listeners, points, style, observers, childNodes} = retained;
      binding.id = id;
      binding.view = this;
      if (node.__customUpgraded) reactions.push(node);
      _cache.set(id, node);
      _adoptionBindings.set(node, binding);
      _hasAdoptionBindings = true;
      if (listeners) _eventTargetListeners.set(node, listeners);
      if (points) {
        points.registry = _rangePointSets;
        _rangePointSets.set(node, points);
      }
      for (const ref of source.iterators) {
        const state = ref.deref();
        if (state?.root !== node) continue;
        source.iterators.delete(ref);
        _iterators.add(ref);
        state.handle.registry = _iterators;
      }
      for (const observer of observers) {
        observer._targets.find(entry => entry.target === node).view = this;
        source.unobserve(observer);
        this.observe(observer);
      }
      if (style) _elementStyleSet(node, style);
      if (childNodes) _childListSet(_proxyChildLists, node, childNodes);
      if (oldId !== rootId) {
        node._treeDetachedExact = false;
        node._treeParentEpoch = -1;
        node._treeConnectedEpoch = -1;
      }
    }
    _seedDetachedTreeState(root);
    _adoptDetachedNode(root, doc);
    if (!_mayHaveShadowRoots) _mayHaveShadowRoots = _dom("has_shadow_roots") === "true";
    for (const element of reactions) {
      _adoptedCustomTags.add(element.localName);
      _customElementCallback(element, 'adoptedCallback', [oldDocument, doc]);
    }
  },
  release(id) {
    const node = _nodeCacheGet(id);
    if (!node) return null;
    const binding = _localAddress(node) || {id, view:this};
    _hasAdoptionBindings = true;
    _adoptionBindings.set(node, binding);
    const points = _rangePointSets.get(node);
    if (points) _rangePointSets.delete(node);
    const listeners = _eventTargetListeners.get(node);
    const style = _elementStyleGet(node);
    _cache.delete(id);
    _formStateLoaded.delete(id);
    delete _formValues[id];
    delete _formChecked[id];
    delete _formIndeterminate[id];
    const observers = _host.__mutationObservers.filter(observer => observer._targets.some(entry => entry.target === node));
    const childNodes = _ownChildList(node) || _childListGet(_proxyChildLists, node);
    return {node, binding, listeners, points, style, observers, childNodes};
  },
};

function _adoptAcrossFrames(node, document) {
  if (_nodeCacheGet(node._nid) === node) return;
  const source = _adoptionAuthority(node);
  if (!source) throw new TypeError("Expected a current DOM node");
  if (source === _adoptionView) return;
  const oldDocument = node.ownerDocument;
  if (node.parentNode) node.parentNode.removeChild(node);
  const pairs = __obscuraCore.ops.op_adopt_node(_realmFrameId, source.frame(), node._nid);
  if (!pairs.length) throw new DOMException("The source document is unavailable", "InvalidStateError");
  _adoptionView.receive(pairs, source, node, document, oldDocument);
}

function _routeAdoptionMember(key, fn, receiver, args) {
  const binding = _getAdoptionBinding(receiver);
  if (binding && binding.view !== _adoptionView) return binding.view.member(key, receiver, args);
  return _applyAdoptionMember(fn, receiver, args);
}

// One shape per `length`: a redefined `name` or `length` would move each member to V8 dictionary mode in every realm.
const _adoptionShapes = [
  (name, key, fn) => ({[name]() { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11, p12) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11, p12, p13) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
  (name, key, fn) => ({[name](p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11, p12, p13, p14) { return _hasAdoptionBindings ? _routeAdoptionMember(key, fn, this, arguments) : _applyAdoptionMember(fn, this, arguments); }})[name],
];

function _installAdoptionMembers() {
  const seen = new Set();
  for (const name of Object.getOwnPropertyNames(globalThis).sort()) {
    const type = Object.getOwnPropertyDescriptor(globalThis, name)?.value;
    if (typeof type !== 'function') continue;
    const proto = Object.getOwnPropertyDescriptor(type, 'prototype')?.value;
    if (!proto || seen.has(proto) || (proto !== Node.prototype && !Node.prototype.isPrototypeOf(proto))) continue;
    seen.add(proto);
    for (const property of Object.getOwnPropertyNames(proto)) {
      if (property === 'constructor' || property === '_nid') continue;
      const descriptor = Object.getOwnPropertyDescriptor(proto, property);
      if (!descriptor.configurable) continue;
      for (const field of ['value','get','set']) {
        const fn = descriptor[field];
        if (typeof fn !== 'function') continue;
        const key = name + '.' + property + '.' + field;
        _adoptionMembers.set(key, fn);
        const kind = field === 'value' ? 'op' : field;
        const shaped = !_wiInternal(property);
        const memberName = shaped ? _wiMemberName(kind, property) : fn.name;
        const length = shaped ? _wiMemberLength(kind, fn) : fn.length;
        descriptor[field] = _markNative(_adoptionShapes[length](memberName, key, fn));
      }
      Object.defineProperty(proto, property, descriptor);
    }
  }
}
