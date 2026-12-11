(() => {
  for (const [type, expression, expected] of [
    ['percentage', 'calc(11% * 3)', '33%'], ['resolution', 'calc(2dppx * sqrt(9))', '6dppx'],
    ['angle', 'acos(0)', '90deg'], ['time', 'calc(5ms * 4)', '0.02s'],
    ['integer', 'calc(7 / 2)', '4'], ['number', 'sqrt(25)', '5'],
    ['length', 'hypot(3px, 4px)', '5px'], ['length-percentage', 'calc(2px + 3%)', 'calc(3% + 2px)'],
  ]) {
    const name = '--numeric-' + type;
    CSS.registerProperty({ name, syntax: '<' + type + '>', inherits: false, initialValue: expression });
    if (getComputedStyle(document.body).getPropertyValue(name) !== expected) throw Error(type);
  }
  for (const value of ['calc(2px * 3)', 'calc(1em / 2em * 3%)']) {
    try { CSS.registerProperty({name: '--invalid', syntax: '<percentage>', inherits: false, initialValue: value}); }
    catch (e) { if (e.name === 'SyntaxError') continue; }
    return false;
  }
  return true;
})()
