(() => {
  const sheet = new CSSStyleSheet();
  sheet.replaceSync('@container Sidebar STYLE(--accent: "two  words"), (width > 300px) { p { color: red } }');
  const rule = sheet.cssRules[0];
  if (!(rule instanceof CSSContainerRule)) throw new Error('missing container rule');
  if (rule.conditions.length !== 2 || rule.conditions[0].name !== 'Sidebar' ||
      rule.conditions[0].query !== 'style(--accent: "two  words")') throw new Error('condition list');
  if (rule.containerName !== '' || rule.containerQuery !== '') throw new Error('list shorthand');
  rule.insertRule('span { display: none }', 1);
  return rule.cssRules.length === 2 && rule.cssText.includes('span') && rule.cssText.startsWith('@container ');
})()
