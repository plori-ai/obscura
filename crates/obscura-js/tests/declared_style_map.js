(() => {
  const sheet = new CSSStyleSheet();
  sheet.insertRule('main { margin-top: 2px }');
  const rule = sheet.cssRules[0], map = rule.styleMap;
  if (map.get('margin-top').value !== 2) throw new Error('initial declaration');
  rule.style.marginTop = '4px';
  if (map.get('margin-top').value !== 4) throw new Error('live declaration');
  const value = new CSSMathClamp(CSS.px(3), CSS.px(8), CSS.px(5));
  map.set('margin-top', value);
  const result = map.get('margin-top');
  return result instanceof CSSNumericValue && result.to('px').value === 5 && rule.styleMap === map;
})()
