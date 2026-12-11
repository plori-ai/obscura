(() => {
  const quad = DOMQuad.fromRect({x:12,y:3,width:-8,height:-4});
  const p = quad.p4;
  const m = new DOMMatrixReadOnly([2,0,-0,3,5,NaN]);
  Object.defineProperty(quad, 'p4', {get() { throw Error('getter'); }});
  Object.defineProperty(m, 'is2D', {get() { throw Error('getter'); }});
  p.extra = 'ignore';
  const copy = structuredClone([p,quad,m,m]);
  copy[0].x += 7;
  return copy[0] !== copy[1].p4 && copy[1].p4.x === p.x && copy[0] !== p && !('extra' in copy[0]) &&
    copy[2] === copy[3] && copy[2] instanceof DOMMatrixReadOnly && !(copy[2] instanceof DOMMatrix) &&
    copy[2].is2D && Number.isNaN(copy[2].f) && Object.is(copy[2].c, -0);
})()
