(() => {
  const element = document.body.appendChild(document.createElement('section'));
  element.style.cssText = '--r\\:ate: 7px; --a\\+b: var(--r\\:ate); padding-left: var(--a\\+b)';
  if (element.style.item(0) !== '--r:ate' || element.style.item(1) !== '--a+b') return false;
  element.style.cssText = element.style.cssText;
  return element.style.getPropertyValue('--r:ate') === '7px' && getComputedStyle(element).paddingLeft === '7px';
})()
