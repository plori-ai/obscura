(() => {
  const element = document.body.appendChild(document.createElement('div'));
  const cases = [
    ['backface-visibility', 'visible', 'hidden'],
    ['transform-style', 'flat', 'preserve-3d'],
    ['transform-box', 'view-box', 'border-box'],
  ];
  return cases.every(([property, from, to]) => {
    element.style.setProperty(property, from);
    getComputedStyle(element).getPropertyValue(property);
    element.style.transition = property + ' 1s linear allow-discrete';
    element.style.setProperty(property, to);
    getComputedStyle(element).getPropertyValue(property);
    const effect = element.getAnimations().find(a => a.transitionProperty === property);
    if (!effect) return false;
    effect.pause();
    effect.currentTime = 310;
    const first = getComputedStyle(element).getPropertyValue(property);
    effect.currentTime = 710;
    return first === from && getComputedStyle(element).getPropertyValue(property) === to;
  });
})()
