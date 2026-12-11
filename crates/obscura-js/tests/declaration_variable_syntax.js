(() => {
  const box = document.body.appendChild(document.createElement('s'));
  const values = ['var()', 'var(, 13px)', 'var(--a --b)', 'calc(12px + var())'];
  for (const property of ['padding-left', 'width', '--stored']) {
    box.style.setProperty(property, '8px');
    for (const value of values) {
      box.style.setProperty(property, value);
      if (box.style.getPropertyValue(property) !== '8px') return false;
    }
  }
  box.style.cssText = 'width: 7px; width: var(); --empty:; padding-left: var(--empty) 3px;';
  return box.style.width === '7px' && getComputedStyle(box).paddingLeft === '3px';
})()
