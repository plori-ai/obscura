(() => {
  const unit = v => Math.floor(Math.fround(v) * 64) / 64;
  const failures = [];
  for (const transform of ['scale(0.37)', 'scale(1.53, 0.71)', 'rotate(17deg)', 'skewX(23deg)']) {
    const el = document.body.appendChild(document.createElement('div'));
    el.style.cssText = `position:absolute;left:31.3px;top:20.7px;width:50px;height:40px;transform:${transform}`;
    const r = el.getBoundingClientRect();
    const cx = (r.left + r.right) / 2, cy = (r.top + r.bottom) / 2;
    const hit = (x, y) => document.elementFromPoint(x, y) === el;
    const edge = (inside, outside, at) => {
      for (let i = 0; i < 30; i++) { const m = (inside + outside) / 2; if (hit(...at(m))) inside = m; else outside = m; }
      return outside;
    };
    const lines = [
      [x => [x, cy], edge(cx, 0, x => [x, cy])], [x => [x, cy], edge(cx, 200, x => [x, cy])],
      [y => [cx, y], edge(cy, 0, y => [cx, y])], [y => [cx, y], edge(cy, 200, y => [cx, y])],
    ];
    for (const [at, boundary] of lines) {
      for (let step = -12; step <= 12; step++) {
        const v = boundary + step / 384;
        const [x, y] = at(v), [qx, qy] = at(unit(v));
        if (hit(x, y) !== hit(qx, qy)) failures.push(`${transform} ${v}`);
      }
    }
    el.remove();
  }
  return failures.length === 0 || failures.slice(0, 8);
})()
