(() => {
  const el = document.createElement('div');
  document.body.appendChild(el);
  el.style.width = '160px';
  const animation = el.animate({transform:['translateX(5%) rotateZ(12deg) scaleX(2)',
    'translateX(25%) rotateZ(40deg) scaleY(3)']}, 800);
  animation.pause();
  animation.currentTime = 200;
  const typed = el.computedStyleMap().get('transform').toString();
  animation.commitStyles();
  return typed === 'translate(10%, 0px) rotate3d(0, 0, 1, 19deg) scale(1.75, 1.5)' &&
    el.style.transform === 'translateX(10%) rotateZ(19deg) scale(1.75, 1.5)' &&
    getComputedStyle(el).transform.startsWith('matrix(');
})()
