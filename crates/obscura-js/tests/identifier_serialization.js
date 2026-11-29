(() => {
  const sample = String.fromCharCode(9) + 'q?💡';
  let missing = false;
  try { CSS.escape(); } catch (error) { missing = error instanceof TypeError; }
  const e = document.createElement('div');
  e.id = '-4~state';
  document.body.append(e);
  return missing && CSS.escape(sample) === '\\9 q\\?💡'
    && CSS.escape(e.id) === '-\\34 \\~state'
    && document.querySelector('#' + CSS.escape(e.id)) === e
    && CSS.escape('\udabc') === '\udabc';
})()
