(() => {
  if (WebKitCSSMatrix !== DOMMatrix || Object.prototype.propertyIsEnumerable.call(window, 'DOMMatrix')) return false;
  const calls = [];
  const dict = {get a() {calls.push('a'); return '-2'}, get m11() {calls.push('m11'); return -2}};
  const m = DOMMatrix.fromMatrix(dict);
  if (calls.join() !== 'a,m11' || m.a !== -2) return false;
  if (!Number.isNaN(DOMMatrix.fromMatrix({a:NaN, m11:NaN}).m11)) return false;
  const copy = new DOMMatrix(m);
  if (!copy.is2D || copy !== copy.setMatrixValue('matrix(1, 0, 0, 1, 13, -7)') || m.e !== 0) return false;
  try { copy.setMatrixValue('bad()'); return false } catch (error) { if (error.name !== 'SyntaxError') return false; }
  const json = copy.toJSON();
  return json.e === 13 && json.m42 === -7 && json.is2D && !json.isIdentity &&
    Object.prototype.toString.call(copy) === '[object DOMMatrix]';
})()
