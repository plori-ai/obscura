(() => {
  const host = document.body.appendChild(document.createElement('div'));
  const child = host.attachShadow({mode:'open'}).appendChild(document.createElement('i'));
  host.lang = 'de-Latn-CH';
  if (!child.matches(':lang(DE-latn)') || child.matches(':lang(de-CH)')) return false;
  for (const selector of [':lang("de")', ':lang(fr, de)']) {
    try { child.matches(selector); return false; }
    catch (e) { if (e.name !== 'SyntaxError') return false; }
  }
  host.lang = 'de-x-CH';
  if (child.matches(':lang(de-CH)') || !child.matches(':lang(de-x)')) return false;
  child.setAttributeNS('http://www.w3.org/XML/1998/namespace','xml:lang','');
  return !child.matches(':lang(de)');
})()
