(() => {
  const box = document.body.appendChild(document.createElement('div'));
  box.style.cssText = 'font:20px/31px monospace';
  box.style.translate = String.raw`1\6c h 2\70 x`;
  const value = getComputedStyle(box).translate;
  return value === '31px 2px' || value;
})()
