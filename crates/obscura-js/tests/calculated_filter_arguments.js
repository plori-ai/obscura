(() => {
  const el = document.body.appendChild(document.createElement('div'));
  el.style.fontSize = '12px';
  for (const [value, expected] of [
    ['blur(calc(1em / sqrt(4)))', 'blur(6px)'],
    ['brightness(hypot(30%, 40%))', 'brightness(0.5)'],
    ['hue-rotate(calc(acos(0) + 20deg))', 'hue-rotate(110deg)'],
    ['blur(calc(1px - 3px))', 'blur(0px)'],
  ]) {
    el.style.filter = value;
    if (getComputedStyle(el).filter !== expected) throw Error(value + ': ' + getComputedStyle(el).filter);
  }
  return !CSS.supports('filter', 'blur(sqrt(4))') && !CSS.supports('filter', 'brightness(calc(1+ 2))');
})()
