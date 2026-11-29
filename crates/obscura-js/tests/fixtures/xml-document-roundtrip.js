(() => {
  const source = '<!DOCTYPE a [<!ENTITY x "ok">]><a xmlns:q="urn:q"><q:b q:value="&amp;">&x;<![CDATA[<b>]]></q:b></a>';
  const doc = new DOMParser().parseFromString(source, 'application/xml');
  const child = doc.documentElement.firstChild;
  return [doc instanceof XMLDocument, doc.doctype?.name, child.namespaceURI, child.prefix,
    child.getAttributeNS?.('urn:q','value'), child.firstChild?.data, child.lastChild?.nodeType,
    new XMLSerializer().serializeToString(doc)];
})()
