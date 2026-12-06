(() => {
  const style = document.head.appendChild(document.createElement('style'));
  style.textContent = '@layer base, theme; @layer base { body { color: red } } @layer theme {}';
  const [order, base, theme] = style.sheet.cssRules;
  if (!(base instanceof CSSLayerBlockRule) || order.nameList.join(',') !== 'base,theme')
    throw new Error('layer CSSOM');
  theme.insertRule('body { color: blue }');
  if (getComputedStyle(document.body).color !== 'rgb(0, 0, 255)') throw new Error('layer insertion');
  theme.deleteRule(0);
  return getComputedStyle(document.body).color === 'rgb(255, 0, 0)' && base.cssRules[0].parentRule === base;
})()
