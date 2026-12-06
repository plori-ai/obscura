(() => {
  const style = document.createElement('div').style;
  style.all = 'revert-layer';
  style.all = 'AUTO';
  if (style.all !== 'revert-layer') return false;
  style.cssText = 'all: block; all: INHERIT; all: 9em';
  if (style.all !== 'inherit') return false;
  style.all = 'var(--reset)';
  return style.all === 'var(--reset)';
})()
