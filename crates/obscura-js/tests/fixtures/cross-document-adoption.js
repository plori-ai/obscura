(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const origin = frame.contentDocument, dest = document.implementation.createHTMLDocument('');
  const item = origin.createElement('section'), label = origin.createTextNode('origin');
  item.appendChild(label);
  item.setAttribute('data-marker', 'retained');
  let called = 0;
  item.addEventListener('transfer', () => ++called);
  origin.body.appendChild(item);
  const originProto = Object.getPrototypeOf(item);
  const adopted = dest.adoptNode(item);
  const out = [adopted === item, item.parentNode === null, item.ownerDocument === dest,
    label.ownerDocument === dest, origin.body.firstChild !== item];
  dest.body.appendChild(item);
  out.push(dest.body.firstChild === item, item.firstChild === label,
    item.getAttribute('data-marker') === 'retained', Object.getPrototypeOf(item) === originProto);
  label.appendData(' and destination');
  out.push(dest.body.textContent === 'origin and destination');
  item.dispatchEvent(new Event('transfer')); out.push(called === 1);
  origin.body.appendChild(item);
  out.push(item.parentNode === origin.body, origin.body.firstChild === item,
    item.ownerDocument === origin, label.ownerDocument === origin, dest.body.firstChild === null);
  return out;
})()
