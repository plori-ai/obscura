{
  const internal = Symbol();
  const opaque = new WeakMap();
  const units = new Map();
  function defineUnits(dimension, definitions) {
    for (const [name, factor] of Object.entries(definitions)) {
      units.set(name.toLowerCase(), {name, dimension, factor});
    }
  }
  defineUnits('number', {number: 1});
  defineUnits('percent', {percent: 1});
  defineUnits('length', {px: 1, cm: 96 / 2.54, mm: 96 / 25.4, Q: 96 / 101.6, in: 96, pt: 96 / 72, pc: 16});
  for (const name of ('em rem ex rex cap rcap ch rch ic ric lh rlh cqw cqh cqi cqb cqmin cqmax').split(' ')) {
    defineUnits('length', {[name]: null});
  }
  for (const prefix of ['v', 'sv', 'lv', 'dv']) {
    for (const axis of ['w', 'h', 'i', 'b', 'min', 'max']) defineUnits('length', {[prefix + axis]: null});
  }
  defineUnits('angle', {deg: 1, rad: 180 / Math.PI, grad: 0.9, turn: 360});
  defineUnits('time', {s: 1, ms: 0.001});
  defineUnits('frequency', {Hz: 1, kHz: 1000});
  defineUnits('resolution', {dppx: 1, dpi: 1 / 96, dpcm: 2.54 / 96});
  defineUnits('flex', {fr: 1});

  function propertyName(value) {
    const key = String(value);
    if (key.startsWith('--') && key.length > 2) return key;
    const name = key.toLowerCase();
    if (/^[a-z-]+$/.test(name) && (_styleProperties().attributes.has(_cssKebabToCamel(name)) || _cssSupportsDeclaration(name, 'initial'))) return name;
    throw new TypeError('Unknown CSS property: ' + key);
  }
  function syntaxError(message) { return new DOMException(message, 'SyntaxError'); }
  class CSSStyleValue {
    constructor(token) {
      if (new.target === CSSStyleValue && token !== internal) throw new TypeError('Illegal constructor');
    }
    static parse(property, text) {
      if (arguments.length < 2) throw new TypeError('A property and value are required');
      const name = propertyName(property);
      text = String(text);
      if (!_cssSupportsDeclaration(name, text)) throw new TypeError('Invalid declaration');
      return reifyList(name, text)[0];
    }
    static parseAll(property, text) {
      if (arguments.length < 2) throw new TypeError('A property and value are required');
      const name = propertyName(property);
      text = String(text);
      if (!_cssSupportsDeclaration(name, text)) throw new TypeError('Invalid declaration');
      return reifyList(name, text);
    }
    toString() { return opaque.get(this).text; }
  }
  class CSSKeywordValue extends CSSStyleValue {
    #value;
    constructor(value) {
      super();
      if (!arguments.length) throw new TypeError('Missing keyword');
      this.value = value;
    }
    get value() { return this.#value; }
    set value(value) {
      value = String(value);
      if (!value) throw new TypeError('Empty keyword');
      this.#value = value;
    }
    toString() { return this.value; }
  }

  function numeric(value) {
    return value instanceof CSSNumericValue ? value : new CSSUnitValue(value, 'number');
  }
  function scaled(value, unit) {
    if (!(value instanceof CSSUnitValue)) return null;
    if (value.unit === unit.name) return value.value;
    const source = units.get(value.unit.toLowerCase());
    if (source.dimension !== unit.dimension || source.factor === null || unit.factor === null) return null;
    return value.value * source.factor / unit.factor;
  }
  function compatibleType(a, b) {
    const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
    for (const key of keys) {
      if (key !== 'percentHint' && (a[key] || 0) !== (b[key] || 0)) return false;
    }
    return true;
  }
  function hinted(type, hint) {
    const copy = {...type, percentHint: hint};
    if (copy.percent) {
      copy[hint] = (copy[hint] || 0) + copy.percent;
      delete copy.percent;
    }
    return copy;
  }
  function addTypes(a, b) {
    const hint = a.percentHint || b.percentHint;
    if (a.percentHint && b.percentHint && a.percentHint !== b.percentHint) throw new TypeError('Incompatible percentages');
    if (hint) { a = hinted(a, hint); b = hinted(b, hint); }
    if (compatibleType(a, b)) return a;
    if (a.percent || b.percent) {
      for (const dimension of ['length', 'angle', 'time', 'frequency', 'resolution', 'flex']) {
        const candidate = hinted(a, dimension);
        if (compatibleType(candidate, hinted(b, dimension))) return candidate;
      }
    }
    throw new TypeError('Incompatible numeric dimensions');
  }
  function addOrCompare(values, operation, Type) {
    if (values.every(v => v instanceof CSSUnitValue && v.unit === values[0].unit))
      return new CSSUnitValue(values.map(v => v.value).reduce((a, b) => operation(a, b)), values[0].unit);
    return new Type(...values);
  }
  class CSSNumericValue extends CSSStyleValue {
    constructor() {
      super();
      if (new.target === CSSNumericValue) throw new TypeError('Illegal constructor');
    }
    static parse(value) {
      const result = reify('', String(value));
      if (!(result instanceof CSSNumericValue)) throw syntaxError('Expected a numeric CSS value');
      return result;
    }
    add(...args) { return addOrCompare([this, ...args.map(numeric)], (a, b) => a + b, CSSMathSum); }
    sub(...args) { return this.add(...args.map(v => negate(numeric(v)))); }
    mul(...args) {
      const values = [this, ...args.map(numeric)];
      if (values.every(v => v instanceof CSSUnitValue)) {
        const dimensioned = values.filter(v => v.unit !== 'number');
        if (dimensioned.length <= 1) return new CSSUnitValue(values.reduce((n, v) => n * v.value, 1), dimensioned[0]?.unit || 'number');
      }
      return new CSSMathProduct(...values);
    }
    div(...args) { return this.mul(...args.map(v => invert(numeric(v)))); }
    min(...args) { return addOrCompare([this, ...args.map(numeric)], Math.min, CSSMathMin); }
    max(...args) { return addOrCompare([this, ...args.map(numeric)], Math.max, CSSMathMax); }
    to(name) {
      const unit = units.get(String(name).toLowerCase());
      if (!unit) throw syntaxError('Unknown CSS unit');
      const value = this._convert(unit);
      if (value === null) throw new TypeError('Incompatible CSS units');
      return new CSSUnitValue(value, unit.name);
    }
    equals(...args) {
      return args.map(numeric).every(v => this.constructor === v.constructor && String(this) === String(v));
    }
  }
  class CSSUnitValue extends CSSNumericValue {
    #unit;
    #value;
    constructor(value, unit) {
      super();
      const definition = units.get(String(unit).toLowerCase());
      if (!definition) throw new TypeError('Unknown CSS unit');
      this.#unit = definition;
      this.value = value;
    }
    get unit() { return this.#unit.name; }
    get value() { return this.#value; }
    set value(v) {
      const n = Number(v);
      if (!Number.isFinite(n)) throw new TypeError('Expected a finite number');
      this.#value = n;
    }
    type() { return this.unit === 'number' ? {} : {[this.#unit.dimension]: 1}; }
    _convert(unit) { return scaled(this, unit); }
    toString() { return String(this.value) + (this.unit === 'number' ? '' : this.unit === 'percent' ? '%' : this.unit); }
  }
  function negate(v) {
    if (v instanceof CSSUnitValue) return new CSSUnitValue(-v.value, v.unit);
    return v instanceof CSSMathNegate ? v.value : new CSSMathNegate(v);
  }
  function invert(v) {
    if (v instanceof CSSUnitValue && v.unit === 'number') {
      if (!v.value) throw new RangeError('Division by zero');
      return CSS.number(1 / v.value);
    }
    return v instanceof CSSMathInvert ? v.value : new CSSMathInvert(v);
  }
  class CSSMathValue extends CSSNumericValue {
    constructor() {
      super();
      if (new.target === CSSMathValue) throw new TypeError('Illegal constructor');
    }
    toString() { return this._expression(false); }
  }
  function operand(value) { return value instanceof CSSMathValue ? value._expression(true) : String(value); }
  class MathList extends CSSMathValue {
    #values;
    constructor(args) {
      super();
      if (!args.length) throw syntaxError('At least one operand is required');
      this.#values = Object.freeze(args.map(numeric));
      this.type();
    }
    get values() { return this.#values; }
    type() { return this.values.map(v => v.type()).reduce(addTypes); }
    _expression(nested) {
      const op = this.operator;
      const values = this.values.map(operand);
      if (op === 'min' || op === 'max') return op + '(' + values.join(', ') + ')';
      let text = values[0];
      for (let i = 1; i < values.length; i++) {
        const value = this.values[i];
        if (op === 'sum' && value instanceof CSSMathNegate) text += ' - ' + operand(value.value);
        else if (op === 'product' && value instanceof CSSMathInvert) text += ' / ' + operand(value.value);
        else text += (op === 'sum' ? ' + ' : ' * ') + values[i];
      }
      return (nested ? '(' : 'calc(') + text + ')';
    }
    _convert(unit) {
      const values = this.values.map(v => v._convert(unit));
      if (values.includes(null)) return null;
      if (this.operator === 'min') return Math.min(...values);
      if (this.operator === 'max') return Math.max(...values);
      return values.reduce((a, b) => a + b);
    }
  }
  class CSSMathSum extends MathList { constructor(...args) { super(args); } get operator() { return 'sum'; } }
  class CSSMathMin extends MathList { constructor(...args) { super(args); } get operator() { return 'min'; } }
  class CSSMathMax extends MathList { constructor(...args) { super(args); } get operator() { return 'max'; } }
  class CSSMathClamp extends CSSMathValue {
    #lower;
    #value;
    #upper;
    constructor(lower, value, upper) {
      super();
      this.#lower = numeric(lower);
      this.#value = numeric(value);
      this.#upper = numeric(upper);
      this.type();
    }
    get lower() { return this.#lower; }
    get value() { return this.#value; }
    get upper() { return this.#upper; }
    get operator() { return 'clamp'; }
    type() { return addTypes(addTypes(this.lower.type(), this.value.type()), this.upper.type()); }
    _expression() { return cssFunction('clamp', [this.lower, this.value, this.upper].map(operand)); }
    _convert(unit) {
      const values = [this.lower, this.value, this.upper].map(v => v._convert(unit));
      return values.includes(null) ? null : Math.max(values[0], Math.min(values[1], values[2]));
    }
  }
  class CSSMathProduct extends MathList {
    constructor(...args) { super(args); }
    get operator() { return 'product'; }
    type() {
      const result = {};
      for (const v of this.values) {
        for (const [key, exponent] of Object.entries(v.type())) {
          if (key === 'percentHint') {
            if (result.percentHint && result.percentHint !== exponent) throw new TypeError('Incompatible percentages');
            result.percentHint = exponent;
          } else result[key] = (result[key] || 0) + exponent;
        }
      }
      return result.percentHint ? hinted(result, result.percentHint) : result;
    }
    _convert(unit) {
      let product = 1, used = false;
      for (const value of this.values) {
        let n = value._convert(units.get('number'));
        if (n === null && !used) { n = value._convert(unit); used = true; }
        if (n === null) return null;
        product *= n;
      }
      return used || unit.dimension === 'number' ? product : null;
    }
  }
  class CSSMathNegate extends CSSMathValue {
    #value;
    constructor(value) { super(); this.#value = numeric(value); }
    get value() { return this.#value; }
    get operator() { return 'negate'; }
    type() { return this.value.type(); }
    _convert(unit) { const n = this.value._convert(unit); return n === null ? null : -n; }
    _expression(nested) { return (nested ? '(' : 'calc(') + '-1 * ' + operand(this.value) + ')'; }
  }
  class CSSMathInvert extends CSSMathValue {
    #value;
    constructor(value) { super(); this.#value = numeric(value); }
    get value() { return this.#value; }
    get operator() { return 'invert'; }
    type() {
      const type = this.value.type();
      for (const k of Object.keys(type)) if (k !== 'percentHint') type[k] = -type[k];
      return type;
    }
    _convert(unit) {
      const n = this.value._convert(units.get('number'));
      return unit.dimension === 'number' && n ? 1 / n : null;
    }
    _expression(nested) { return (nested ? '(' : 'calc(') + '1 / ' + operand(this.value) + ')'; }
  }
  const items = new WeakMap();
  function indexed(target, sequence, convert) {
    const list = Array.from(sequence, convert);
    const isIndex = key => typeof key === 'string' && /^(0|[1-9][0-9]*)$/.test(key);
    const proxy = new Proxy(target, {
      get(obj, key, receiver) {
        return isIndex(key) ? list[Number(key)] : Reflect.get(obj, key, receiver);
      },
      has(obj, key) { return isIndex(key) ? Number(key) < list.length : Reflect.has(obj, key); },
      set(obj, key, value, receiver) {
        if (!isIndex(key)) return Reflect.set(obj, key, value, receiver);
        if (Number(key) > list.length) throw new RangeError('Index exceeds sequence length');
        list[key] = convert(value);
        return true;
      },
      ownKeys(obj) { return [...Object.keys(list), ...Reflect.ownKeys(obj)]; },
      getOwnPropertyDescriptor(obj, key) {
        if (isIndex(key) && Number(key) < list.length)
          return {configurable: true, enumerable: true, writable: true, value: list[key]};
        return Reflect.getOwnPropertyDescriptor(obj, key);
      }
    });
    items.set(proxy, list);
    return proxy;
  }
  class CSSVariableReferenceValue {
    #variable;
    #fallback;
    constructor(variable, fallback = null) {
      this.variable = variable;
      if (fallback !== null && !(fallback instanceof CSSUnparsedValue)) throw new TypeError('Invalid fallback');
      this.#fallback = fallback;
    }
    get variable() { return this.#variable; }
    set variable(v) {
      v = String(v);
      if (!v.startsWith('--')) throw new TypeError('Expected a custom property name');
      this.#variable = v;
    }
    get fallback() { return this.#fallback; }
  }
  class CSSUnparsedValue extends CSSStyleValue {
    constructor(members) {
      super();
      return indexed(this, members, v => v instanceof CSSVariableReferenceValue ? v : String(v));
    }
    get length() { return items.get(this).length; }
    [Symbol.iterator]() { return items.get(this).values(); }
    toString() { return serializeUnparsed(this, new Set()); }
  }
  function serializeUnparsed(value, seen) {
    if (seen.has(value)) throw new TypeError('Cyclic variable fallback');
    seen.add(value);
    const parts = Array.from(value, part => {
      if (typeof part === 'string') return part;
      const fallback = part.fallback === null ? '' : ',' + serializeUnparsed(part.fallback, seen);
      return 'var(' + part.variable + fallback + ')';
    });
    seen.delete(value);
    return parts.join('');
  }

  function numericDimension(type) {
    const powers = Object.keys(type).filter(k => k !== 'percentHint' && type[k]);
    if (!powers.length) return 'number';
    return powers.length === 1 && type[powers[0]] === 1 ? powers[0] : '';
  }
  function propertyAcceptsNumber(name, value) {
    const type = value.type();
    return !type.percentHint && _styleProperties().numeric.get(name)?.includes(numericDimension(type));
  }
  function checked(value, dimensions) {
    const v = numeric(value);
    if (!dimensions.includes(numericDimension(v.type()))) throw new TypeError('Unexpected CSS dimension');
    return v;
  }
  const length = v => checked(v, ['length']);
  const offset = v => checked(v, ['length', 'percent']);
  const angle = v => checked(v, ['angle']);
  const scalar = v => checked(v, ['number']);
  class CSSTransformComponent {
    constructor(is2D) {
      if (new.target === CSSTransformComponent) throw new TypeError('Illegal constructor');
      this.is2D = Boolean(is2D);
    }
    toMatrix() { return new DOMMatrix(this._css(true)); }
    toString() { return this._css(false); }
  }
  function cssFunction(name, args) { return name + '(' + args.join(', ') + ')'; }
  class CSSTranslate extends CSSTransformComponent {
    constructor(x, y, z) {
      super(z === undefined);
      this.x = offset(x); this.y = offset(y); this.z = z === undefined ? CSS.px(0) : length(z);
    }
    _css(absolute) {
      const args = this.is2D ? [this.x, this.y] : [this.x, this.y, this.z];
      return cssFunction(this.is2D ? 'translate' : 'translate3d', absolute ? args.map(v => v.to('px')) : args);
    }
  }
  class CSSScale extends CSSTransformComponent {
    constructor(x, y, z) {
      super(z === undefined);
      this.x = scalar(x); this.y = scalar(y); this.z = scalar(z === undefined ? 1 : z);
    }
    _css() { return this.is2D ? cssFunction('scale', [this.x, this.y]) : cssFunction('scale3d', [this.x, this.y, this.z]); }
  }
  class CSSRotate extends CSSTransformComponent {
    constructor(x, y, z, a) {
      super(arguments.length === 1);
      this.angle = angle(this.is2D ? x : a);
      this.x = scalar(this.is2D ? 0 : x); this.y = scalar(this.is2D ? 0 : y); this.z = scalar(this.is2D ? 1 : z);
    }
    _css() { return this.is2D ? cssFunction('rotate', [this.angle]) : cssFunction('rotate3d', [this.x, this.y, this.z, this.angle]); }
  }
  class CSSSkew extends CSSTransformComponent {
    constructor(ax, ay = CSS.deg(0)) { super(true); this.ax = angle(ax); this.ay = angle(ay); }
    _css() { return cssFunction('skew', this.ay.to('deg').value === 0 ? [this.ax] : [this.ax, this.ay]); }
  }
  class CSSSkewX extends CSSTransformComponent {
    constructor(ax) { super(true); this.ax = angle(ax); }
    _css() { return cssFunction('skewX', [this.ax]); }
  }
  class CSSSkewY extends CSSTransformComponent {
    constructor(ay) { super(true); this.ay = angle(ay); }
    _css() { return cssFunction('skewY', [this.ay]); }
  }
  class CSSPerspective extends CSSTransformComponent {
    constructor(value) {
      super(false);
      this.length = String(value) === 'none' ? new CSSKeywordValue('none') : length(value);
    }
    _css(absolute) {
      return cssFunction('perspective', [absolute && this.length instanceof CSSNumericValue ? this.length.to('px') : this.length]);
    }
  }
  class CSSMatrixComponent extends CSSTransformComponent {
    constructor(matrix, options = {}) {
      if (!(matrix instanceof DOMMatrixReadOnly)) throw new TypeError('Expected a matrix');
      super(options.is2D ?? matrix.is2D);
      this.matrix = DOMMatrix.fromMatrix(matrix);
    }
    _css() {
      return this.is2D ? cssFunction('matrix', _affineAliases.map(k => this.matrix[k])) :
        cssFunction('matrix3d', Array.from(this.matrix.toFloat64Array()));
    }
  }
  class CSSTransformValue extends CSSStyleValue {
    constructor(transforms) {
      super();
      const proxy = indexed(this, transforms, v => {
        if (!(v instanceof CSSTransformComponent)) throw new TypeError('Expected a transform component');
        return v;
      });
      if (!proxy.length) throw new TypeError('Empty transform list');
      return proxy;
    }
    get length() { return items.get(this).length; }
    get is2D() { return items.get(this).every(v => v.is2D); }
    [Symbol.iterator]() { return items.get(this).values(); }
    toMatrix() { return items.get(this).reduce((m, v) => m.multiply(v.toMatrix()), new DOMMatrix()); }
    toString() { return items.get(this).join(' '); }
  }

  function significant(tokens) { return tokens.filter(t => t.Text === undefined || !/^(?:\s+|\/\*[\s\S]*\*\/)$/.test(t.Text)); }
  function numericNode(node) {
    if (node.Unit) return new CSSUnitValue(...node.Unit);
    if (node.Negate) return new CSSMathNegate(numericNode(node.Negate));
    if (node.Invert) return new CSSMathInvert(numericNode(node.Invert));
    const [kind, children] = Object.entries(node)[0];
    const Class = {Sum: CSSMathSum, Product: CSSMathProduct, Min: CSSMathMin, Max: CSSMathMax, Clamp: CSSMathClamp}[kind];
    return new Class(...children.map(numericNode));
  }
  function argumentsOf(tokens) {
    const args = [[]];
    for (const t of tokens) {
      if (t.Text === ',') args.push([]);
      else args[args.length - 1].push(t);
    }
    return args;
  }
  function numericToken(t) {
    if (t.Unit) return units.has(t.Unit[1].toLowerCase()) ? new CSSUnitValue(...t.Unit) : null;
    if (!t.Function) return null;
    const node = __obscuraCore.ops.op_css_numeric_calculation(t.Function[1]);
    return node && numericNode(node);
  }
  function tokenText(t) {
    if (t.Unit) return t.Unit[2];
    if (t.Keyword) return t.Keyword[1];
    return t.Function ? t.Function[1] : t.Text;
  }
  function unparsed(tokens) {
    const values = [];
    let text = '';
    function visit(list) {
      for (const t of list) {
        if (!t.Function) { text += tokenText(t); continue; }
        const [name, raw, children] = t.Function;
        if (name === 'var') {
          const comma = children.findIndex(s => s.Text === ',');
          const ident = significant(comma < 0 ? children : children.slice(0, comma));
          if (ident.length === 1 && ident[0].Keyword?.[0].startsWith('--')) {
            if (text) values.push(text);
            text = '';
            const fallback = comma < 0 ? null : unparsed(children.slice(comma + 1));
            values.push(new CSSVariableReferenceValue(ident[0].Keyword[0], fallback));
            continue;
          }
        }
        const content = children.map(tokenText).join('');
        const prefix = name.length === 1 && '([{'.includes(name) ? 1 : raw.indexOf('(') + 1;
        text += raw.slice(0, prefix);
        visit(children);
        text += raw.slice(prefix + content.length);
      }
    }
    visit(tokens);
    if (text) values.push(text);
    return new CSSUnparsedValue(values);
  }
  function containsVariable(tokens) {
    return tokens.some(t => t.Function && (t.Function[0] === 'var' || containsVariable(t.Function[2])));
  }
  function transformComponent(token) {
    if (!token.Function) return null;
    const [name, raw, children] = token.Function;
    if (name === 'matrix' || name === 'matrix3d') return new CSSMatrixComponent(new DOMMatrix(raw));
    if (name === 'perspective' && significant(children).length === 1 &&
        tokenText(significant(children)[0]).toLowerCase() === 'none') return new CSSPerspective('none');
    const args = argumentsOf(children).map(part => {
      const tokens = significant(part);
      return tokens.length === 1 ? numericToken(tokens[0]) : null;
    });
    if (!args.every(Boolean)) return null;
    switch (name) {
      case 'translate': return new CSSTranslate(args[0], args[1] || CSS.px(0));
      case 'translatex': return new CSSTranslate(args[0], CSS.px(0));
      case 'translatey': return new CSSTranslate(CSS.px(0), args[0]);
      case 'translatez': return new CSSTranslate(CSS.px(0), CSS.px(0), args[0]);
      case 'translate3d': return new CSSTranslate(...args);
      case 'scale': return new CSSScale(args[0], args[1] || args[0]);
      case 'scalex': return new CSSScale(args[0], 1);
      case 'scaley': return new CSSScale(1, args[0]);
      case 'scalez': return new CSSScale(1, 1, args[0]);
      case 'scale3d': return new CSSScale(...args);
      case 'rotatex': return new CSSRotate(1, 0, 0, args[0]);
      case 'rotatey': return new CSSRotate(0, 1, 0, args[0]);
      case 'rotatez': return new CSSRotate(0, 0, 1, args[0]);
      case 'rotate': case 'rotate3d': return new CSSRotate(...args);
      case 'skew': return new CSSSkew(...args);
      case 'skewx': return new CSSSkewX(...args);
      case 'skewy': return new CSSSkewY(...args);
      case 'perspective': return new CSSPerspective(args[0]);
      default: return null;
    }
  }
  function reifyList(name, text) {
    if (!_styleProperties().repeated.has(name)) return [reify(name, text)];
    const tokens = __obscuraCore.ops.op_css_value_components?.(text);
    if (!tokens || containsVariable(tokens)) return [reify(name, text)];
    const pieces = argumentsOf(tokens);
    return pieces.map(piece => reify(name, piece.map(tokenText).join('').trim()));
  }

  function reify(name, text) {
    const tokens = __obscuraCore.ops.op_css_value_components?.(text);
    if (tokens && (!_styleProperties().shorthands.has(name) || containsVariable(tokens))) {
      if (name.startsWith('--') || containsVariable(tokens)) return unparsed(tokens);
      const values = significant(tokens);
      if (values.length === 1 && values[0].Keyword) return new CSSKeywordValue(values[0].Keyword[0]);
      try {
        if (values.length === 1) {
          const v = numericToken(values[0]);
          if (v && (!name || _styleProperties().numeric.get(name)?.includes(numericDimension(v.type())))) return v;
        }
        if (_canonicalPropertyName(name) === 'transform' && values.length) {
          const components = values.map(transformComponent);
          if (components.every(Boolean)) return new CSSTransformValue(components);
        }
      } catch (e) { if (!(e instanceof TypeError)) throw e; }
    }
    const result = new CSSStyleValue(internal);
    opaque.set(result, {name, text});
    return result;
  }

  const mapSource = new WeakMap(), inlineMaps = new WeakMap(), computedMaps = new WeakMap();
  class StylePropertyMapReadOnly {
    constructor(token, read) {
      if (token !== internal) throw new TypeError('Illegal constructor');
      mapSource.set(this, read);
    }
    get(property) {
      return this.getAll(property)[0];
    }
    getAll(property) {
      const name = propertyName(property);
      const text = mapSource.get(this)().getPropertyValue(name);
      return text === '' ? [] : reifyList(name, text);
    }
    has(property) { return this.get(property) !== undefined; }
    get size() { return mapSource.get(this)().length; }
    *entries() {
      const style = mapSource.get(this)();
      const names = Array.from({length: style.length}, (_, i) => style.item(i)).sort();
      for (const name of names) yield [name, this.getAll(name)];
    }
    *keys() { for (const [name] of this.entries()) yield name; }
    *values() { for (const [, values] of this.entries()) yield values; }
    [Symbol.iterator]() { return this.entries(); }
    forEach(fn, receiver) { for (const [name, values] of this) fn.call(receiver, values, name, this); }
  }
  class StylePropertyMap extends StylePropertyMapReadOnly {
    set(property, ...values) {
      const name = propertyName(property);
      if (!values.length) throw new TypeError('A value is required');
      if (values.length > 1 && !_styleProperties().repeated.has(name)) throw new TypeError('A single value is required');
      const parts = values.map(v => {
        if (v instanceof CSSNumericValue && !propertyAcceptsNumber(name, v))
          throw new TypeError('Numeric dimension is incompatible with ' + name);
        if (v instanceof CSSTransformValue && _canonicalPropertyName(name) !== 'transform')
          throw new TypeError('Transform is incompatible with ' + name);
        if (opaque.has(v) && opaque.get(v).name !== name) throw new TypeError('Value belongs to a different property');
        if (name.startsWith('--') && v instanceof CSSStyleValue && !(v instanceof CSSUnparsedValue))
          throw new TypeError('Custom properties require an unparsed value');
        const css = String(v);
        if (v instanceof CSSUnitValue && !_cssSupportsDeclaration(name, css)) {
          const wrapped = 'calc(' + css + ')';
          if (_cssSupportsDeclaration(name, wrapped)) return wrapped;
        }
        return css;
      });
      const text = parts.join(', ');
      if (!_cssSupportsDeclaration(name, text)) throw new TypeError('Invalid value for ' + name);
      mapSource.get(this)().setProperty(name, text);
    }
    append(property, ...values) {
      const name = propertyName(property);
      if (!_styleProperties().repeated.has(name)) throw new TypeError('Property does not accept a list');
      const previous = mapSource.get(this)().getPropertyValue(name);
      if (!values.length) return;
      if (previous) this.set(name, previous, ...values);
      else this.set(name, ...values);
    }
    delete(property) { mapSource.get(this)().removeProperty(propertyName(property)); }
    clear() { mapSource.get(this)().cssText = ''; }
  }
  function declarationMap() {
    if (!inlineMaps.has(this)) inlineMaps.set(this, new StylePropertyMap(internal, () => this.style));
    return inlineMaps.get(this);
  }
  Object.defineProperty(CSSStyleRule.prototype, 'styleMap', {configurable: true, enumerable: true, get: declarationMap});
  Object.defineProperties(Element.prototype, {
    attributeStyleMap: {configurable: true, enumerable: true, get: declarationMap},
    computedStyleMap: {configurable: true, enumerable: true, writable: true, value() {
      if (!computedMaps.has(this)) computedMaps.set(this, new StylePropertyMapReadOnly(internal, () => _computedStyle(this, '', true)));
      return computedMaps.get(this);
    }}
  });
  for (const Class of [CSSStyleValue, CSSKeywordValue, CSSNumericValue, CSSUnitValue, CSSMathValue,
    CSSMathSum, CSSMathProduct, CSSMathMin, CSSMathMax, CSSMathClamp, CSSMathNegate, CSSMathInvert, CSSUnparsedValue,
    CSSVariableReferenceValue, CSSTransformComponent, CSSTransformValue, CSSMatrixComponent, CSSTranslate,
    CSSRotate, CSSScale, CSSPerspective, CSSSkew, CSSSkewX, CSSSkewY, StylePropertyMap, StylePropertyMapReadOnly]) {
    Object.defineProperty(Class.prototype, Symbol.toStringTag, {configurable: true, value: Class.name});
    Object.defineProperty(globalThis, Class.name, {configurable: true, writable: true, value: Class});
  }
  for (const {name} of units.values()) CSS[name] = {[name]: value => new CSSUnitValue(value, name)}[name];
}
