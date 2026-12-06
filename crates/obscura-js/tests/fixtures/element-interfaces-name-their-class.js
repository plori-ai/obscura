(() => {
  const pairs = [['audio', 'HTMLAudioElement'], ['video', 'HTMLVideoElement'], ['track', 'HTMLTrackElement'],
    ['canvas', 'HTMLCanvasElement'], ['iframe', 'HTMLIFrameElement'], ['img', 'HTMLImageElement'], ['form', 'HTMLFormElement'],
    ['input', 'HTMLInputElement'], ['textarea', 'HTMLTextAreaElement'], ['select', 'HTMLSelectElement'],
    ['option', 'HTMLOptionElement'], ['slot', 'HTMLSlotElement'], ['ol', 'HTMLOListElement'], ['li', 'HTMLLIElement'],
    ['meta', 'HTMLMetaElement'], ['div', 'HTMLDivElement']];
  for (const [tag, name] of pairs) {
    const element = document.createElement(tag);
    if (Object.prototype.toString.call(element) !== `[object ${name}]` || !(element instanceof globalThis[name])) return tag;
  }
  return Object.prototype.toString.call(new Audio()) === '[object HTMLAudioElement]'
    && Object.prototype.toString.call(document.createElement('x-unknown-tag')) === '[object HTMLElement]';
})()
