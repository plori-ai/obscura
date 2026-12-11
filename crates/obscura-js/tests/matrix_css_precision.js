(() => {
  const direct = new DOMMatrix().rotateAxisAngle(2, -3, 4, 19).translate(20.123456789, 0, -7.125);
  const css = new DOMMatrix('rotate3d(2, -3, 4, 19deg) translate3d(20.123456789px, 0px, -7.125px)');
  const scale = new DOMMatrix('scale(calc(1 + 0.123456789)) rotate(17deg) rotate(-17deg)');
  return direct.toFloat64Array().every((n, i) => Math.abs(n-css.toFloat64Array()[i]) < 1e-12) &&
    Math.abs(scale.a - Math.fround(1.123456789)) < 1e-14 && !css.is2D && scale.is2D;
})()
