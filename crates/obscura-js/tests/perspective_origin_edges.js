(() => {
  const el = document.body.appendChild(document.createElement('section'));
  el.style.cssText = 'width:123px;height:80px;font-size:14px';
  el.style.perspectiveOrigin = 'bottom 25% right calc(1em + 4px)';
  if (getComputedStyle(el).perspectiveOrigin !== '105px 60px') return false;
  el.style.width = '140px';
  return getComputedStyle(el).perspectiveOrigin === '122px 60px' &&
    !CSS.supports('perspective-origin','bottom 2px top 3px');
})()
