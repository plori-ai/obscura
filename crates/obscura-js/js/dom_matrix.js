const _matrixValues = new WeakMap();
const _matrixIs2D = new WeakMap();
const _matrixAxis = new WeakMap();
const _identityMatrix = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1];
const _affineIndices = [0, 1, 4, 5, 12, 13];
const _affineAliases = ['a', 'b', 'c', 'd', 'e', 'f'];
const _matrixNames = _identityMatrix.map((_, i) => 'm' + (1 + (i >> 2)) + (1 + i % 4));

function _matrixComponents(value, windowContext) {
  if (value === undefined) return [_identityMatrix.slice(), true, true];
  const iter = value !== null && (typeof value === 'object' || typeof value === 'function') ?
    value[Symbol.iterator] : undefined;
  if (iter == null) {
    const text = `${value}`;
    if (!windowContext) throw new TypeError('CSS transform strings require a Window');
    const parsed = __obscuraCore.ops.op_css_matrix(text);
    if (!parsed) throw new DOMException('Invalid transform list', 'SyntaxError');
    return parsed;
  }
  const entries = Array.from({[Symbol.iterator]:() => iter.call(value)}, entry => +entry);
  if (entries.length === 16) return [entries, false, false];
  if (entries.length !== 6) throw new TypeError('A matrix must have six or sixteen elements');
  const values = _identityMatrix.slice();
  _affineIndices.forEach((index, i) => { values[index] = entries[i]; });
  return [values, true, false];
}

function _installMatrix(target, values, is2D, axis = false) {
  _matrixValues.set(target, values);
  _matrixIs2D.set(target, is2D);
  _matrixAxis.set(target, axis);
  return target;
}

function _matrixFromDictionary(Ctor, other) {
  const dict = _geometryDictionary(other);
  const readNumber = key => {
    const value = dict[key];
    return value === undefined ? value : +value;
  };
  const aliases = _affineAliases.map(readNumber);
  const affine = _affineIndices.map(i => readNumber(_matrixNames[i]));
  const flag = dict.is2D;
  const values = _identityMatrix.slice();
  for (const [i,key] of _matrixNames.entries()) {
    if (!_affineIndices.includes(i)) values[i] = readNumber(key) ?? values[i];
  }
  for (const [j,i] of _affineIndices.entries()) {
    const a = aliases[j], b = affine[j];
    if (a !== undefined && b !== undefined && a !== b && !(Number.isNaN(a) && Number.isNaN(b)))
      throw new TypeError('Conflicting matrix components');
    values[i] = b ?? a ?? values[i];
  }
  const planar = values.every((v,i) => _affineIndices.includes(i) || v === _identityMatrix[i]);
  if (flag && !planar) throw new TypeError('Matrix is not two-dimensional');
  const is2D = flag === undefined ? planar : Boolean(flag);
  return new Ctor(is2D ? _affineIndices.map(i => values[i]) : values);
}

function _matrixArray(Ctor, array, type) {
  const getType = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get;
  if (getType.call(array) !== type) throw new TypeError('Expected a ' + type);
  return new Ctor(array);
}

function _matrixInterfaces(scope, windowContext) {
  function _copyMatrix(source) {
    const values = _matrixValues.get(source);
    if (!values) throw new TypeError('Expected a matrix');
    return _installMatrix(new DOMMatrix(), values.slice(), _matrixIs2D.get(source), _matrixAxis.get(source));
  }

  class DOMMatrixReadOnly {
    constructor(value = undefined) {
      _installMatrix(this, ..._matrixComponents(value, windowContext));
      _geometryKind.set(this, DOMMatrixReadOnly);
    }
    static fromMatrix(other = {}) { return _matrixFromDictionary(DOMMatrixReadOnly, other); }
    static fromFloat32Array(array) { return _matrixArray(DOMMatrixReadOnly, array, 'Float32Array'); }
    static fromFloat64Array(array) { return _matrixArray(DOMMatrixReadOnly, array, 'Float64Array'); }
    get is2D() { return _matrixIs2D.get(this); }
    get isIdentity() { return _matrixValues.get(this).every((v,i) => v === _identityMatrix[i]); }
    toFloat32Array() { return new Float32Array(_matrixValues.get(this)); }
    toFloat64Array() { return new Float64Array(_matrixValues.get(this)); }
    toJSON() {
      const values = _matrixValues.get(this), result = {};
      _affineAliases.forEach((k,i) => { result[k] = values[_affineIndices[i]]; });
      _matrixNames.forEach((k,i) => { result[k] = values[i]; });
      result.is2D = _matrixIs2D.get(this);
      result.isIdentity = values.every((v,i) => v === _identityMatrix[i]);
      return result;
    }
    multiply(other = {}) { return _copyMatrix(this).multiplySelf(other); }
    inverse() { return _copyMatrix(this).invertSelf(); }
    translate(...args) { return _copyMatrix(this).translateSelf(...args); }
    scale(...args) { return _copyMatrix(this).scaleSelf(...args); }
    scaleNonUniform(x=1, y=1) { return _copyMatrix(this).scaleSelf(x,y); }
    scale3d(...args) { return _copyMatrix(this).scale3dSelf(...args); }
    rotate(...args) { return _copyMatrix(this).rotateSelf(...args); }
    rotateFromVector(...args) { return _copyMatrix(this).rotateFromVectorSelf(...args); }
    rotateAxisAngle(...args) { return _copyMatrix(this).rotateAxisAngleSelf(...args); }
    skewX(...args) { return _copyMatrix(this).skewXSelf(...args); }
    skewY(...args) { return _copyMatrix(this).skewYSelf(...args); }
    flipX() { return _negateColumn(_copyMatrix(this), 0); }
    flipY() { return _negateColumn(_copyMatrix(this), 4); }
    transformPoint(point = {}) {
      const p = _pointSlots.get(_pointFrom(DOMPoint, point));
      const m = _matrixValues.get(this);
      if (_matrixIs2D.get(this) && p[2] === 0 && p[3] === 1)
        return new DOMPoint(m[0]*p[0]+m[4]*p[1]+m[12], m[1]*p[0]+m[5]*p[1]+m[13]);
      return new DOMPoint(...__obscuraCore.ops.op_matrix_point(m, p));
    }
    toString() {
      const values = _matrixValues.get(this);
      if (!values.every(Number.isFinite)) throw new DOMException('Non-finite matrix', 'InvalidStateError');
      return _matrixIs2D.get(this) ? 'matrix(' + _affineIndices.map(i => values[i]).join(', ') + ')' : 'matrix3d(' + values.join(', ') + ')';
    }
  }

  function _negateColumn(target, start) {
    const values = _matrixValues.get(target);
    for (let i = start; i < start + 4; i++) values[i] = -values[i];
    _matrixAxis.set(target, false);
    return target;
  }

  function _composeMatrix(target, operand, planar, before=false) {
    const current = _matrixValues.get(target);
    const values = before ? __obscuraCore.ops.op_matrix_multiply(operand, current) :
      __obscuraCore.ops.op_matrix_multiply(current, operand);
    return _installMatrix(target, values, planar && _matrixIs2D.get(target));
  }

  function _step(target, [values, axis], is2D = _matrixIs2D.get(target)) {
    return _installMatrix(target, values, is2D, axis);
  }

  class DOMMatrix extends DOMMatrixReadOnly {
    constructor(value = undefined) { super(value); _geometryKind.set(this, DOMMatrix); }
    static fromMatrix(other = {}) { return _matrixFromDictionary(DOMMatrix, other); }
    static fromFloat32Array(array) { return _matrixArray(DOMMatrix, array, 'Float32Array'); }
    static fromFloat64Array(array) { return _matrixArray(DOMMatrix, array, 'Float64Array'); }
    multiplySelf(other = {}) {
      const m = _matrixFromDictionary(DOMMatrix, other);
      return _composeMatrix(this, _matrixValues.get(m), _matrixIs2D.get(m));
    }
    preMultiplySelf(other = {}) {
      const m = _matrixFromDictionary(DOMMatrix, other);
      return _composeMatrix(this, _matrixValues.get(m), _matrixIs2D.get(m), true);
    }
    invertSelf() {
      const inverse = __obscuraCore.ops.op_matrix_inverse(_matrixValues.get(this), _matrixAxis.get(this));
      return inverse ? _step(this, inverse) : _installMatrix(this, Array(16).fill(NaN), false);
    }
    setMatrixValue(transform) {
      if (arguments.length === 0) throw new TypeError('Expected a transform list');
      return _installMatrix(this, ..._matrixComponents(`${transform}`, windowContext));
    }
    translateSelf(x=0, y=0, z=0) {
      x = +x; y = +y; z = +z;
      if (x === 0 && y === 0 && z === 0) return this;
      return _step(this, __obscuraCore.ops.op_matrix_translate(_matrixValues.get(this), _matrixAxis.get(this), x, y, z),
        _matrixIs2D.get(this) && z === 0);
    }
    scaleSelf(x=1, y, z=1, ox=0, oy=0, oz=0) {
      x = +x; y = y === undefined ? x : +y; z = +z;
      ox = +ox; oy = +oy; oz = +oz;
      if (z !== 1 || oz !== 0) _matrixIs2D.set(this, false);
      if (x === 1 && y === 1 && z === 1) return this;
      const origin = ox !== 0 || oy !== 0 || oz !== 0;
      if (origin) this.translateSelf(ox, oy, oz);
      _step(this, __obscuraCore.ops.op_matrix_scale(_matrixValues.get(this), _matrixAxis.get(this), x, y, z));
      if (origin) this.translateSelf(-ox, -oy, -oz);
      return this;
    }
    scale3dSelf(scale=1, ox=0, oy=0, oz=0) {
      scale = +scale;
      return this.scaleSelf(scale,scale,scale,ox,oy,oz);
    }
    rotateSelf(x=0, y, z) {
      x = +x;
      if (y === undefined && z === undefined) { z = x; x = 0; }
      y = _coordinate(y, 0); z = _coordinate(z, 0);
      if (z !== 0) this.rotateAxisAngleSelf(0,0,1,z);
      if (y !== 0) this.rotateAxisAngleSelf(0,1,0,y);
      if (x !== 0) this.rotateAxisAngleSelf(1,0,0,x);
      return this;
    }
    rotateFromVectorSelf(x=0, y=0) {
      return this.rotateSelf(Math.atan2(+y, +x) * 180 / Math.PI);
    }
    rotateAxisAngleSelf(x=0, y=0, z=0, angle=0) {
      x = +x; y = +y; z = +z; angle = +angle;
      return _step(this, __obscuraCore.ops.op_matrix_rotation(_matrixValues.get(this), _matrixAxis.get(this), x, y, z, angle),
        _matrixIs2D.get(this) && x === 0 && y === 0);
    }
    skewXSelf(angle=0) {
      return _step(this, __obscuraCore.ops.op_matrix_skew(_matrixValues.get(this), _matrixAxis.get(this), +angle, 0));
    }
    skewYSelf(angle=0) {
      return _step(this, __obscuraCore.ops.op_matrix_skew(_matrixValues.get(this), _matrixAxis.get(this), 0, +angle));
    }
  }
  for (const [index, name] of _matrixNames.entries()) {
    const alias = _affineAliases[_affineIndices.indexOf(index)];
    for (const key of alias ? [name, alias] : [name]) {
      const get = function() { return _matrixValues.get(this)[index]; };
      Object.defineProperty(DOMMatrixReadOnly.prototype, key, {get, configurable:true, enumerable:!windowContext});
      Object.defineProperty(DOMMatrix.prototype, key, {get, configurable:true, enumerable:!windowContext, set(value) {
        const v = +value;
        _matrixValues.get(this)[index] = v;
        _matrixAxis.set(this, false);
        if (!alias && v !== _identityMatrix[index]) _matrixIs2D.set(this, false);
      }});
    }
  }
  if (windowContext) {
    for (const name of ['WebKitCSSMatrix','SVGMatrix'])
      Object.defineProperty(scope, name, {value:DOMMatrix, writable:true, configurable:true});
  } else {
    delete DOMMatrixReadOnly.prototype.toString;
    delete DOMMatrix.prototype.setMatrixValue;
  }
  _geometryInterface(DOMMatrixReadOnly, scope);
  _geometryInterface(DOMMatrix, scope);
  return {DOMMatrix, DOMMatrixReadOnly};
}

const {DOMMatrix, DOMMatrixReadOnly} = _matrixInterfaces(globalThis, true);
