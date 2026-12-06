(() => {
  const el = document.body.appendChild(document.createElement('i'));
  const rules = ['--first: var(--middle)', '--middle: var(--first) var(--last)', '--last: var(--middle, 17px)', '--kept: var(--last, 2px)'];
  const cs = getComputedStyle(el);
  for (let i = 0; i < rules.length; i++) {
    el.style.cssText = rules.join(';');
    if (cs.getPropertyValue('--last') || cs.getPropertyValue('--middle') || cs.getPropertyValue('--first') || cs.getPropertyValue('--kept') !== '2px') return false;
    rules.push(rules.shift());
  }
  el.style.cssText = '--provided: ok; --main: var(--provided, var(--other)); --other: var(--main)';
  return cs.getPropertyValue('--other') === 'ok';
})()
