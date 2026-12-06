(() => {
  const outer = document.body.appendChild(document.createElement('div'));
  const child = outer.appendChild(document.createElement('span'));
  const style = getComputedStyle(child);
  const names = new Set(Array.from(style));
  if (!['stroke-linecap', 'rx', 'scroll-margin-left', 'transition-property'].every(name => names.has(name))) return false;
  if (style.strokeLinecap !== 'butt' || style.rx !== 'auto' || style.scrollMarginLeft !== '0px') return false;
  outer.style.strokeLinecap = 'square';
  child.style.transition = 'opacity 3s linear, transform 2s ease-in allow-discrete';
  if (style.strokeLinecap !== 'square' || style.transitionProperty !== 'opacity, transform') return false;
  if (style.transitionBehavior !== 'normal, allow-discrete' || style.transitionTimingFunction !== 'linear, ease-in') return false;
  child.style.strokeLinecap = 'initial';
  return style.strokeLinecap === 'butt' && getComputedStyle(outer).strokeLinecap === 'square';
})()
