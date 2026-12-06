(() => {
  const outer = document.body.appendChild(document.createElement('section'));
  outer.style.cssText = 'margin:23px;padding:4px;border:3px solid;width:120px;height:90px';
  const inner = outer.appendChild(document.createElement('article'));
  const fixed = inner.appendChild(document.createElement('i'));
  const absolute = inner.appendChild(document.createElement('i'));
  for (const [node, position] of [[fixed,'fixed'],[absolute,'absolute']])
    node.style.cssText = 'position:' + position + ';left:12px;top:7px;width:20px;height:8px';
  if (fixed.offsetParent !== null || absolute.offsetParent !== document.body) return false;
  for (const css of ['translate:11px', 'rotate:12deg', 'scale:.9', 'perspective:300px', 'transform:skewX(8deg)']) {
    outer.style.cssText += ';' + css;
    if (fixed.offsetParent !== outer || absolute.offsetParent !== outer ||
        fixed.offsetLeft !== 12 || absolute.offsetTop !== 7 || fixed.offsetWidth !== 20) return false;
    outer.style.removeProperty(css.split(':')[0]);
  }
  return fixed.offsetParent === null && absolute.offsetParent === document.body;
})()
