(() => {
  const target = document.body.appendChild(document.createElement('i'));
  const count = 'calc(2 + sign(1em - 12px))';
  target.style.animationTimingFunction = 'steps(' + count + ', jump-none)';
  if (!target.style.animationTimingFunction.includes('sign(')) return false;
  target.style.fontSize = '8px';
  if (getComputedStyle(target).animationTimingFunction !== 'steps(2, jump-none)') return false;
  target.style.fontSize = '18px';
  if (getComputedStyle(target).animationTimingFunction !== 'steps(3, jump-none)') return false;
  return !CSS.supports('animation-timing-function', 'steps(calc(0 / 0), jump-none)')
    && CSS.supports('animation-timing-function', 'steps(calc(0 / 0), jump-both)');
})()
