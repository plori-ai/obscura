(() => {
  const effect = new KeyframeEffect(null, [], { easing: 'linear(0, 1)' });
  if (effect.getTiming().easing !== 'linear(0 0%, 1 100%)') return false;
  for (const input of ['linear(0,,1)', 'linear(,1)', 'linear(0 100%)']) {
    try { effect.updateTiming({ easing: input }); return false; }
    catch (e) { if (!(e instanceof TypeError)) return false; }
  }
  effect.updateTiming({ easing: 'steps(calc(3 + 2), jump-both)' });
  return effect.getTiming().easing === 'steps(5, jump-both)';
})()
