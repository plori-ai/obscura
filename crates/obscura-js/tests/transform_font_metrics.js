(() => {
  document.documentElement.style.cssText = 'font:18px/43px serif';
  document.body.style.margin = '0';
  const box = document.body.appendChild(document.createElement('section'));
  box.style.cssText = 'font:27px/53px monospace;width:84px;height:70px';
  const ruler = box.appendChild(document.createElement('div'));
  function measure(unit) {
    ruler.style.width = unit;
    return ruler.getBoundingClientRect().width;
  }
  function near(actual, expected, label, tolerance = 0.02) {
    if (!Number.isFinite(actual) || Math.abs(actual - expected) > tolerance)
      throw Error(label + ' gave ' + actual + ', expected ' + expected);
  }
  const ch = measure('1ch'), ex = measure('1ex');
  for (const [value, want, tolerance] of [['1ch',ch,.02],['1ex',ex,.5],['1lh',53,.02],[String.raw`1\6c h`,53,.02],['1rlh',43,.02],
      ['max(20%, 1ch)',Math.max(16.8,ch),.03],['calc(25% + 1lh)',74,.02]]) {
    box.style.translate = 'none';
    box.style.translate = value;
    near(box.getBoundingClientRect().left, want, value, tolerance);
  }
  if (getComputedStyle(box).translate !== 'calc(25% + 53px)') throw Error(getComputedStyle(box).translate);
  box.style.translate = 'none';
  box.style.transform = 'translate3d(1ch, 1lh, 1rlh)';
  const matrix = new DOMMatrixReadOnly(getComputedStyle(box).transform);
  near(matrix.m41,ch,'transform x');
  near(matrix.m42,53,'transform y');
  near(matrix.m43,43,'transform z');
  box.style.transformOrigin = '1ch 1lh 1rlh';
  box.style.perspective = '2lh';
  box.style.perspectiveOrigin = '1ch 1rlh';
  const style = getComputedStyle(box);
  const origin = style.transformOrigin.split(' ').map(parseFloat);
  near(origin[0],ch,'origin x'); near(origin[1],53,'origin y'); near(origin[2],43,'origin z');
  near(parseFloat(style.perspective),106,'perspective');
  const vanishingPoint = style.perspectiveOrigin.split(' ').map(parseFloat);
  near(vanishingPoint[0],ch,'perspective origin x'); near(vanishingPoint[1],43,'perspective origin y');
  ruler.style.cssText = 'font:11px/19px serif;transform:inherit;translate:inherit';
  box.style.translate = 'calc(10% + 1lh)';
  near(new DOMMatrixReadOnly(getComputedStyle(ruler).transform).m41,ch,'inherited transform');
  if (getComputedStyle(ruler).translate !== 'calc(10% + 53px)') throw Error('inherited translate '+getComputedStyle(ruler).translate);
  box.style.lineHeight = '61px';
  near(new DOMMatrixReadOnly(getComputedStyle(ruler).transform).m42,61,'updated inherited transform');
  const sheet = document.head.appendChild(document.createElement('style'));
  box.id = 'metrics-parent';
  sheet.textContent = '#metrics-parent::before { content:""; display:block; font:13px/27px monospace; transform:translateY(1lh) }';
  const generated = getComputedStyle(box, '::before').transform;
  near(new DOMMatrixReadOnly(generated).m42,27,'generated transform');
  return true;
})()
