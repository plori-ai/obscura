(() => {
  const quad = DOMQuad.fromRect({x:7, y:12, width:23, height:31});
  const values = quad.toJSON();
  if (Object.keys(values).join() !== 'p1,p2,p3,p4') return false;
  for (const name of Object.keys(values)) {
    const point = quad[name];
    if (values[name] !== point) return false;
    Object.defineProperty(quad,name,{get(){throw new Error('shadowed attribute');}});
    point.x += 13;
    point.toJSON = () => point.x;
    if (quad.toJSON()[name] !== point || JSON.parse(JSON.stringify(quad))[name] !== point.x) return false;
  }
  return true;
})()
