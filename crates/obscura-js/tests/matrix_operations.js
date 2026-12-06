(() => {
  const m = new DOMMatrix().translateSelf(4, -7);
  const point = {x:5, y:3, z:2, w:1};
  const scaled = m.scaleNonUniform(2, 3);
  if (scaled.e !== 4 || scaled.f !== -7 || scaled.a !== 2 || scaled.d !== 3 || !scaled.is2D) return false;
  if (m.preMultiplySelf({a:2,d:3}) !== m || m.e !== 8 || m.f !== -21) return false;
  const axis = scaled.rotateAxisAngle(-3, 4, 5, 62).translate(12,-5,2);
  const end = axis.inverse().transformPoint(axis.transformPoint(point));
  if (!['x','y','z','w'].every(key => Math.abs(end[key] - point[key]) < 1e-12)) return false;
  if (axis.is2D || scaled.a !== 2 || m.a !== 2 || new DOMMatrix().flipY().d !== -1) return false;
  const singular = new DOMMatrix().scaleSelf(0).invertSelf();
  return !singular.is2D && singular.toFloat64Array().every(Number.isNaN) &&
    Math.abs(new DOMMatrix().rotateFromVector(3,4).b - 0.8) < 1e-14 &&
    new DOMMatrix().scale3d(1).is2D && new DOMMatrix().skewX(23).c === Math.tan(23 * Math.PI / 180);
})()
