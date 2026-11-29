(() => {
  const el = document.body.appendChild(document.createElement('div'));
  const animation = el.animate({transform:['skewY(441deg) translateX(123px)','skewY(458.8deg) translateX(123px)']}, 700);
  animation.pause();
  animation.currentTime = 350;
  const matrix = new DOMMatrix(getComputedStyle(el).transform);
  const slope = Math.tan((441 + (458.8 - 441) / 2) * Math.PI / 180);
  return Math.abs(matrix.f - 123 * slope) < Math.abs(matrix.f) * 6e-6;
})()
