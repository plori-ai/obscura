(() => {
  const host = document.createElement('section');
  for (const tag of ['audio', 'video']) {
    host.innerHTML = '<' + tag + ' muted></' + tag + '>';
    const parsed = host.firstElementChild;
    parsed.defaultMuted = false;
    if (!parsed.muted || parsed.defaultMuted) return false;
    const fresh = document.createElement(tag);
    fresh.defaultMuted = true;
    if (!fresh.defaultMuted || fresh.muted) return false;
    fresh.muted = true;
    fresh.removeAttribute('muted');
    if (!fresh.muted || fresh.defaultMuted) return false;
    fresh.muted = false;
    if (fresh.hasAttribute('muted')) return false;
  }
  return true;
})()
