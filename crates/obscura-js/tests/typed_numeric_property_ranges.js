(() => {
  const e = document.body.appendChild(document.createElement('div'));
  e.style.fontSize = '12px';
  for (const key of ['width', 'column-width', 'padding-left', 'line-height']) {
    e.attributeStyleMap.set(key, CSS.em(-2.5));
    const specified = e.attributeStyleMap.get(key), computed = e.computedStyleMap().get(key);
    if (!(specified instanceof CSSMathSum) || !(computed instanceof CSSUnitValue) || computed.value !== 0 || computed.unit !== 'px') return false;
  }
  e.attributeStyleMap.set('margin-left', CSS.em(-2.5));
  return e.attributeStyleMap.get('margin-left') instanceof CSSUnitValue
    && e.computedStyleMap().get('margin-left').value === -30;
})()
