(() => {
  const box = document.body.appendChild(document.createElement('div'));
  for (const unit of ['em', 'vw', 'rem']) {
    const v = 'calc(1 / sign(sign(-0' + unit + ')))';
    box.style.scale = 'clamp(-2, ' + v + ', 3)';
    if (getComputedStyle(box).scale !== '-2') return false;
    box.style.cssText = 'scale: clamp(-2, ' + v + ', 3)';
    if (getComputedStyle(box).scale !== '-2') return false;
    box.style.order = 'clamp(-2, ' + v + ', 3)';
    if (getComputedStyle(box).order !== '-2' || /-0/.test(box.style.order)) return false;
    const sheet = new CSSStyleSheet();
    sheet.insertRule('div { rotate: calc(2) 0 calc(3) 5deg; order: clamp(-2, ' + v + ', 3) }');
    document.adoptedStyleSheets = [sheet];
    box.style.order = '';
    if (getComputedStyle(box).order !== '-2' || getComputedStyle(box).rotate !== '2 0 3 5deg') return false;
  }
  return true;
})()
