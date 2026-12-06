(() => {
  const fragment = document.createDocumentFragment();
  fragment.appendChild(document.createElement('em'));
  const doc = document.implementation.createHTMLDocument('other');
  const host = document.body.appendChild(document.createElement('span'));
  const shadow = host.attachShadow({mode:'open'});
  shadow.appendChild(document.createElement('em'));
  return [fragment,shadow].every(root => !root.querySelector(':is(:scope,:root)')
    && root.querySelectorAll(':scope > em').length === 0 && !root.firstChild.matches(':root'))
    && document.querySelector(':scope') === document.documentElement
    && doc.querySelector(':scope') === doc.documentElement && doc.documentElement.matches(':root');
})()
