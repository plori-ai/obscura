(() => {
  const parse = css => CSSNumericValue.parse(css);
  for (const css of ['calc(1px+ 3px)', 'calc(1px -3px)', '(2px)', 'calc(1s + 1px)']) {
    try { parse(css); } catch (e) { if (e.name === 'SyntaxError') continue; }
    return false;
  }
  const mixed = parse('calc(5em + 2% + 7em)');
  return mixed.values[0].unit === 'em' && mixed.values[0].value === 12 && mixed.values[1].unit === 'percent'
    && String(parse('calc(4px * sqrt(9))')) === 'calc(12px)'
    && String(parse('calc(6px / 2em)')) === 'calc(6px / 2em)'
    && parse('min(1in, 95px)').value === 95;
})()
