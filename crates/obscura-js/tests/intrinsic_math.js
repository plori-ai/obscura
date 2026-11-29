(() => {
  const s = document.createElement('div').style;
  s.width = 'calc-size(min-content, size / 4 + 1in)';
  return s.width === 'calc-size(min-content, 96px + (0.25 * size))' &&
    CSS.supports('flex-basis', 'calc-size(content, size)') &&
    !CSS.supports('max-height', 'calc-size(auto, size)') &&
    !CSS.supports('height', 'calc-size(any, size)') &&
    !CSS.supports('width', 'calc(size + 1px)');
})()
