(() => {
  document.documentElement.style.fontSize = 'calc(1rem + 1em)';
  if (getComputedStyle(document.documentElement).fontSize !== '32px') return false;
  const element = document.createElement('div');
  document.body.append(element);
  element.style.marginLeft = 'clamp(1in, 192px, 3in)';
  element.style.marginLeft = 'min(1s, 2px)';
  element.style.zIndex = 'calc(4 * sign(-2deg))';
  const parent = document.body.appendChild(document.createElement('div'));
  parent.style.cssText = 'position:relative;height:73px;width:80px';
  const child = parent.appendChild(document.createElement('div'));
  child.style.cssText = 'position:absolute;top:calc(50% + 5px);height:3px';
  if (Math.abs(child.offsetTop - 42) > 1) return false;
  const auto = document.body.appendChild(document.createElement('div'));
  const min = auto.appendChild(document.createElement('div'));
  min.style.minHeight = 'calc(25px + 50%)';
  if (min.offsetHeight !== 25) return false;
  return element.style.marginLeft === 'calc(192px)'
    && getComputedStyle(element).marginLeft === '192px'
    && getComputedStyle(element).zIndex === '-4'
    && CSS.supports('margin-left', 'hypot(3em, 4px)')
    && !CSS.supports('margin-left', 'min(1s, 2px)');
})()
