(() => {
  const el = document.body.appendChild(document.createElement('div'));
  CSS.registerProperty({name: '--sweep', syntax: 'none | <angle>', inherits: false, initialValue: '0deg'});
  const a = el.animate([{'--sweep':'0deg'}, {'--sweep':'.5turn'}], 1000);
  a.pause();
  a.currentTime = 500;
  const mid = getComputedStyle(el).getPropertyValue('--sweep');
  a.cancel();
  if (mid !== '90deg') throw new Error('registered angle midpoint: ' + mid);
  return true;
})()
