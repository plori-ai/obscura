const _geometryKind = new WeakMap();
const _pointSlots = new WeakMap();
const _rectSlots = new WeakMap();
const _quadSlots = new WeakMap();

function _geometryDictionary(value) {
  if (value == null) return {};
  if (typeof value !== 'object' && typeof value !== 'function') throw new TypeError('Expected a dictionary');
  return value;
}

function _coordinate(value, fallback) {
  return value === undefined ? fallback : +value;
}

function _pointFrom(Ctor, value) {
  const dict = _geometryDictionary(value);
  const w = _coordinate(dict.w, 1), x = _coordinate(dict.x, 0);
  const y = _coordinate(dict.y, 0), z = _coordinate(dict.z, 0);
  return new Ctor(x, y, z, w);
}

function _rectFrom(Ctor, value) {
  const dict = _geometryDictionary(value);
  const height = _coordinate(dict.height, 0), width = _coordinate(dict.width, 0);
  const x = _coordinate(dict.x, 0), y = _coordinate(dict.y, 0);
  return new Ctor(x, y, width, height);
}

class DOMPointReadOnly {
  constructor(x=0, y=0, z=0, w=1) {
    _pointSlots.set(this, [+x, +y, +z, +w]);
    _geometryKind.set(this, DOMPointReadOnly);
  }
  static fromPoint(other = {}) { return _pointFrom(DOMPointReadOnly, other); }
  matrixTransform(matrix = {}) {
    const [x,y,z,w] = _pointSlots.get(this);
    return DOMMatrix.fromMatrix(matrix).transformPoint({x,y,z,w});
  }
  toJSON() {
    const [x,y,z,w] = _pointSlots.get(this);
    return {x,y,z,w};
  }
}

class DOMPoint extends DOMPointReadOnly {
  constructor(...args) { super(...args); _geometryKind.set(this, DOMPoint); }
  static fromPoint(other = {}) { return _pointFrom(DOMPoint, other); }
}

function _rectEdge(slots, axis, limit) {
  const start = slots[axis];
  return limit(start, start + slots[axis + 2]);
}

class DOMRectReadOnly {
  constructor(x=0, y=0, width=0, height=0) {
    _rectSlots.set(this, [+x, +y, +width, +height]);
    _geometryKind.set(this, DOMRectReadOnly);
  }
  static fromRect(other = {}) { return _rectFrom(DOMRectReadOnly, other); }
  get top() { return _rectEdge(_rectSlots.get(this), 1, Math.min); }
  get right() { return _rectEdge(_rectSlots.get(this), 0, Math.max); }
  get bottom() { return _rectEdge(_rectSlots.get(this), 1, Math.max); }
  get left() { return _rectEdge(_rectSlots.get(this), 0, Math.min); }
  toJSON() {
    const slots = _rectSlots.get(this), [x,y,width,height] = slots;
    return {x,y,width,height,top:_rectEdge(slots,1,Math.min),right:_rectEdge(slots,0,Math.max),
      bottom:_rectEdge(slots,1,Math.max),left:_rectEdge(slots,0,Math.min)};
  }
}

class DOMRect extends DOMRectReadOnly {
  constructor(...args) { super(...args); _geometryKind.set(this, DOMRect); }
  static fromRect(other = {}) { return _rectFrom(DOMRect, other); }
}

function _geometryCoordinates(readOnly, mutable, slots, names) {
  for (const [index, name] of names.entries()) {
    const get = function() { return slots.get(this)[index]; };
    Object.defineProperty(readOnly.prototype, name, {get, configurable:true});
    Object.defineProperty(mutable.prototype, name, {get, configurable:true,
      set(value) { slots.get(this)[index] = +value; }});
  }
}

_geometryCoordinates(DOMPointReadOnly, DOMPoint, _pointSlots, ['x','y','z','w']);
_geometryCoordinates(DOMRectReadOnly, DOMRect, _rectSlots, ['x','y','width','height']);

class DOMQuad {
  constructor(p1={}, p2={}, p3={}, p4={}) {
    _geometryKind.set(this, DOMQuad);
    _quadSlots.set(this, [p1,p2,p3,p4].map(p => _pointFrom(DOMPoint, p)));
  }
  static fromRect(other = {}) {
    const {x,y,width,height} = _rectFrom(DOMRect, other);
    return new DOMQuad({x,y}, {x:x+width,y}, {x:x+width,y:y+height}, {x,y:y+height});
  }
  static fromQuad(other = {}) {
    const dict = _geometryDictionary(other);
    const quad = Object.create(DOMQuad.prototype);
    _geometryKind.set(quad, DOMQuad);
    _quadSlots.set(quad, ['p1','p2','p3','p4'].map(key => _pointFrom(DOMPoint, dict[key])));
    return quad;
  }
  get p1() { return _quadSlots.get(this)[0]; }
  get p2() { return _quadSlots.get(this)[1]; }
  get p3() { return _quadSlots.get(this)[2]; }
  get p4() { return _quadSlots.get(this)[3]; }
  getBounds() {
    const points = _quadSlots.get(this);
    const xs = points.map(p => _pointSlots.get(p)[0]), ys = points.map(p => _pointSlots.get(p)[1]);
    const x = Math.min(...xs), y = Math.min(...ys);
    return new DOMRect(x, y, Math.max(...xs)-x, Math.max(...ys)-y);
  }
  toJSON() {
    const [p1,p2,p3,p4] = _quadSlots.get(this);
    return {p1,p2,p3,p4};
  }
}

const _geometryImplementations = new Map();

function _geometryCall(method, implementations, receiver, args) {
  if (!implementations.has(_geometryKind.get(receiver))) throw new TypeError('Invalid geometry receiver');
  return Reflect.apply(method, receiver, args);
}

function _geometryMember(method, name, implementations) {
  return _shapedMethod(name, method.length, _geometryCall, method, implementations);
}

function _geometryInterface(Ctor, scope = globalThis) {
  const implementations = _geometryImplementations.get(Ctor.name) || new WeakSet();
  _geometryImplementations.set(Ctor.name, implementations);
  implementations.add(Ctor);
  _geometryImplementations.get(Object.getPrototypeOf(Ctor).name)?.add(Ctor);
  // The Web IDL pass shapes interfaces on the window global only; a worker scope keeps this shape.
  const worker = scope !== globalThis;
  if (worker) Object.defineProperty(Ctor.prototype, Symbol.toStringTag, {configurable:true, value:Ctor.name});
  Object.defineProperty(scope, Ctor.name, {configurable:true, writable:true, value:Ctor});
  for (const object of [Ctor.prototype, Ctor]) {
    for (const name of Object.getOwnPropertyNames(object)) {
      if (['constructor','prototype','length','name'].includes(name)) continue;
      const descriptor = Object.getOwnPropertyDescriptor(object, name);
      if (object === Ctor.prototype) {
        for (const key of ['value','get','set']) {
          if (typeof descriptor[key] === 'function') {
            descriptor[key] = _geometryMember(descriptor[key], key === 'value' ? name : key + ' ' + name, implementations);
          }
        }
      }
      Object.defineProperty(object, name, worker ? {...descriptor, enumerable:true} : descriptor);
    }
  }
}
for (const Ctor of [DOMPointReadOnly, DOMPoint, DOMRectReadOnly, DOMRect, DOMQuad]) _geometryInterface(Ctor);

for (const [name,Ctor] of [['SVGPoint',DOMPoint], ['SVGRect',DOMRect]])
  Object.defineProperty(globalThis, name, {configurable:true, writable:true, value:Ctor});

function _cloneGeometry(value, Ctor, seen) {
  let copy;
  if (Ctor === DOMPoint || Ctor === DOMPointReadOnly) copy = new Ctor(..._pointSlots.get(value));
  else if (Ctor === DOMRect || Ctor === DOMRectReadOnly) copy = new Ctor(..._rectSlots.get(value));
  else if (Ctor === DOMQuad) {
    copy = Object.create(DOMQuad.prototype);
    _geometryKind.set(copy, DOMQuad);
    _quadSlots.set(copy, _quadSlots.get(value).map(point => new DOMPoint(..._pointSlots.get(point))));
  } else if (_matrixValues.has(value)) {
    const values = _matrixValues.get(value);
    copy = new Ctor(_matrixIs2D.get(value) ? _affineIndices.map(i => values[i]) : values);
  } else {
    throw new DOMException('DOMRectList cannot be cloned', 'DataCloneError');
  }
  seen.set(value, copy);
  return copy;
}
