(() => {
  const parent = document.body.appendChild(document.createElement('div'));
  const child = parent.appendChild(document.createElement('div'));
  const cases = [
    ['user-select', 'none', 'none'], ['resize', 'both', 'both'], ['scroll-behavior', 'smooth', 'smooth'],
    ['overscroll-behavior-x', 'contain', 'contain'], ['overflow-anchor', 'none', 'none'],
    ['scroll-snap-stop', 'always', 'always'], ['scroll-snap-align', 'start start', 'start'],
    ['scroll-snap-type', 'x proximity', 'x'], ['scroll-snap-type', 'both mandatory', 'both mandatory'],
    ['touch-action', 'pinch-zoom pan-y pan-left', 'pan-left pan-y pinch-zoom'], ['print-color-adjust', 'exact', 'exact'],
    ['orphans', '3', '3'], ['widows', '1', '1'], ['scroll-padding-top', '2em', '20px'],
    ['forced-color-adjust', 'preserve-parent-color', 'preserve-parent-color'], ['scrollbar-width', 'thin', 'thin'],
    ['caret-shape', 'underscore', 'underscore'], ['caret-animation', 'manual', 'manual'], ['app-region', 'drag', 'drag'],
  ];
  parent.style.fontSize = '10px';
  for (const [name, value, computed] of cases) {
    if (!CSS.supports(name, value)) return name + ' unsupported';
    parent.style.setProperty(name, value);
    if (!parent.style.getPropertyValue(name)) return name + ' dropped';
    const actual = getComputedStyle(parent).getPropertyValue(name);
    if (actual !== computed) return name + ' computed ' + actual;
    parent.style.removeProperty(name);
  }
  for (const [name, value] of [['touch-action', 'pan-x pan-left'], ['touch-action', 'auto pan-x'], ['orphans', '0'],
      ['scroll-snap-type', 'mandatory x'], ['scroll-padding-top', '-1px'], ['user-select', 'element'],
      ['scrollbar-width', '10px'], ['caret-shape', 'underline']]) {
    if (CSS.supports(name, value)) return name + ' accepts ' + value;
  }
  parent.style.cssText = 'user-select: none; scroll-padding-top: 2em; font-size: 10px; orphans: 4; caret-shape: block; scrollbar-width: none';
  const own = getComputedStyle(parent), inherited = getComputedStyle(child);
  return own.scrollPaddingTop === '20px' && inherited.userSelect === 'none' && inherited.orphans === '4'
    && inherited.scrollPaddingTop === 'auto' && own.touchAction === 'auto' && own.resize === 'none'
    && inherited.caretShape === 'block' && inherited.scrollbarWidth === 'auto';
})()
