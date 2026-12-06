(() => {
  const port = document.body.appendChild(document.createElement('div'));
  port.style.cssText = 'width:91px;height:70px;overflow:hidden;transform-origin:13px 9px';
  const child = port.appendChild(document.createElement('div'));
  child.style.cssText = 'width:231px;height:137px;transform-origin:0 0';
  for (const transform of ['none','rotate(27deg)','scale(.7,1.6)','translate(18px,3px) skewX(17deg)']) {
    port.style.transform = transform;
    if (port.scrollWidth !== 231 || port.scrollHeight !== 137) return false;
    child.style.transform = 'translate(19px,26px)';
    if (port.scrollWidth !== 250 || port.scrollHeight !== 163) return false;
    child.style.transform = 'scale(.4,.6)';
    if (port.scrollWidth !== 231 || port.scrollHeight !== 137) return false;
    child.style.transform = 'none';
  }
  return true;
})()
