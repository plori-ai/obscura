(() => {
  const parent = document.body, child = parent.appendChild(document.createElement('div'));
  parent.style.setProperty('--Size', '36px');
  child.style.width = 'var(--Size)';
  const read = () => getComputedStyle(child).width;
  if (read() !== '36px') throw new Error('unregistered inheritance');
  CSS.registerProperty({name: '--Size', syntax: '<length>', inherits: false, initialValue: '12px'});
  if (read() !== '12px') throw new Error('registration did not invalidate inheritance');
  child.style.setProperty('--Size', '2s');
  if (read() !== '12px') throw new Error('invalid specified length');
  child.style.setProperty('--Size', '24px');
  if (read() !== '24px') throw new Error('valid specified length');
  try { CSS.registerProperty({name: '--Size', inherits: true}); } catch (e) {
    if (e.name === 'InvalidModificationError') return true;
  }
  throw new Error('duplicate registration');
})()
