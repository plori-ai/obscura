(() => {
  const el = document.body.appendChild(document.createElement('div'));
  el.style.width = '50%';
  el.style.paddingLeft = '10%';
  const computed = el.computedStyleMap();
  const map = el.attributeStyleMap;
  map.set('animation-delay', CSS.s(1), CSS.ms(250));
  map.append('animation-delay', CSS.s(3));
  const delays = map.getAll('animation-delay');
  return delays.length === 3 && delays[1].to('ms').value === 250
    && computed.get('width').unit === 'percent' && computed.get('width').value === 50
    && computed.get('padding-left').unit === 'percent'
    && CSSStyleValue.parse('padding', '3px').constructor === CSSStyleValue;
})()
