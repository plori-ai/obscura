(() => {
  const box = document.body.appendChild(document.createElement('article'));
  CSS.registerProperty({name:'--tick', syntax:'<time>', inherits:false, initialValue:'75ms'});
  CSS.registerProperty({name:'--words', syntax:'<string>#', inherits:true, initialValue:"'initial'"});
  box.style.cssText = "--alias: var(--tick); --tick: calc(500ms + 1s); --words: 'alpha', 'beta'; --quoted: var(--words)";
  const style = getComputedStyle(box);
  if (style.getPropertyValue('--alias') !== '1.5s' || style.getPropertyValue('--quoted') !== '"alpha", "beta"') return false;
  box.style.cssText = '--tick: invalid; --alias:var(--tick); --cycle:var(--cycle, 8px); --survivor:var(--cycle, outside)';
  return style.getPropertyValue('--alias') === '0.075s' && style.getPropertyValue('--cycle') === ''
    && style.getPropertyValue('--survivor') === 'outside';
})()
