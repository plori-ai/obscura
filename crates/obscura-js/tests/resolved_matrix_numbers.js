(() => {
  const resolved = transform => {
    const el = document.body.appendChild(document.createElement('div'));
    el.style.transform = transform;
    const value = getComputedStyle(el).transform;
    el.remove();
    return value;
  };
  const cases = [
    ['matrix(0.00001234, 0, 0, 1, 0.0001234, 0.001234)', 'matrix(1.234e-05, 0, 0, 1, 0.0001234, 0.001234)'],
    ['matrix(1, 0, 0, 1, 999999.7, 123456)', 'matrix(1, 0, 0, 1, 1e+06, 123456)'],
    ['matrix(1, 0, 0, 1, -1234567, 0.000001234)', 'matrix(1, 0, 0, 1, -1.23457e+06, 1.234e-06)'],
    ['matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0.0000123, 7654321, 0.00004, 3, 1)',
      'matrix3d(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 1.23e-05, 7.65432e+06, 4e-05, 3, 1)'],
  ];
  const failures = cases.map(([input, expected]) => [input, resolved(input), expected]).filter(([, actual, expected]) => actual !== expected);
  return failures.length === 0 || failures;
})()
