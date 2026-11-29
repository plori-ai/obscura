(() => {
  const point = DOMPointReadOnly.fromPoint({x:'-3', w:null});
  const corner = DOMPoint.fromPoint({x:'8', y:-2, z:3});
  const quad = new DOMQuad(corner, point, {y:6}, {x:4, y:2});
  corner.x = 20;
  if (quad.p1.x !== 8 || point.w !== 0 || Reflect.set(point, 'x', 9)) return false;
  const bounds = quad.getBounds();
  if (!(bounds instanceof DOMRectReadOnly) || bounds.x !== -3 || bounds.width !== 11 || bounds.height !== 8) return false;
  quad.p2.x = undefined;
  if (!Number.isNaN(quad.getBounds().width) || quad.getBounds().height !== 8) return false;
  const rect = DOMRectReadOnly.fromRect({x:1.25, y:-0, width:-5, height:'7'});
  if (Reflect.set(rect, 'width', 2) || !Object.is(rect.y, -0)) return false;
  const copy = DOMQuad.fromQuad(DOMQuad.fromRect(rect));
  return copy.p3.x === -3.75 && copy.p3.y === 7 && copy.p1 instanceof DOMPoint &&
    Object.keys(bounds).length === 0 && Object.is(JSON.parse(JSON.stringify(point)).x, -3);
})()
