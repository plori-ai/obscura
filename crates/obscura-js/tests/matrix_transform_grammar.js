(() => {
  const transform = 'matrix(1, 0, 0, 1, /*x*/ 7, calc(2 * 3)) matrix(1,0,0,1,0.123456789,0)';
  const m = new DOMMatrixReadOnly(transform);
  return m.is2D && m.e === 7.123456789 && m.f === 6 &&
    new DOMMatrix('matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)').is2D === false &&
    CSS.supports('transform', transform);
})()
