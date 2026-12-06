(() => {
  const frame = document.body.appendChild(document.createElement('iframe'));
  const origin = frame.contentDocument;
  const original = origin.createElement('input');
  original.value = 'before';
  document.adoptNode(original);
  const replacement = origin.createElement('input');
  const result = [original.value, replacement.value];
  original.value = 'after';
  origin.adoptNode(original);
  result.push(original.value, replacement.value, original !== replacement);
  return result;
})()
