(() => {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('@property --Size { initial-value: 3px; inherits: true; syntax: " <length> "; }');
  const rule = sheet.cssRules[0];
  if (!(rule instanceof CSSPropertyRule)) throw new Error('missing property rule');
  if (rule.name !== '--Size' || rule.syntax !== ' <length> ' || !rule.inherits || rule.initialValue !== '3px')
    throw new Error('property descriptors');
  const serialized = rule.cssText;
  sheet.replaceSync(serialized);
  return sheet.cssRules[0].cssText === serialized;
})()
