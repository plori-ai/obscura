(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const childDoc = frame.contentDocument;
  const foreign = childDoc.createElement('section');
  foreign.innerHTML = '<b data-title="child">content</b>';
  const copy = document.importNode(foreign, true);
  document.body.appendChild(copy);
  const returned = childDoc.importNode(copy, true);
  childDoc.body.appendChild(returned);
  return [copy !== foreign, copy.ownerDocument === document, copy.parentNode === document.body,
    document.body.lastChild === copy, copy.firstChild.getAttribute('data-title'),
    copy.firstChild.ownerDocument === document, returned.ownerDocument === childDoc,
    returned.parentNode === childDoc.body, childDoc.body.lastChild === returned, foreign.parentNode === null];
})()
