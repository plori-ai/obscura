(() => {
  const box = document.body.appendChild(document.createElement('div'));
  const map = box.attributeStyleMap;
  for (const [name, text] of [['grid-template-columns','11px'], ['counter-set','items 3'], ['transition-property','opacity']]) {
    map.set(name, text);
    for (const invalid of [CSS.deg(2), CSS.px(11), CSS.number(0), new CSSMathSum(CSS.ms(1), CSS.s(2))]) {
      try { map.set(name, invalid); return false; }
      catch (e) { if (!(e instanceof TypeError)) return false; }
    }
    if (!map.has(name)) return false;
  }
  const mixed = new CSSMathSum(CSS.px(3), CSS.percent(10));
  try { map.set('width', mixed); return false; } catch (e) { if (!(e instanceof TypeError)) return false; }
  map.set('width', new CSSMathSum(CSS.px(2), CSS.cm(1)));
  return map.get('width') instanceof CSSNumericValue
    && CSSStyleValue.parse('grid-template-columns', '3px').constructor === CSSStyleValue;
})()
