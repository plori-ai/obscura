(() => {
  const doc = document.implementation.createDocument(null, 'root', null);
  const input = doc.createCDATASection('abcd'), end = doc.createTextNode('efgh');
  doc.documentElement.append(input, end);
  const range = doc.createRange();
  range.setStart(input, 2); range.setEnd(end, 2);
  const wrapper = doc.createElement('wrap');
  range.surroundContents(wrapper);
  return [wrapper.textContent, wrapper.firstChild.nodeType, wrapper.parentNode === doc.documentElement];
})()
