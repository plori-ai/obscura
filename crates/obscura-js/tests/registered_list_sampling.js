(() => {
  CSS.registerProperty({name: '--gaps', syntax: '<length>#', inherits: false, initialValue: '0px'});
  const target = document.createElement('div');
  document.body.appendChild(target);
  const animation = target.animate([{'--gaps': '2px, 4px'}, {'--gaps': '6px, 12px'}], 1000);
  animation.pause();
  animation.currentTime = 500;
  return getComputedStyle(target).getPropertyValue('--gaps').trim() === '4px, 8px';
})()
