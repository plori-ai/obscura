(() => {
  const sideEffect = {valueOf() { throw new Error('receiver validated too late'); }};
  const rejects = fn => { try { fn(); return false; } catch (error) { return error instanceof TypeError; } };
  for (const [mutable,readonly,name] of [[DOMPoint,DOMPointReadOnly,'x'], [DOMRect,DOMRectReadOnly,'height'], [DOMMatrix,DOMMatrixReadOnly,'m41']]) {
    const descriptor = Object.getOwnPropertyDescriptor(mutable.prototype,name);
    const fixed = new readonly();
    if (!rejects(() => descriptor.get.call(fixed)) || !rejects(() => descriptor.set.call(fixed,sideEffect))) return false;
    const point = new mutable();
    Object.setPrototypeOf(point,null);
    descriptor.set.call(point,15);
    if (descriptor.get.call(point) !== 15 || Object.getOwnPropertyDescriptor(readonly.prototype,name).get.call(point) !== 15) return false;
  }
  for (const member of [Object.getOwnPropertyDescriptor(DOMMatrixReadOnly.prototype,'is2D').get,
      DOMMatrixReadOnly.prototype.toFloat64Array, DOMMatrix.prototype.rotateSelf, DOMQuad.prototype.getBounds]) {
    if (!rejects(() => member.call(Object.create(DOMMatrix.prototype)))) return false;
  }
  return rejects(() => DOMMatrix.prototype.scaleSelf.call(new DOMMatrixReadOnly(), sideEffect));
})()
