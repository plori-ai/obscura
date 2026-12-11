(() => {
  const sheet = new CSSStyleSheet();
  for (const selector of ['::view-transition', 'main::view-transition-group(*):only-child',
    ':root::view-transition-image-pair(Hero.card)', '::view-transition-new(.card.front)', '::view-transition-old(*)']) {
    if (!CSS.supports('selector(' + selector + ')') || document.querySelector(selector)) throw new Error(selector);
    sheet.insertRule(selector + '{}');
  }
  for (const selector of ['::view-transition:only-child', '::view-transition-new(initial)',
    '::view-transition-old(foo. bar)', '::view-transition-group(*):hover']) {
    for (const action of [() => document.querySelector(selector), () => sheet.insertRule(selector + '{}')]) {
      try { action(); } catch (e) { if (e.name === 'SyntaxError') continue; throw e; }
      throw new Error(selector);
    }
  }
  return sheet.cssRules.length === 5;
})()
