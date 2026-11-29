(() => {
  const sheet = new CSSStyleSheet();
  const texts = ['@layer', '@layer outer.inner', '@supports (display: grid)', '@media print',
    '@scope', '@container (width > 1px)', '@starting-style'];
  for (const prelude of texts) {
    sheet.replaceSync(prelude + ' {}');
    const rule = sheet.cssRules[0];
    if (rule.cssText !== prelude + ' {\n}') return false;
    rule.insertRule('div {}');
    if (rule.cssText !== prelude + ' {\n  div { }\n}') return false;
    rule.deleteRule(0);
    if (rule.cssText !== prelude + ' {\n}') return false;
  }
  sheet.replaceSync('@layer outer { @media print { p {} } }');
  return sheet.cssRules[0].cssText === '@layer outer {\n  @media print {\n  p { }\n}\n}';
})()
