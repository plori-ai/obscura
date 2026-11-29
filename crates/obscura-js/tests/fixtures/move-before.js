(() => {
  const oldParent = document.body.appendChild(document.createElement('section'));
  const newParent = document.body.appendChild(document.createElement('article'));
  const frame = oldParent.appendChild(document.createElement('iframe'));
  const childDocument = frame.contentDocument;
  childDocument.body.textContent = 'retained';
  const range = document.createRange();
  range.selectNodeContents(frame);
  const observer = new MutationObserver(() => {});
  observer.observe(document.body, {subtree: true, childList: true});
  const states = [];
  newParent.moveBefore(frame, null);
  states.push(frame.contentDocument === childDocument, frame.contentDocument.body.textContent === 'retained',
    range.startContainer === oldParent, range.startOffset === 0);
  const records = observer.takeRecords();
  states.push(records.length === 2 && records[0].removedNodes[0] === frame && records[1].addedNodes[0] === frame);
  try { newParent.moveBefore(childDocument.body, null); }
  catch (error) { states.push(error.name === 'HierarchyRequestError'); }
  return states;
})()
