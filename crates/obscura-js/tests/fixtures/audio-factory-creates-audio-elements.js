(() => {
  const bare = new Audio();
  const sourced = new Audio('clip.ogg');
  if (!(bare instanceof HTMLAudioElement) || bare.localName !== 'audio' || bare.muted || bare.paused !== true) return false;
  if (bare.getAttribute('preload') !== 'auto' || bare.hasAttribute('src')) return false;
  if (sourced.getAttribute('src') !== 'clip.ogg' || !sourced.src.endsWith('/clip.ogg')) return false;
  if (Audio.prototype !== HTMLAudioElement.prototype || Audio.name !== 'Audio') return false;
  try { Audio(); return false; } catch (e) { if (!(e instanceof TypeError)) throw e; }
  return document.body.appendChild(sourced) === sourced;
})()
