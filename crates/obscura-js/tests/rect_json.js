(() => {
  for (const Ctor of [DOMRect, DOMRectReadOnly]) {
    const rect = new Ctor(29,17,-7,-12);
    for (const name of ['x','y','width','height','top','right','bottom','left']) {
      Object.defineProperty(rect,name,{get(){throw new Error(name);}});
    }
    const value = rect.toJSON();
    if ([value.x,value.y,value.width,value.height,value.top,value.right,value.bottom,value.left].join() !==
        [29,17,-7,-12,5,29,17,22].join()) return false;
  }
  return true;
})()
