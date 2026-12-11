// Web IDL 3.7 and 3.13 property shapes, as Chromium's bindings install them (bind_gen/interface.py).
const _wiOwn = Object.getOwnPropertyDescriptor;
const _wiDefine = Object.defineProperty;
const _wiNames = Object.getOwnPropertyNames;
const _wiSymbols = Object.getOwnPropertySymbols;
const _wiProtoOf = Object.getPrototypeOf;
const _wiApply = Reflect.apply;
const _wiHasOwn = Object.prototype.hasOwnProperty;
const _wiObjectProto = Object.prototype;
const _wiExec = RegExp.prototype.exec;
const _wiNativeSource = /\{\s*\[native code\]\s*\}$/;
// Web IDL names interfaces and namespaces in UpperCamelCase; `console` is lowercase (Console Standard).
const _wiIdentifierCase = /^[A-Z]/;
const _wiIdentifier = /^[A-Za-z][0-9A-Za-z_-]*$/;
const _wiEngineName = /obscura/i;
const _wiShaped = new WeakSet();
const _wiRegistered = new WeakMap();
const _wiForwarders = new WeakMap();

function _wiMatch(re, text) { return _wiApply(_wiExec, re, [text]) !== null; }

// Indexed properties of the global (window[0] for a frame) are not Web IDL members.
function _wiInternal(key) {
  return typeof key === 'string' && (key[0] === '_' || _wiMatch(_wiEngineName, key) || !_wiMatch(_wiIdentifier, key));
}

function _wiHas(object, key) { return _wiApply(_wiHasOwn, object, [key]); }

// V8 built-ins used as members (Array.prototype.values) keep their own name and text.
function _wiIsScript(fn) { return !_wiMatch(_wiNativeSource, _wiApply(_origToString, fn, [])); }

function _wiKeyName(key) {
  return typeof key === 'symbol' ? '[' + (key.description || '') + ']' : key;
}

function _wiCallGetter(impl, unused, receiver) { return _wiApply(impl, receiver, []); }
function _wiCallSetter(impl, unused, receiver, args) { _wiApply(impl, receiver, [args[0]]); }
function _wiCallOperation(impl, unused, receiver, args) { return _wiApply(impl, receiver, args); }

function _wiForward(kind, name, impl, length) {
  return _shapedMethod(name, length, kind === 'get' ? _wiCallGetter : kind === 'set' ? _wiCallSetter : _wiCallOperation, impl);
}

function _wiMemberName(kind, key) { return kind === 'op' ? _wiKeyName(key) : kind + ' ' + _wiKeyName(key); }

function _wiMemberLength(kind, fn) { return kind === 'get' ? 0 : kind === 'set' ? 1 : fn.length; }

// An ordinary function's own `prototype` is non-configurable, so such a member gets a forwarder.
function _wiFunction(fn, kind, key, replaceable) {
  if (typeof fn !== 'function' || !_wiIsScript(fn)) return fn;
  const name = _wiMemberName(kind, key);
  const length = _wiMemberLength(kind, fn);
  const given = _nativeNameGet(fn);
  let out = fn;
  if (replaceable && (_wiHas(fn, 'prototype') || (given !== undefined && given !== name))) {
    let byName = _wiForwarders.get(fn);
    if (!byName) _wiForwarders.set(fn, byName = new Map());
    out = byName.get(name);
    if (!out) byName.set(name, out = _wiForward(kind, name, fn, length));
  } else if (given !== undefined) {
    return fn;
  } else {
    if (fn.name !== name) _wiDefine(fn, 'name', { value: name });
    if (fn.length !== length) _wiDefine(fn, 'length', { value: length });
  }
  _nativeNameSet(out, name);
  return out;
}

function _wiSame(a, b) {
  return a.enumerable === b.enumerable && a.configurable === b.configurable &&
    ('value' in b ? a.value === b.value && a.writable === b.writable : a.get === b.get && a.set === b.set);
}

function _webIdlMember(holder, key, place = 'proto', partner = null) {
  const d = _wiOwn(holder, key);
  if (!d) return;
  if (_wiInternal(key)) { _wiRegisterDescriptor(d, key); return; }
  if (typeof key === 'symbol') { _wiSymbolMember(holder, key, d); return; }
  const replaceable = d.configurable;
  let next;
  if ('value' in d) {
    const value = d.value;
    if (typeof value === 'function') {
      if (place !== 'proto' && _wiIsInterface(value, key)) return;
      next = { value: _wiFunction(value, 'op', key, replaceable), writable: true, enumerable: true, configurable: true };
    } else if (typeof value === 'number' && (place === 'static' || place === 'namespace' || (partner && _wiHas(partner, key)))) {
      next = { value, writable: false, enumerable: true, configurable: false };
      if (place === 'static' && partner && !_wiHas(partner, key)) _wiDefine(partner, key, next);
    } else {
      return;
    }
  } else {
    next = { get: _wiFunction(d.get, 'get', key, replaceable), set: _wiFunction(d.set, 'set', key, replaceable), enumerable: true, configurable: true };
  }
  if (!d.configurable) {
    if ('value' in d && d.writable && !next.writable) _wiDefine(holder, key, { writable: false });
    return;
  }
  if (!_wiSame(d, next)) _wiDefine(holder, key, next);
}

function _wiSymbolMember(holder, key, d) {
  if (!d.configurable) { _wiRegisterDescriptor(d, key); return; }
  if (key === Symbol.iterator || key === Symbol.asyncIterator) {
    if ('value' in d && typeof d.value === 'function') {
      const next = { value: _wiFunction(d.value, 'op', key, true), writable: true, enumerable: false, configurable: true };
      if (!_wiSame(d, next)) _wiDefine(holder, key, next);
    }
  } else if (key === Symbol.unscopables) {
    if ('value' in d && (d.enumerable || d.writable)) _wiDefine(holder, key, { value: d.value, writable: false, enumerable: false, configurable: true });
  } else if (key !== Symbol.toStringTag) {
    _wiRegisterDescriptor(d, key);
  }
}

function _wiRegisterDescriptor(d, key) {
  if ('value' in d) {
    if (typeof d.value === 'function' && _wiIsScript(d.value)) _markNative(d.value);
    return;
  }
  const name = _wiKeyName(key);
  if (typeof d.get === 'function' && _wiIsScript(d.get)) _markNativeAs(d.get, `function get ${name}() { [native code] }`);
  if (typeof d.set === 'function' && _wiIsScript(d.set)) _markNativeAs(d.set, `function set ${name}() { [native code] }`);
}

function _wiTag(object, id) {
  const d = _wiOwn(object, Symbol.toStringTag);
  // Prototypes that several interfaces share here compute the tag per instance.
  if (d && !('value' in d)) return;
  if (d && !d.configurable) return;
  if (!d || d.value !== id || d.writable || d.enumerable) {
    _wiDefine(object, Symbol.toStringTag, { value: id, writable: false, enumerable: false, configurable: true });
  }
}

function _wiIsInterface(fn, key) {
  const pd = _wiOwn(fn, 'prototype');
  const proto = pd && pd.value;
  if (!proto || (typeof proto !== 'object' && typeof proto !== 'function')) return false;
  if (_wiMatch(_wiIdentifierCase, key)) return true;
  return !pd.writable || _wiProtoOf(proto) !== _wiObjectProto || _wiNames(proto).length > 1 ||
    _wiNames(fn).some(name => name !== 'length' && name !== 'name' && name !== 'prototype');
}

function _wiIsNamespace(value, key) {
  return value !== null && typeof value === 'object' && _wiProtoOf(value) === _wiObjectProto &&
    (_wiMatch(_wiIdentifierCase, key) || key === 'console');
}

function _wiInterface(F, exposedAs) {
  if (!_wiIsScript(F)) return;
  const own = _wiOwn(globalThis, F.name);
  const id = own && own.value === F ? F.name : exposedAs;
  if (F.name !== id) _wiDefine(F, 'name', { value: id });
  _nativeNameSet(F, id);
  const pd = _wiOwn(F, 'prototype');
  if (pd.writable) _wiDefine(F, 'prototype', { writable: false });
  const P = pd.value;
  const ctor = _wiOwn(P, 'constructor');
  // A legacy factory function (Image) shares the prototype of the interface it creates.
  if (!ctor || ctor.value !== F || _wiShaped.has(P)) return;
  _wiShaped.add(P);
  if (ctor.enumerable && ctor.configurable) _wiDefine(P, 'constructor', { enumerable: false });
  for (const key of _wiNames(F)) {
    if (key !== 'length' && key !== 'name' && key !== 'prototype') _webIdlMember(F, key, 'static', P);
  }
  for (const key of _wiSymbols(F)) _webIdlMember(F, key, 'static', P);
  for (const key of _wiNames(P)) {
    if (key !== 'constructor') _webIdlMember(P, key, 'proto', F);
  }
  for (const key of _wiSymbols(P)) _webIdlMember(P, key, 'proto', F);
  _wiTag(P, id);
}

function _wiNamespace(object, id) {
  if (_wiShaped.has(object)) return;
  _wiShaped.add(object);
  for (const key of _wiNames(object)) _webIdlMember(object, key, 'namespace');
  _wiTag(object, id);
}

function _wiRegisterMembers(object, depth) {
  if (object === null || (typeof object !== 'object' && typeof object !== 'function') || object === globalThis || _wiShaped.has(object)) return;
  if (_wiRegistered.has(object) && _wiRegistered.get(object) >= depth) return;
  _wiRegistered.set(object, depth);
  const holders = [object];
  if (typeof object === 'function' && _wiHas(object, 'prototype') && object.prototype) holders.push(object.prototype);
  const proto = typeof object === 'object' ? _wiProtoOf(object) : null;
  if (proto && proto !== _wiObjectProto && !_wiShaped.has(proto) && !_wiRegistered.has(proto)) {
    _wiRegistered.set(proto, 0);
    holders.push(proto);
  }
  for (const holder of holders) {
    for (const key of _wiNames(holder)) {
      const d = _wiOwn(holder, key);
      if ('value' in d && typeof d.value !== 'function') {
        if (depth > 0 && !_wiInternal(key)) _wiRegisterMembers(d.value, depth - 1);
      } else {
        _wiRegisterDescriptor(d, key);
      }
    }
  }
}

// Window is [Global]: its attributes and operations are own properties of the global.
function _webIdlGlobal(key) {
  const d = _wiOwn(globalThis, key);
  if (!d || _wiInternal(key)) return;
  if ('value' in d && typeof d.value === 'function' && _wiIsInterface(d.value, key)) {
    if (d.configurable && d.enumerable) _wiDefine(globalThis, key, { enumerable: false });
    _wiInterface(d.value, key);
  } else if ('value' in d && _wiIsNamespace(d.value, key)) {
    if (d.configurable && d.enumerable) _wiDefine(globalThis, key, { enumerable: false });
    _wiNamespace(d.value, key);
  } else if ('value' in d && typeof d.value !== 'function') {
    _wiRegisterMembers(d.value, 1);
  } else {
    _webIdlMember(globalThis, key, 'global');
  }
}

function _webIdlShapeGlobal() {
  for (const key of _wiNames(globalThis)) {
    if (_wiInternal(key)) continue;
    const d = _wiOwn(globalThis, key);
    const base = _baselineGlobals.get(key);
    const unchanged = base !== undefined && ('value' in d
      ? 'value' in base && base.value === d.value
      : base.get === d.get && base.set === d.set);
    if (unchanged && !(typeof d.value === 'function' && _wiIsScript(d.value))) _wiRegisterMembers(d.value, 1);
    else _webIdlGlobal(key);
  }
}
