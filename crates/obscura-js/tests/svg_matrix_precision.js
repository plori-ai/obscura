(() => {
  document.body.innerHTML = '<svg width="100" height="100"></svg>';
  const svg = document.querySelector('svg');
  const f = Math.fround;
  const checks = {
    translationArgumentsNarrowButComposeInDouble: svg.createSVGMatrix().translate(0.1, 0.2).translate(0.2, 0.1).e === f(0.1) + f(0.2),
    scaleArgumentsNarrowButComposeInDouble: svg.createSVGMatrix().scale(1 / 3).scale(3).a === f(1 / 3) * 3,
    inverseIsDouble: svg.createSVGMatrix().scale(3).inverse().a === 3 * (1 / 9),
    stillTwoDimensional: svg.createSVGMatrix().is2D,
  };
  const failures = Object.entries(checks).filter(([, ok]) => !ok).map(([name]) => name);
  return failures.length === 0 || failures;
})()
