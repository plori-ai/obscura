const _svgUnits = ["?", "", "%", "em", "ex", "px", "cm", "mm", "in", "pt", "pc"];
// SVG 2 lengths are CSS lengths: the SVG unit types, and other CSS units reported as SVG_LENGTHTYPE_UNKNOWN.
const _svgLengthPattern = /^([+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?)(%|em|ex|px|cm|mm|in|pt|pc|q|rem|ch|vw|vh|vmin|vmax)?$/i;
class SVGLength {
  constructor(element=null, attribute="", initial="0", readOnly=false) {
    this._el=element; this._attr=attribute; this._initial=initial; this._readOnly=readOnly;
  }
  _check() {
    if (this._readOnly) throw new DOMException("Read-only SVG length","NoModificationAllowedError");
  }
  get valueAsString() {
    if (this._listValue !== undefined) return this._listValue;
    const text = (this._readOnly && this._el ? _svgAnimatedValue(this._el, this._attr) : null) ?? this._el?.getAttribute(this._attr);
    // A var() reference stays as written with unit type UNKNOWN and value 0, as in Chrome (svgwg issue 1038).
    return text != null && (_svgLengthPattern.test(text.trim()) || /^calc\(.*\)$/i.test(text.trim()) || /var\(/i.test(text)) ? text : this._initial;
  }
  set valueAsString(v) {
    this._check();
    if (this._listValue !== undefined) {
      this._list?._refresh();
      this._listValue = String(v);
      this._list?._write();
    } else if (this._el) this._el.setAttribute(this._attr, String(v)); else this._initial=String(v);
  }
  _parse() {
    return this.valueAsString.trim().match(_svgLengthPattern);
  }
  get unitType() { const match=this._parse(); return match ? Math.max(_svgUnits.indexOf((match[2] || "").toLowerCase()), 0) : 0; }
  get valueInSpecifiedUnits() { return Math.fround(+(this._parse()?.[1] || 0)); }
  set valueInSpecifiedUnits(v) { this.newValueSpecifiedUnits(this.unitType || 1,v); }
  _scale(unit) { return unit > 0 ? this._unitScale(_svgUnits[unit]) : 0; }
  _unitScale(unit) {
    unit = unit.toLowerCase();
    if (unit === "%") return this._el ? _svgPercentBasis(this._el, this._attr)/100 : 0;
    const font = el => el ? parseFloat(getComputedStyle(el).fontSize) || 16 : 16;
    const width = globalThis.innerWidth / 100, height = globalThis.innerHeight / 100;
    switch (unit) {
      case "em": return font(this._el);
      case "ex": {
        const xHeight = this._el && __obscuraCore.ops.op_font_x_height?.(this._el._nid, _realmFrameId);
        return Number.isFinite(xHeight) ? xHeight : font(this._el) / 2;
      }
      case "ch": return font(this._el) / 2;
      case "rem": return font(document.documentElement);
      case "vw": return width;
      case "vh": return height;
      case "vmin": return Math.min(width, height);
      case "vmax": return Math.max(width, height);
      case "q": return 96 / 101.6;
      default: return {"": 1, px: 1, cm: 96/2.54, mm: 96/25.4, in: 96, pt: 96/72, pc: 16}[unit] ?? 0;
    }
  }
  get value() {
    const text=this.valueAsString.trim();
    if (/^calc\(.*\)$/i.test(text)) {
      let total=0;
      for (const [, sign, number, unit] of text.slice(5, -1).matchAll(/([+-]?)\s*((?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?)(%|em|ex|px|cm|mm|in|pt|pc)?/gi)) {
        total+=(sign==="-" ? -1 : 1)*number*this._unitScale(unit || "");
      }
      return Math.fround(total);
    }
    const match=this._parse();
    return Math.fround(match ? Math.fround(+match[1]) * this._unitScale(match[2] || "") : 0);
  }
  set value(v) {
    this._check();
    const unit=this._parse()?.[2] || "";
    const scale=this._unitScale(unit);
    if (!Number.isFinite(+v)) throw new TypeError("Expected a finite number");
    if (!scale) { this.newValueSpecifiedUnits(1, +v); return; }
    this.valueAsString=String(+v/scale)+unit;
  }
  newValueSpecifiedUnits(unit,v) {
    this._check();
    if (!Number.isInteger(unit) || unit<1 || unit>=_svgUnits.length) throw new DOMException("Unknown length unit","NotSupportedError");
    if (!Number.isFinite(+v)) throw new TypeError("Expected a finite number");
    this.valueAsString=String(+v)+_svgUnits[unit];
  }
  convertToSpecifiedUnits(unit) {
    this._check();
    if (!this.unitType || !this._scale(unit)) throw new DOMException("Unresolved length","NotSupportedError");
    this.newValueSpecifiedUnits(unit,this.value/this._scale(unit));
  }
}
for (const [index,name] of ["UNKNOWN","NUMBER","PERCENTAGE","EMS","EXS","PX","CM","MM","IN","PT","PC"].entries()) {
  for (const target of [SVGLength,SVGLength.prototype]) Object.defineProperty(target,"SVG_LENGTHTYPE_"+name,{value:index,enumerable:true});
}
globalThis.SVGLength=SVGLength;
class SVGAnimatedLength {
  constructor(el,attr,initial) {
    Object.defineProperties(this,{
      baseVal:{value:new SVGLength(el,attr,initial),enumerable:true},
      animVal:{value:new SVGLength(el,attr,initial,true),enumerable:true},
    });
  }
}
globalThis.SVGAnimatedLength=SVGAnimatedLength;
// Reflected SVG 2 length attributes and their initial values.
const _svgRegion = {x: "-10%", y: "-10%", width: "120%", height: "120%"};
const _svgPrimitiveRegion = {x: "0%", y: "0%", width: "100%", height: "100%"};
for (const [type, initials] of [
  [SVGRectElement, {x: "0", y: "0", width: "0", height: "0", rx: "0", ry: "0"}],
  [SVGCircleElement, {cx: "0", cy: "0", r: "0"}], [SVGEllipseElement, {cx: "0", cy: "0", rx: "0", ry: "0"}],
  [SVGLineElement, {x1: "0", y1: "0", x2: "0", y2: "0"}],
  [SVGImageElement, {x: "0", y: "0", width: "0", height: "0"}],
  [SVGForeignObjectElement, {x: "0", y: "0", width: "0", height: "0"}],
  [SVGUseElement, {x: "0", y: "0", width: "0", height: "0"}],
  [SVGSVGElement, {x: "0", y: "0", width: "100%", height: "100%"}],
  [SVGPatternElement, {x: "0", y: "0", width: "0", height: "0"}],
  [SVGLinearGradientElement, {x1: "0%", y1: "0%", x2: "100%", y2: "0%"}],
  [SVGRadialGradientElement, {cx: "50%", cy: "50%", r: "50%", fx: "50%", fy: "50%", fr: "0%"}],
  [SVGFilterElement, _svgRegion], [SVGMaskElement, _svgRegion],
  [SVGMarkerElement, {refX: "0", refY: "0", markerWidth: "3", markerHeight: "3"}],
  [SVGTextContentElement, {textLength: "0"}], [SVGTextPathElement, {startOffset: "0"}],
  ...Object.entries(_feClasses).filter(([name]) => !["DistantLight", "PointLight", "SpotLight", "MergeNode"].includes(name))
    .map(([, type]) => [type, _svgPrimitiveRegion]),
]) for (const [attr, initial] of Object.entries(initials)) {
  _svgReflect(type.prototype, attr, el => new SVGAnimatedLength(el, attr, initial));
}
SVGSVGElement.prototype.createSVGLength=function() { return new SVGLength(); };
SVGSVGElement.prototype.createSVGPoint=function() { return new DOMPoint(); };
SVGSVGElement.prototype.createSVGRect=function() { return new DOMRect(); };


const _svgStringLists = new WeakMap();
function _svgStrings(list) {
  const state = _svgStringLists.get(list);
  const text = state.element.getAttribute(state.attribute) || '';
  if (text !== state.text) {
    state.text = text;
    state.values = state.attribute === 'systemLanguage'
      ? text.split(',').map(value => value.trim()).filter(Boolean)
      : _splitAsciiWhitespace(text);
  }
  return state;
}
function _writeSvgStrings(state, values) {
  state.values = values;
  state.text = values.join(state.attribute === 'systemLanguage' ? ',' : ' ');
  state.element.setAttribute(state.attribute, state.text);
}
function _svgListIndex(key) {
  return typeof key === 'string' && String(key >>> 0) === key && key !== '4294967295';
}
// SVG 2 lists have an indexed property getter and setter (getItem and replaceItem).
function _svgIndexedList(items) {
  return {
    get(target, key, receiver) {
      return _svgListIndex(key) ? items(target)[key] : Reflect.get(target, key, receiver);
    },
    set(target, key, value, receiver) {
      if (!_svgListIndex(key)) return Reflect.set(target, key, value, receiver);
      target.replaceItem(value, Number(key));
      return true;
    },
    has(target, key) {
      return _svgListIndex(key) ? Number(key) < items(target).length : Reflect.has(target, key);
    },
    ownKeys(target) {
      return [...items(target).keys()].map(String).concat(Reflect.ownKeys(target));
    },
    getOwnPropertyDescriptor(target, key) {
      if (!_svgListIndex(key)) return Reflect.getOwnPropertyDescriptor(target, key);
      if (Number(key) < items(target).length) return {value: target.getItem(Number(key)), enumerable: true, writable: true, configurable: true};
    },
  };
}
const _svgStringListIndex = _svgIndexedList(target => _svgStrings(target).values);
const _svgLiveListIndex = _svgIndexedList(target => target._refresh());
class SVGStringList {
  constructor(key, element, attribute) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    const state = {element, attribute};
    const list = new Proxy(this, _svgStringListIndex);
    _svgStringLists.set(this, state);
    _svgStringLists.set(list, state);
    return list;
  }
  get length() { return _svgStrings(this).values.length; }
  get numberOfItems() { return this.length; }
  getItem(index) {
    const values = _svgStrings(this).values;
    index = index >>> 0;
    if (index >= values.length) throw new DOMException('String index out of range', 'IndexSizeError');
    return values[index];
  }
  clear() { _writeSvgStrings(_svgStrings(this), []); }
  initialize(value) {
    value = String(value);
    _writeSvgStrings(_svgStrings(this), [value]);
    return value;
  }
  insertItemBefore(value, index) {
    value = String(value);
    const state = _svgStrings(this);
    state.values.splice(index >>> 0, 0, value);
    _writeSvgStrings(state, state.values);
    return value;
  }
  appendItem(value) { return this.insertItemBefore(value, this.length); }
  replaceItem(value, index) {
    value = String(value);
    this.getItem(index);
    const state = _svgStrings(this);
    state.values[index >>> 0] = value;
    _writeSvgStrings(state, state.values);
    return value;
  }
  removeItem(index) {
    const value = this.getItem(index);
    const state = _svgStrings(this);
    state.values.splice(index >>> 0, 1);
    _writeSvgStrings(state, state.values);
    return value;
  }
  *[Symbol.iterator]() { for (let i = 0; i < this.length; i++) yield this.getItem(i); }
}
globalThis.SVGStringList = SVGStringList;
for (const type of [SVGGraphicsElement, SVGAnimationElement, SVGPatternElement]) {
  for (const attribute of ['systemLanguage', 'requiredExtensions']) {
    _svgReflect(type.prototype, attribute, element => new SVGStringList(_svgStringKey, element, attribute));
  }
}

function _svgAnimatedValue(element, attribute) {
  return __obscuraCore.ops.op_svg_animated_value?.(_realmFrameId, element._nid, attribute);
}

function _svgTime(element, action, value = 0) {
  return __obscuraCore.ops.op_svg_timeline?.(_realmFrameId, element._nid, action, value);
}

const _svgTimingObservers = new Set();
const _svgTimingPhase = new WeakMap();
const _svgTimeHandlers = new WeakMap();
let _svgEventTimer = null;
function _watchSvgTiming(element) {
  if (_svgTimingPhase.has(element)) return;
  _svgTimingPhase.set(element, {phase: -1, start: NaN});
  _svgTimingObservers.add(new WeakRef(element));
  if (_frameClock === null && _svgEventTimer === null)
    _svgEventTimer = setTimeout(_sampleSvgTimingEvents, 0);
}
function _sampleSvgTimingEvents() {
  clearTimeout(_svgEventTimer);
  _svgEventTimer = null;
  let delay = Infinity;
  for (const ref of _svgTimingObservers) {
    const element = ref.deref();
    if (!element) { _svgTimingObservers.delete(ref); continue; }
    if (!element.isConnected) continue;
    const phase = _svgTime(element, 'phase');
    const start = phase >= 0 ? _svgTime(element, 'start') : NaN;
    const prev = _svgTimingPhase.get(element);
    if (phase !== prev.phase || !Object.is(start, prev.start)) {
      const type = phase < 0 ? 'endEvent' : start !== prev.start ? 'beginEvent' : 'repeatEvent';
      _svgTimingPhase.set(element, {phase, start});
      setTimeout(() => element.dispatchEvent(new Event(type)), 0);
    }
    if (_frameClock === null) delay = Math.min(delay, _svgTime(element, 'next'));
  }
  if (Number.isFinite(delay))
    _svgEventTimer = setTimeout(_sampleSvgTimingEvents, Math.max(1, Math.min(2147483647, Math.ceil(delay * 1000))));
}

function _svgControl(element, action, seconds = 0) {
  seconds = Math.fround(Number(seconds));
  if (!Number.isFinite(seconds)) throw new TypeError('Expected a finite time');
  _svgTime(element, action, seconds);
  _domMutationEpoch++;
  if (_svgTimingObservers.size) _sampleSvgTimingEvents();
}

Object.assign(SVGSVGElement.prototype, {
  getCurrentTime() { return _svgTime(this, 'time'); },
  setCurrentTime(seconds) { _svgControl(this, 'seek', seconds); },
  pauseAnimations() { _svgControl(this, 'pause'); },
  unpauseAnimations() { _svgControl(this, 'unpause'); },
  animationsPaused() { return Boolean(_svgTime(this, 'paused')); },
});
Object.assign(SVGAnimationElement.prototype, {
  getCurrentTime() { return _svgTime(this, 'time'); },
  getStartTime() {
    const value = _svgTime(this, 'start');
    if (!Number.isFinite(value)) throw new DOMException('Unresolved start time', 'InvalidStateError');
    return value;
  },
  getSimpleDuration() {
    const value = _svgTime(this, 'duration');
    if (!Number.isFinite(value)) throw new DOMException('Indefinite simple duration', 'NotSupportedError');
    return value;
  },
  beginElement() { _svgControl(this, 'begin'); },
  beginElementAt(offset) { _svgControl(this, 'begin', offset); },
  endElement() { _svgControl(this, 'end'); },
  endElementAt(offset) { _svgControl(this, 'end', offset); },
  addEventListener(type, callback, options) {
    SVGElement.prototype.addEventListener.call(this, type, callback, options);
    if (['beginEvent', 'endEvent', 'repeatEvent'].includes(type)) _watchSvgTiming(this);
  },
});
for (const [name, type] of [['onbegin', 'beginEvent'], ['onend', 'endEvent'], ['onrepeat', 'repeatEvent']]) {
  Object.defineProperty(SVGAnimationElement.prototype, name, {
    configurable: true, enumerable: true, get() { return _svgTimeHandlers.get(this)?.[name] ?? null; },
    set(callback) {
      let handlers = _svgTimeHandlers.get(this);
      if (!handlers) _svgTimeHandlers.set(this, handlers = {});
      if (handlers[name]) this.removeEventListener(type, handlers[name]);
      handlers[name] = typeof callback === 'function' ? callback : null;
      if (handlers[name]) this.addEventListener(type, handlers[name]);
    },
  });
}
Object.defineProperty(SVGAnimationElement.prototype, 'targetElement', {
  configurable: true, enumerable: true, get() {
    const href = this.getAttribute('href') ?? this.getAttribute('xlink:href');
    if (href == null) return this.parentElement instanceof SVGElement ? this.parentElement : null;
    const target = href.startsWith('#') && this.ownerDocument.getElementById(href.slice(1));
    return target instanceof SVGElement ? target : null;
  },
});
for (const attr of ['xChannelSelector', 'yChannelSelector']) {
  _svgReflect(_feClasses.DisplacementMap.prototype, attr,
    el => new SVGAnimatedEnumeration(el, attr, ['R', 'G', 'B', 'A'], 4));
}
for (const [index, name] of ['UNKNOWN', 'R', 'G', 'B', 'A'].entries()) {
  for (const target of [_feClasses.DisplacementMap, _feClasses.DisplacementMap.prototype])
    Object.defineProperty(target, 'SVG_CHANNEL_' + name, {value: index, enumerable: true});
}

const _svgTransformTypes = ['', 'matrix', 'translate', 'scale', 'rotate', 'skewX', 'skewY'];
const _svgTransformCounts = [[], [6], [1, 2], [1, 2], [1, 3], [1], [1]];
function _svgTransformArguments(text) {
  const tokens = text.trim().split(/[\s,]+/);
  return tokens.every(token => /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(token))
    ? tokens.map(Number) : [];
}

let _SVGTransformMatrix;
function _svgTransformMatrix(transform) {
  if (!_SVGTransformMatrix) {
    _SVGTransformMatrix = class extends DOMMatrix {};
    for (const key of ['a', 'b', 'c', 'd', 'e', 'f', 'm11', 'm12', 'm21', 'm22', 'm41', 'm42']) {
      const base = Object.getOwnPropertyDescriptor(DOMMatrix.prototype, key);
      Object.defineProperty(_SVGTransformMatrix.prototype, key, {get: base.get, configurable: true, enumerable: true, set(value) {
        base.set.call(this, value);
        this._transform?._fromMatrix(this);
      }});
    }
    for (const name of Object.getOwnPropertyNames(DOMMatrix.prototype)) {
      if (!name.endsWith('Self') && name !== 'setMatrixValue') continue;
      const method = DOMMatrix.prototype[name];
      _SVGTransformMatrix.prototype[name] = function(...args) {
        const result = method.apply(this, args);
        this._transform?._fromMatrix(this);
        return result;
      };
    }
  }
  const matrix = new _SVGTransformMatrix();
  matrix._transform = transform;
  return matrix;
}

class SVGTransform {
  constructor(key, type = 1, values = [1, 0, 0, 1, 0, 0]) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._type = type;
    this._values = values;
  }
  get type() { return this._type; }
  get angle() { return this.type >= 4 ? this._values[0] : 0; }
  get matrix() {
    if (!this._matrix) {
      this._matrix = _svgTransformMatrix(this);
      this._syncMatrix();
    }
    return this._matrix;
  }
  _syncMatrix() {
    const values = _matrixValues.get(this._matrix);
    __obscuraCore.ops.op_svg_transform(this._serialize()).forEach((value, i) => { values[[0, 1, 4, 5, 12, 13][i]] = value; });
    _matrixAxis.set(this._matrix, false);
  }
  _fromMatrix(m) { this._set(1, [m.a, m.b, m.c, m.d, m.e, m.f]); }
  _serialize() { return _svgTransformTypes[this.type] + '(' + this._values.join(' ') + ')'; }
  _set(type, values) {
    this._list?._refresh();
    if (this._list?._readOnly) throw new DOMException('Read-only SVG transform', 'NoModificationAllowedError');
    values = values.map(Number);
    if (!values.every(Number.isFinite)) throw new TypeError('Expected finite transform components');
    this._type = type;
    this._values = values;
    if (this._matrix) this._syncMatrix();
    this._list?._write();
  }
  setMatrix(m) { this._set(1, [m.a, m.b, m.c, m.d, m.e, m.f]); }
  setTranslate(x, y) { this._set(2, [x, y]); }
  setScale(x, y) { this._set(3, [x, y]); }
  setRotate(angle, cx, cy) { this._set(4, [angle, cx, cy]); }
  setSkewX(angle) { this._set(5, [angle]); }
  setSkewY(angle) { this._set(6, [angle]); }
}
for (const [index, type] of ['UNKNOWN', 'MATRIX', 'TRANSLATE', 'SCALE', 'ROTATE', 'SKEWX', 'SKEWY'].entries()) {
  for (const target of [SVGTransform, SVGTransform.prototype])
    Object.defineProperty(target, 'SVG_TRANSFORM_' + type, {value: index, enumerable: true});
}
globalThis.SVGTransform = SVGTransform;

function _svgParseTransforms(text) {
  const pattern = /\s*(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^()]*)\)\s*(?:,\s*)?/gy;
  const result = [];
  while (pattern.lastIndex < text.length) {
    const match = pattern.exec(text);
    if (!match) return [];
    const type = _svgTransformTypes.indexOf(match[1]);
    const values = _svgTransformArguments(match[2]);
    if (!_svgTransformCounts[type].includes(values.length)) return [];
    result.push(new SVGTransform(_svgStringKey, type, values));
  }
  return result;
}

class _SVGLiveList {
  constructor() { return new Proxy(this, _svgLiveListIndex); }
  _editable() {
    if (this._readOnly) throw new DOMException('Read-only SVG list', 'NoModificationAllowedError');
    return this._refresh();
  }
  get length() { return this._refresh().length; }
  get numberOfItems() { return this.length; }
  getItem(index) {
    const item = this._refresh()[index >>> 0];
    if (!item) throw new DOMException('SVG list index out of range', 'IndexSizeError');
    return item;
  }
  clear() {
    for (const item of this._editable()) item._list = null;
    this._items = [];
    this._write();
  }
  initialize(item) {
    this._editable();
    item = this._take(item);
    for (const old of this._items) old._list = null;
    this._items = [item];
    this._write();
    return item;
  }
  insertItemBefore(item, index) {
    const items = this._editable();
    item = this._take(item);
    items.splice(index >>> 0, 0, item);
    this._write();
    return item;
  }
  appendItem(item) { return this.insertItemBefore(item, this.length); }
  replaceItem(item, index) {
    this._editable();
    const old = this.getItem(index);
    item = this._take(item);
    old._list = null;
    this._items[index >>> 0] = item;
    this._write();
    return item;
  }
  removeItem(index) {
    this._editable();
    const item = this.getItem(index);
    this._items.splice(index >>> 0, 1);
    item._list = null;
    this._write();
    return item;
  }
  *[Symbol.iterator]() { yield* this._refresh(); }
  // As in Chrome, a changed attribute replaces every item; the previous items are detached.
  _replace(fresh) {
    for (const item of this._items) item._list = null;
    this._items = fresh;
    for (const item of fresh) item._list = this;
  }
}

// DOMPoint and DOMMatrix are defined after this module, so their live subclasses are created on first use.
let _SVGListPoint;
function _svgListPoint(x, y) {
  _SVGListPoint ??= class extends DOMPoint {
    get x() { return _pointSlots.get(this)[0]; }
    set x(value) { this._change(() => { _pointSlots.get(this)[0] = Number(value); }); }
    get y() { return _pointSlots.get(this)[1]; }
    set y(value) { this._change(() => { _pointSlots.get(this)[1] = Number(value); }); }
    _change(write) {
      this._list?._refresh();
      if (this._list?._readOnly) throw new DOMException('Read-only point list', 'NoModificationAllowedError');
      write();
      this._list?._write();
    }
  };
  return new _SVGListPoint(x, y);
}
class SVGPointList extends _SVGLiveList {
  constructor(el, readOnly) {
    super();
    this._el = el;
    this._readOnly = readOnly;
    this._items = [];
  }
  _refresh() {
    const text = (this._readOnly ? _svgAnimatedValue(this._el, 'points') : null) ?? this._el.getAttribute('points') ?? '';
    if (this._text !== text) {
      this._text = text;
      this._replace(__obscuraCore.ops.op_svg_points(text).map(([x, y]) => _svgListPoint(x, y)));
    }
    return this._items;
  }
  _write() {
    if (this._readOnly) throw new DOMException('Read-only point list', 'NoModificationAllowedError');
    this._text = this._items.map(p => p.x + ' ' + p.y).join(' ');
    this._el.setAttribute('points', this._text);
  }
  _take(item) {
    if (!(item instanceof DOMPoint)) throw new TypeError('Expected a DOMPoint');
    const point = item._list || !(item instanceof _SVGListPoint) ? _svgListPoint(item.x, item.y) : item;
    point._list = this;
    return point;
  }
}
globalThis.SVGPointList=SVGPointList;
for (const type of [SVGPolylineElement,SVGPolygonElement]) {
  _svgReflect(type.prototype,"points",el=>new SVGPointList(el,false));
  _svgReflect(type.prototype,"animatedPoints",el=>new SVGPointList(el,true));
}

class SVGTransformList extends _SVGLiveList {
  constructor(key, el, readOnly, attribute = 'transform') {
    super();
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._readOnly = readOnly;
    this._attribute = attribute;
    this._items = [];
  }
  _refresh() {
    const text = (this._readOnly ? _svgAnimatedValue(this._el, this._attribute) : null) ?? this._el.getAttribute(this._attribute) ?? '';
    if (this._text !== text) {
      this._text = text;
      this._replace(_svgParseTransforms(text.trim()));
    }
    return this._items;
  }
  _write() {
    this._text = this._items.map(item => item._serialize()).join(' ');
    this._el.setAttribute(this._attribute, this._text);
  }
  _take(item) {
    if (!(item instanceof SVGTransform)) throw new TypeError('Expected an SVGTransform');
    if (item._list) item = new SVGTransform(_svgStringKey, item.type, [...item._values]);
    item._list = this;
    return item;
  }
  createSVGTransformFromMatrix(matrix) {
    const item = new SVGTransform(_svgStringKey);
    item.setMatrix(matrix);
    return item;
  }
  consolidate() {
    if (!this._editable().length) return null;
    return this.initialize(this.createSVGTransformFromMatrix(new DOMMatrix(__obscuraCore.ops.op_svg_transform(this._text))));
  }
}
globalThis.SVGTransformList = SVGTransformList;
class SVGAnimatedTransformList {
  constructor(key, el, attribute = 'transform') {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    Object.defineProperties(this, {
      baseVal: {value: new SVGTransformList(key, el, false, attribute), enumerable: true},
      animVal: {value: new SVGTransformList(key, el, true, attribute), enumerable: true},
    });
  }
}
globalThis.SVGAnimatedTransformList = SVGAnimatedTransformList;
_svgReflect(SVGGraphicsElement.prototype, 'transform', el => new SVGAnimatedTransformList(_svgStringKey, el));
_svgReflect(SVGGradientElement.prototype, 'gradientTransform', el => new SVGAnimatedTransformList(_svgStringKey, el, 'gradientTransform'));
_svgReflect(SVGPatternElement.prototype, 'patternTransform', el => new SVGAnimatedTransformList(_svgStringKey, el, 'patternTransform'));
SVGSVGElement.prototype.createSVGMatrix = function() { return new DOMMatrix([1, 0, 0, 1, 0, 0]); };
SVGSVGElement.prototype.createSVGTransform = function() { return new SVGTransform(_svgStringKey); };
SVGSVGElement.prototype.createSVGTransformFromMatrix = SVGTransformList.prototype.createSVGTransformFromMatrix;

function _svgTextCells(element) {
  return __obscuraCore.ops.op_svg_text_cells?.(_realmFrameId, element._nid) ?? [];
}
function _svgTextCell(cells, index) {
  const cell = cells[index >>> 0];
  if (!cell) throw new DOMException('Character index out of range', 'IndexSizeError');
  return cell;
}
function _svgTextLength(cells) {
  return cells.reduce((sum, cell) => sum + cell[8], 0);
}
Object.assign(SVGTextContentElement.prototype, {
  getNumberOfChars() { return _svgTextCells(this).length; },
  getComputedTextLength() { return Math.max(0, _svgTextLength(_svgTextCells(this))); },
  getSubStringLength(start, count) {
    const cells = _svgTextCells(this);
    start = start >>> 0;
    _svgTextCell(cells, start);
    const range = cells.slice(start, start + (count >>> 0));
    const length = _svgTextLength(range);
    return range.length === 1 ? Math.abs(length) : Math.max(0, length);
  },
  getStartPositionOfChar(index) {
    const [x, y] = _svgTextCell(_svgTextCells(this), index);
    return new DOMPoint(x, y);
  },
  getEndPositionOfChar(index) {
    const [, , x, y] = _svgTextCell(_svgTextCells(this), index);
    return new DOMPoint(x, y);
  },
  getExtentOfChar(index) {
    const [, , , , left, top, right, bottom] = _svgTextCell(_svgTextCells(this), index);
    return new DOMRect(left, top, right-left, bottom-top);
  },
  getCharNumAtPosition(point) {
    const x = Number(point.x ?? 0), y = Number(point.y ?? 0);
    return _svgTextCells(this).findIndex(([, , , , l, t, r, b]) => l <= x && x < r && t <= y && y < b);
  },
});

function _svgLengthTokens(text) {
  const tokens = text.trim().split(/[\s,]+/);
  return tokens.every(t => /^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?(?:px|em|ex|mm|cm|in|pt|pc|%)?$/i.test(t)) ? tokens : [];
}
class SVGLengthList extends _SVGLiveList {
  constructor(key, el, attr, readOnly) {
    super();
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._attr = attr;
    this._readOnly = readOnly;
    this._items = [];
  }
  _refresh() {
    const text = (this._readOnly ? _svgAnimatedValue(this._el, this._attr) : null) ?? this._el.getAttribute(this._attr) ?? '';
    if (this._text !== text) {
      for (const item of this._items) item._list = null;
      this._items = _svgLengthTokens(text).map(token => {
        const item = new SVGLength(this._el, this._attr, token, this._readOnly);
        item._list = this;
        item._listValue = token;
        return item;
      });
      this._text = text;
    }
    return this._items;
  }
  _write() {
    this._text = this._items.map(item => item._listValue).join(' ');
    this._el.setAttribute(this._attr, this._text);
  }
  _take(item) {
    if (!(item instanceof SVGLength)) throw new TypeError('Expected an SVGLength');
    const token = item.valueAsString;
    if (item._list || item._el) item = new SVGLength(this._el, this._attr, token);
    item._el = this._el;
    item._attr = this._attr;
    item._list = this;
    item._listValue = token;
    return item;
  }
}
globalThis.SVGLengthList = SVGLengthList;
class SVGAnimatedLengthList {
  constructor(key, el, attr) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    Object.defineProperties(this, {
      baseVal: {value: new SVGLengthList(key, el, attr, false), enumerable: true},
      animVal: {value: new SVGLengthList(key, el, attr, true), enumerable: true},
    });
  }
}
globalThis.SVGAnimatedLengthList = SVGAnimatedLengthList;
for (const attr of ['x', 'y', 'dx', 'dy']) {
  _svgReflect(SVGTextPositioningElement.prototype, attr, el => new SVGAnimatedLengthList(_svgStringKey, el, attr));
}
class SVGAnimatedRect {
  constructor(key, el, attr) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    const rect = readOnly => {
      const result = new DOMRect();
      const values = () => {
        const text = (readOnly ? _svgAnimatedValue(el, attr) : null) ?? el.getAttribute(attr) ?? '';
        const numbers = _svgTransformArguments(text);
        return numbers.length === 4 ? numbers : [0, 0, 0, 0];
      };
      ['x', 'y', 'width', 'height'].forEach((name, i) => Object.defineProperty(result, name, {
        enumerable: true, configurable: true, get: () => values()[i],
        set(value) {
          if (readOnly) throw new DOMException('Read-only SVG rectangle', 'NoModificationAllowedError');
          const next = values();
          next[i] = Math.fround(value);
          if (!Number.isFinite(next[i])) throw new TypeError('Expected a finite coordinate');
          el.setAttribute(attr, next.join(' '));
        },
      }));
      return result;
    };
    Object.defineProperties(this, {
      baseVal: {value: rect(false), enumerable: true}, animVal: {value: rect(true), enumerable: true},
    });
  }
}
globalThis.SVGAnimatedRect = SVGAnimatedRect;
for (const type of [SVGSVGElement, SVGSymbolElement, SVGViewElement, SVGMarkerElement, SVGPatternElement]) {
  _svgReflect(type.prototype, 'viewBox', el => new SVGAnimatedRect(_svgStringKey, el, 'viewBox'));
}

class SVGAnimatedBoolean {
  constructor(key, el, attribute) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._attribute = attribute;
  }
  get baseVal() { return this._el.getAttribute(this._attribute) === 'true'; }
  set baseVal(v) { this._el.setAttribute(this._attribute, v ? 'true' : 'false'); }
  get animVal() { return (_svgAnimatedValue(this._el, this._attribute) ?? this._el.getAttribute(this._attribute)) === 'true'; }
}

class SVGAnimatedInteger extends SVGAnimatedNumber {
  get baseVal() { return Math.trunc(super.baseVal); }
  set baseVal(v) { super.baseVal = Number(v) | 0; }
  get animVal() { return Math.trunc(super.animVal); }
}

class SVGNumber {
  constructor(key, value = 0, readOnly = false) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._value = value;
    this._readOnly = readOnly;
  }
  get value() { return this._value; }
  set value(v) {
    if (this._readOnly) throw new DOMException('Read-only SVG number', 'NoModificationAllowedError');
    v = Math.fround(v);
    if (!Number.isFinite(v)) throw new TypeError('Expected a finite number');
    this._value = v;
    this._list?._write();
  }
}

class SVGNumberList extends _SVGLiveList {
  constructor(key, el, attribute, readOnly) {
    super();
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._attribute = attribute;
    this._readOnly = readOnly;
    this._items = [];
  }
  _refresh() {
    const animated = this._readOnly ? _svgAnimatedValue(this._el, this._attribute) : null;
    const text = animated ?? this._el.getAttribute(this._attribute) ?? '';
    if (text !== this._text) {
      for (const item of this._items) item._list = null;
      this._items = _svgTransformArguments(text).map(v => {
        const item = new SVGNumber(_svgStringKey, v, this._readOnly);
        item._list = this;
        return item;
      });
      this._text = text;
    }
    return this._items;
  }
  _take(item) {
    if (!(item instanceof SVGNumber)) throw new TypeError('Expected an SVGNumber');
    if (item._list || item._readOnly) item = new SVGNumber(_svgStringKey, item.value);
    item._list = this;
    return item;
  }
  _write() {
    this._text = this._items.map(item => item.value).join(' ');
    this._el.setAttribute(this._attribute, this._text);
  }
}

function _svgValuePair(object, make) {
  Object.defineProperties(object, { baseVal: { value: make(false), enumerable: true }, animVal: { value: make(true), enumerable: true } });
}
class SVGAnimatedNumberList {
  constructor(key, element, attr) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    _svgValuePair(this, readOnly => new SVGNumberList(key, element, attr, readOnly));
  }
}

const _svgAlignments = ['unknown', 'none', 'xMinYMin', 'xMidYMin', 'xMaxYMin', 'xMinYMid', 'xMidYMid', 'xMaxYMid', 'xMinYMax', 'xMidYMax', 'xMaxYMax'];
class SVGPreserveAspectRatio {
  constructor(key, el, readOnly) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._readOnly = readOnly;
  }
  _value() {
    const raw = (this._readOnly ? _svgAnimatedValue(this._el, 'preserveAspectRatio') : null) ?? this._el.getAttribute('preserveAspectRatio') ?? '';
    const [a, m, extra] = raw.trim().split(/\s+/);
    return !_svgAlignments.includes(a) || a === 'unknown' || (m && m !== 'meet' && m !== 'slice') || extra ? [6, 1] : [_svgAlignments.indexOf(a), m === 'slice' ? 2 : 1];
  }
  _change(index, value, max) {
    if (this._readOnly) throw new DOMException('Read-only aspect ratio', 'NoModificationAllowedError');
    value = Number(value) >>> 0;
    if (!value || value > max) throw new TypeError('Invalid aspect ratio');
    const pair = this._value();
    pair[index] = value;
    this._el.setAttribute('preserveAspectRatio', _svgAlignments[pair[0]] + (pair[1] === 2 ? ' slice' : ' meet'));
  }
  get align() { return this._value()[0]; }
  set align(v) { this._change(0, v, 10); }
  get meetOrSlice() { return this._value()[1]; }
  set meetOrSlice(v) { this._change(1, v, 2); }
}
for (const [prefix, values] of [['SVG_PRESERVEASPECTRATIO_', _svgAlignments], ['SVG_MEETORSLICE_', ['unknown','meet','slice']]]) {
  values.forEach((v, i) => {
    for (const obj of [SVGPreserveAspectRatio, SVGPreserveAspectRatio.prototype]) {
      Object.defineProperty(obj, prefix + v.toUpperCase(), {value:i, enumerable:true});
    }
  });
}
class SVGAnimatedPreserveAspectRatio {
  constructor(key, el) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    _svgValuePair(this, readOnly => new SVGPreserveAspectRatio(key, el, readOnly));
  }
}

const _svgAngleUnits = ['', '', 'deg', 'rad', 'grad'];
const _svgAngleFactors = [0, 1, 1, 180 / Math.PI, 0.9];
class SVGAngle {
  constructor(key, el = null, readOnly = false) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    this._el = el;
    this._readOnly = readOnly;
    this._text = '0';
  }
  _parse(raw) {
    const match = /^([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)(deg|rad|grad)?$/i.exec(raw.trim());
    return match && Number.isFinite(+match[1]) ? [+match[1], match[2] ? _svgAngleUnits.indexOf(match[2].toLowerCase()) : 1] : null;
  }
  _value() {
    const animated = this._readOnly ? _svgAnimatedValue(this._el, 'orient') : null;
    return this._parse(animated ?? this._el?.getAttribute('orient') ?? this._text) ?? [0, 1];
  }
  _write(value, unit) {
    if (this._readOnly) throw new DOMException('Read-only angle', 'NoModificationAllowedError');
    value = Math.fround(value);
    if (!Number.isFinite(value)) throw new TypeError('Expected a finite angle');
    if (unit < 1 || unit > 4) throw new DOMException('Unknown angle unit', 'NotSupportedError');
    this._text = value + _svgAngleUnits[unit];
    this._el?.setAttribute('orient', this._text);
  }
  get unitType() { return this._value()[1]; }
  get value() { const [n,u] = this._value(); return Math.fround(n * _svgAngleFactors[u]); }
  set value(v) { this._write(Number(v) / _svgAngleFactors[this.unitType], this.unitType); }
  get valueInSpecifiedUnits() { return this._value()[0]; }
  set valueInSpecifiedUnits(v) { this._write(v, this.unitType); }
  get valueAsString() { const [n,u] = this._value(); return n + _svgAngleUnits[u]; }
  set valueAsString(v) {
    const parsed = this._parse(String(v));
    if (!parsed) throw new DOMException('Invalid angle', 'SyntaxError');
    this._write(...parsed);
  }
  newValueSpecifiedUnits(unit, v) { this._write(v, Number(unit) >>> 0); }
  convertToSpecifiedUnits(unit) { unit = Number(unit) >>> 0; this._write(this.value / (_svgAngleFactors[unit] || 1), unit); }
}
['UNKNOWN','UNSPECIFIED','DEG','RAD','GRAD'].forEach((name, i) => {
  for (const obj of [SVGAngle, SVGAngle.prototype]) Object.defineProperty(obj, 'SVG_ANGLETYPE_' + name, {value:i, enumerable:true});
});
class SVGAnimatedAngle {
  constructor(key, el) {
    if (key !== _svgStringKey) throw new TypeError('Illegal constructor');
    _svgValuePair(this, readOnly => new SVGAngle(key, el, readOnly));
  }
}

Object.assign(globalThis, { SVGAngle, SVGAnimatedAngle, SVGAnimatedBoolean, SVGAnimatedInteger, SVGNumber, SVGNumberList, SVGAnimatedNumberList, SVGPreserveAspectRatio, SVGAnimatedPreserveAspectRatio });
SVGSVGElement.prototype.createSVGAngle = function() { return new SVGAngle(_svgStringKey); };
SVGSVGElement.prototype.createSVGNumber = function() { return new SVGNumber(_svgStringKey); };
_svgReflect(SVGMarkerElement.prototype, 'orientAngle', el => new SVGAnimatedAngle(_svgStringKey, el));
class _SVGMarkerOrientType extends SVGAnimatedEnumeration {
  constructor(el) { super(el, 'orient', ['auto'], 2); }
  _type(text) {
    text = (text ?? '').trim();
    return text === 'auto' ? 1 : text === 'auto-start-reverse' ? 0 : 2;
  }
  get baseVal() { return this._type(this._element.getAttribute('orient')); }
  set baseVal(value) {
    value = Number(value);
    if (value === 1) this._element.setAttribute('orient', 'auto');
    else if (value === 2) this._element.setAttribute('orient', String(this._element.orientAngle.baseVal.value));
    else throw new TypeError('Invalid marker orientation type');
  }
  get animVal() { return this._type(_svgAnimatedValue(this._element, 'orient') ?? this._element.getAttribute('orient')); }
}
_svgReflect(SVGMarkerElement.prototype, 'orientType', el => new _SVGMarkerOrientType(el));
for (const [index, name] of ['UNKNOWN', 'AUTO', 'ANGLE'].entries()) {
  for (const target of [SVGMarkerElement, SVGMarkerElement.prototype])
    Object.defineProperty(target, 'SVG_MARKER_ORIENT_' + name, {value: index, enumerable: true});
}
_svgReflect(SVGTextPositioningElement.prototype, 'rotate', el => new SVGAnimatedNumberList(_svgStringKey, el, 'rotate'));
_svgReflect(SVGAElement.prototype, 'target', el => new SVGAnimatedString(_svgStringKey, el, 'target'));
for (const type of [SVGSVGElement, SVGImageElement, SVGSymbolElement, SVGMarkerElement, SVGPatternElement, SVGViewElement, _feClasses.Image]) {
  _svgReflect(type.prototype, 'preserveAspectRatio', el => new SVGAnimatedPreserveAspectRatio(_svgStringKey, el));
}
const _svgConvolve = _feClasses.ConvolveMatrix.prototype;
_svgReflect(_svgConvolve, 'preserveAlpha', el => new SVGAnimatedBoolean(_svgStringKey, el, 'preserveAlpha'));
_svgReflect(_svgConvolve, 'kernelMatrix', el => new SVGAnimatedNumberList(_svgStringKey, el, 'kernelMatrix'));
for (const [attr, index] of [['orderX',0],['orderY',1]]) {
  _svgReflect(_svgConvolve, attr, el => new SVGAnimatedInteger(el, 'order', index, 3));
}
for (const attr of ['targetX', 'targetY']) _svgReflect(_svgConvolve, attr, el => new SVGAnimatedInteger(el, attr, -1, 0));
for (const [name, type] of Object.entries(_feClasses)) {
  if (!['DistantLight', 'PointLight', 'SpotLight', 'MergeNode'].includes(name)) {
    _svgReflect(type.prototype, 'result', el => new SVGAnimatedString(_svgStringKey, el, 'result'));
  }
}
