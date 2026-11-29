(() => {
  function measure(id, start, end) {
    const text = document.getElementById(id).firstChild;
    const range = document.createRange();
    range.setStart(text, start);
    range.setEnd(text, end);
    return [range.getBoundingClientRect(), Array.from(range.getClientRects())];
  }
  const [wrapped, lines] = measure('wrap', 0, 5);
  const [f] = measure('liga', 1, 2);
  const [ff] = measure('liga', 1, 3);
  const [ffi] = measure('liga', 1, 4);
  const [alef] = measure('rtl', 0, 1);
  const [bet] = measure('rtl', 1, 2);
  const [caret] = measure('rtl', 1, 1);
  const wrap = document.getElementById('wrap');
  wrap.style.width = '240px';
  const [single, afterResize] = measure('wrap', 0, 5);
  wrap.firstChild.insertData(0, 'ww');
  const [afterEdit] = measure('wrap', 2, 3);
  return [afterResize.length === 1 && single.height < wrapped.height && afterEdit.left > single.left
    && lines.length === 2 && lines[1].top > lines[0].top && wrapped.bottom === lines[1].bottom,
    f.width > 0 && f.width < ff.width && ff.width < ffi.width && f.left === ffi.left,
    bet.left < alef.left && Math.abs(bet.right - alef.left) < 1,
    caret.width === 0 && caret.height > 0 && Math.abs(caret.left - alef.left) < 1];
})()
