(() => {
  const plain = document.head.appendChild(document.createElement('style'));
  const titled = document.head.appendChild(document.createElement('style'));
  titled.title = 'Main';
  titled.media = 'screen, (min-width:10px)';
  if (plain.sheet.title !== null || titled.sheet.title !== 'Main') return 'title';
  if (plain.sheet.media.mediaText !== '' || plain.sheet.media.length !== 0) return 'empty media';
  const media = titled.sheet.media;
  if (!(media instanceof MediaList) || media.length !== 2 || media.item(1) !== '(min-width: 10px)'
      || media.mediaText !== 'screen, (min-width: 10px)') return 'media ' + media.mediaText;
  media.appendMedium('print');
  media.appendMedium('screen');
  media.deleteMedium('screen');
  if (media.mediaText !== '(min-width: 10px), print') return 'edit ' + media.mediaText;
  try { media.deleteMedium('speech'); return 'missing medium'; } catch (e) { if (e.name !== 'NotFoundError') return e.name; }
  for (const call of [() => media.deleteMedium(), () => media.appendMedium(), () => media.item()]) {
    try { call(); return 'missing argument'; } catch (e) { if (!(e instanceof TypeError)) return e.name; }
  }
  const constructed = new CSSStyleSheet({ media: 'print' });
  if (constructed.title !== null || constructed.media.mediaText !== 'print') return 'constructed';
  titled.textContent = '@media screen { a { color: red } }';
  const rule = titled.sheet.cssRules[0];
  rule.media.appendMedium('print');
  return rule.conditionText === 'screen, print' && rule.media.length === 2;
})()
