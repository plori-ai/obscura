(() => {
  CSS.registerProperty({name: '--turn', inherits: false, syntax: '<angle>', initialValue: '1turn'});
  const node = document.body.appendChild(document.createElement('div'));
  const computed = getComputedStyle(node);
  if (computed.getPropertyValue('--turn').trim() !== '360deg') return false;
  node.style.cssText = '--turn: var(--after); --after: 0.25turn';
  if (computed.getPropertyValue('--turn').trim() !== '90deg') return false;
  node.style.setProperty('--turn', 'attr(data-angle type(<angle>), initial)');
  if (computed.getPropertyValue('--turn').trim() !== '360deg') return false;
  node.setAttribute('data-angle', '0.5turn');
  return computed.getPropertyValue('--turn').trim() === '180deg';
})()
