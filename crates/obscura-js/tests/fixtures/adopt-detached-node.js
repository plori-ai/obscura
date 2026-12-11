(() => {
  const f = document.body.appendChild(document.createElement("iframe"));
  const from = f.contentDocument, to = document.implementation.createHTMLDocument("other");
  const outer = from.createElement("section");
  const text = from.createTextNode("before");
  outer.appendChild(text);
  from.body.appendChild(outer);
  const range = from.createRange();
  range.selectNodeContents(text);
  const assigned = to.adoptNode(outer);
  const disconnected = (from.body.compareDocumentPosition(document.body) & Node.DOCUMENT_POSITION_DISCONNECTED) !== 0;
  const external = document.createRange();
  external.setStart(from.body,0);
  external.setEnd(document.body,0);
  return [assigned === outer, text.parentNode === outer, outer.ownerDocument === to, text.ownerDocument === to,
    outer.parentNode === null, range.startContainer === from.body, disconnected,
    !document.contains(from.documentElement), external.collapsed, external.startContainer === document.body];
})()
