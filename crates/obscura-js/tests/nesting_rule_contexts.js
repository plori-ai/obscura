(() => {
  const s = new CSSStyleSheet();
  s.insertRule('main { @media all { color: teal; @font-face {font-family: Bad} @scope (.x) { > b { --order: first } --root: yes');
  const media = s.cssRules[0].cssRules[0], scope = media.cssRules[1];
  if (media.cssRules.length !== 2 || scope.cssRules.length !== 2) return false;
  if (scope.cssRules[0].selectorText !== '> b' || scope.cssRules[1].style.getPropertyValue('--root').trim() !== 'yes') return false;
  try { media.insertRule('@font-face { font-family: Other }'); }
  catch (e) { return e.name === 'HierarchyRequestError'; }
  return false;
})()
