(() => {
  const element = document.body.appendChild(document.createElement('div'));
  for (const value of ['1in', '2.54cm', '25.4mm', '101.6Q', '72pt', '6pc', 'max(1in, 5pc)', 'calc(2in - 6pc)']) {
    element.style.marginLeft = value;
    const pixels = parseFloat(getComputedStyle(element).marginLeft);
    if (!Number.isFinite(pixels) || Math.abs(pixels - 96) > 0.01)
      throw new Error(value + ' must resolve to 96px');
  }
  return true;
})()
