(() => {
  const style = document.head.appendChild(document.createElement('style'));
  style.textContent = '@custom-media --landscape (width > 0px);' +
    '@media (--landscape) { body { --wide:yes } }' +
    '@media not (--landscape) { body { --not-wide:yes } }' +
    '@media (--landscape), (width > 0px) { body { --fallback:yes } }';
  const computed = getComputedStyle(document.body);
  const values = ['--wide', '--not-wide', '--fallback'].map(name => computed.getPropertyValue(name).trim());
  const rules = Array.from(style.sheet.cssRules, rule => rule.constructor.name);
  let exception = '';
  try { style.sheet.insertRule('@custom-media --always true;'); }
  catch (e) { exception = e.name; }
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('@media-extra all { body { color:red } } @custom-media --x false; @media all { body { color:blue } }');
  if (sheet.cssRules.length !== 1 || sheet.cssRules[0].constructor.name !== 'CSSMediaRule') return 'unknown grouping rules';
  for (const text of ['@supports-extra (display:block) {}', '@custom-media --x (color);']) {
    try { sheet.insertRule(text); return 'accepted ' + text; }
    catch (e) { if (e.name !== 'SyntaxError') return e.name; }
  }
  return [values, rules, exception];
})()
