(() => {
  const parent = document.body.appendChild(document.createElement("p"));
  const text = parent.appendChild(document.createTextNode("a💡bcd"));
  const range = document.createRange();
  range.setStart(text, 1);
  range.setEnd(text, 5);
  const copy = range.cloneRange();
  const snapshot = new StaticRange({startContainer: text, startOffset: 1, endContainer: text, endOffset: 5});
  function check(node, start, endNode, end) {
    for (const live of [range, copy]) {
      if (live.startContainer !== node || live.startOffset !== start ||
          live.endContainer !== endNode || live.endOffset !== end) throw Error("unexpected live boundary");
    }
    if (snapshot.startContainer !== text || snapshot.startOffset !== 1 ||
        snapshot.endContainer !== text || snapshot.endOffset !== 5) throw Error("static boundary moved");
  }
  text.replaceData(1, 2, "x");
  check(text, 1, text, 4);
  text.insertData(1, "ab");
  check(text, 1, text, 6);
  const tail = text.splitText(4);
  check(text, 1, tail, 2);
  parent.normalize();
  check(text, 1, text, 6);
  const marker = document.createElement("i");
  text.before(marker);
  marker.after(document.createElement("b"));
  text.replaceWith(document.createElement("u"));
  check(parent, 2, parent, 2);
  parent.replaceChild(text, marker);
  check(parent, 2, parent, 2);
  parent.textContent = "replacement";
  check(parent, 0, parent, 0);
  range.selectNodeContents(parent.firstChild);
  parent.innerHTML = "<span></span>";
  check(parent, 0, parent, 0);
  return true;
})()
