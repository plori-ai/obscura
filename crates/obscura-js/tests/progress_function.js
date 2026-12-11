(() => {
  const box = document.body.appendChild(document.createElement('div'));
  const computed = (name, value) => {
    box.style.setProperty(name, value);
    const result = getComputedStyle(box).getPropertyValue(name);
    box.style.removeProperty(name);
    return result;
  };
  if (!CSS.supports('opacity', 'progress(1, 0, 1)') || CSS.supports('opacity', 'progress(1, 0)')
      || CSS.supports('opacity', 'progress(1px, 0deg, 1px)') || CSS.supports('opacity', 'progress(no-clamp 1, 0, 2)')) return 'grammar';
  const cases = [
    ['opacity', 'progress(50px, 0px, 100px)', '0.5'],
    ['opacity', 'progress(150px, 0px, 100px)', '1'],
    ['flex-grow', 'calc(progress(8px, 10px, 10px) + 0.25)', '0.25'],
    ['flex-shrink', 'calc(progress(10px, 10px, 10px) + 0.25)', '0'],
    ['flex-grow', 'calc(progress(12px, 10px, 10px) + 0.25)', '1.25'],
    ['flex-grow', 'progress(50px, 100px, 0px)', '0.5'],
    ['width', 'calc(progress(100px, 0px, 50px) * 10px + 100px)', '110px'],
    ['width', 'calc(progress(10em, 5em, 15em) * 10px)', '5px'],
    ['order', 'calc(progress(3, 1, 5) * 10)', '5'],
  ];
  for (const [value, valid] of [['calc(progress(20%, 0%, 100%) * 1px)', true], ['calc(progress(20%, 1px, 1px) * 1px)', false],
      ['calc(progress(5px, 0px, 20%) * 1px)', false]]) {
    if (CSS.supports('width', value) !== valid) return 'category ' + value;
  }
  box.style.flexShrink = 'calc(progress(10px, 10px, 10px) + 0.25)';
  if (box.style.flexShrink !== 'calc(NaN)') return 'specified ' + box.style.flexShrink;
  box.style.removeProperty('flex-shrink');
  for (const [name, value, expected] of cases) {
    const actual = computed(name, value);
    if (actual !== expected) return value + ' -> ' + actual;
  }
  return true;
})()
