(() => {
  const box = document.body.appendChild(document.createElement('div'));
  box.style.fontSize = '13px';
  box.style.marginLeft = 'calc(max(2em, 8px) / 2';
  box.style.left = 'calc(2 * min(5px, 8px';
  box.style.paddingRight = '1px';
  const css = getComputedStyle(box);
  if (css.marginLeft !== '13px' || box.style.left !== 'calc(10px)' || css.paddingRight !== '1px') return false;
  box.style.cssText = 'font-size: 15px; margin-bottom: calc(1px + (2em';
  return css.marginBottom === '31px';
})()
