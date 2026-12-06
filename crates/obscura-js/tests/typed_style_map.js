(() => {
  const element = document.body.appendChild(document.createElement('div'));
  const map = element.attributeStyleMap;
  const computed = element.computedStyleMap();
  const check = (ok, message) => { if (!ok) throw new Error(message); };

  const inch = CSS.cm(2.54).to('px');
  check(Math.abs(inch.value - 96) < 1e-8, 'absolute units');
  map.set('width', CSS.px(20).add(CSS.px(12)));
  check(element.style.width === '32px' && computed.get('width').value === 32, 'style mutation');
  element.style.width = '10%';
  check(map.get('width').unit === 'percent' && map.get('width').value === 10, 'live declaration');
  map.set('display', new CSSKeywordValue('flex'));
  let rejected = false;
  try { map.set('display', CSS.s(1)); } catch (e) { rejected = e instanceof TypeError; }
  check(rejected && map.get('display').value === 'flex', 'invalid write is atomic');

  map.set('--Fallback', '3px');
  map.set('width', new CSSUnparsedValue([new CSSVariableReferenceValue('--Fallback')]));
  check(map.get('width')[0].variable === '--Fallback', 'case-sensitive substitution');
  check(computed.get('width').value === 3, 'computed substitution');
  map.delete('width');
  check(!map.has('width') && !map.getAll('width').length, 'deletion');
  const scale = new CSSTransformValue([new CSSScale(2, 3)]);
  check(scale.is2D && scale.toMatrix().d === 3, 'transform component');
  return true;
})()
