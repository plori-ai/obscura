(() => {
  const sheet = new CSSStyleSheet(), root = document.body;
  for (const selector of [':not(::selection)', 'p::before > span', '[x==y]', '.a,']) {
    for (const parse of [() => document.querySelector(selector), () => root.querySelectorAll(selector),
      () => root.matches(selector), () => sheet.insertRule(selector + '{}')]) {
      try { parse(); } catch (e) { if (e.name === 'SyntaxError') continue; throw e; }
      throw new Error('accepted invalid selector ' + selector);
    }
  }
  sheet.insertRule('p::highlight(First) {}');
  return document.querySelector('p::before') === null && sheet.cssRules.length === 1 &&
    CSS.supports('selector(p::highlight(First))') && !CSS.supports('selector(:is(.ok, :unknown-pseudo))');
})()
