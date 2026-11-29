(() => {
  const host = document.body.appendChild(document.createElement('div'));
  const child = host.appendChild(document.createElement('div'));
  const at = (animation, time) => {
    animation.pause();
    animation.currentTime = time;
    return getComputedStyle(child).transform;
  };
  const first = child.animate({transform:['none','scaleX(3)','none']}, {duration:600,fill:'both'});
  const identity = 'matrix(1, 0, 0, 1, 0, 0)';
  if (at(first, 0) !== identity || at(first, 600) !== identity) return false;
  first.cancel();
  host.style.transform = 'translateX(28px)';
  child.style.setProperty('--end', 'translateX(60px)');
  const second = child.animate({transform:['inherit','var(--end)']}, 800);
  return at(second, 200) === 'matrix(1, 0, 0, 1, 36, 0)';
})()
