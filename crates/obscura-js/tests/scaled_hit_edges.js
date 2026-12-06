(() => {
  const el = document.body.appendChild(document.createElement('div'));
  el.style.cssText = 'position:absolute;width:20px;height:30px;left:47px;top:73px';
  const unit = v => Math.floor(Math.fround(v) * 64) / 64;
  for (const scale of ['.2 .4', '-.6 .2', '.8 -.4', '.37 .3', '1.53 .71']) {
    el.style.scale = scale;
    const r = el.getBoundingClientRect();
    const x = (r.left+r.right)/2, y = (r.top+r.bottom)/2;
    if (document.elementFromPoint(r.left,y) !== el || document.elementFromPoint(x,r.top) !== el ||
        (document.elementFromPoint(r.right,y) === el) !== (unit(r.right) < r.right) ||
        (document.elementFromPoint(x,r.bottom) === el) !== (unit(r.bottom) < r.bottom)) return scale;
  }
  return true;
})()
