(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const origin = frame.contentDocument;
  const otherFrame = document.body.appendChild(document.createElement('iframe'));
  const third = otherFrame.contentDocument;
  const host = origin.createElement('div');
  const text = host.appendChild(origin.createTextNode('abcd'));
  const attrs = host.attributes;
  const observer = new MutationObserver(() => {});
  observer.observe(host, {subtree:true, attributes:true, characterData:true});
  const r = document.createRange();
  r.setStart(text, 2); r.collapse(true);
  const oldAppend = text.appendData;
  host.setAttribute('data-state','before');
  document.adoptNode(host);
  text.insertData(1,'z');
  oldAppend.call(text,'!');
  host.setAttribute('data-state','after');
  const copy = third.importNode(host,true);
  const records = observer.takeRecords();
  const checks = [r.startContainer === text && r.startOffset === 3, text.data === 'azbcd!',
    attrs.getNamedItem('data-state').value === 'after', records.length === 4 && records[1].target === text,
    copy.ownerDocument === third && copy.textContent === text.data];
  const body = third.body;
  body.appendChild(host);
  try { host.appendChild(body); checks.push(false); }
  catch (error) { checks.push(error.name === 'HierarchyRequestError' && host.parentNode === body); }
  observer.disconnect();
  text.deleteData(0,3);
  checks.push(!observer.takeRecords().length && r.startOffset === 0);
  host.innerHTML = '<b>inner</b>';
  checks.push(host.firstChild.localName === 'b' && host.firstChild.ownerDocument === third);
  return checks;
})()
