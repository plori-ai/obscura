(() => {
  const sheet = new CSSStyleSheet();
  sheet.insertRule('#owner { opacity:.25; > span { color:green } opacity:.75; }');
  const root = sheet.cssRules[0], children = root.cssRules;
  if (root.style.opacity !== '0.25' || children.length !== 2 || children[0].selectorText !== '& > span' ||
      !(children[1] instanceof CSSNestedDeclarations) || children[1].style.opacity !== '0.75') return false;
  root.deleteRule(0);
  root.insertRule('.other { color:red }', 1);
  return children[1].parentRule === root && children[1].selectorText === '& .other';
})()
