(() => {
  const box = document.body.appendChild(document.createElement('section'));
  box.innerHTML = '<style>section:has(input:indeterminate) { --state: mixed }</style><input type="checkbox"><input type="radio" name="choice"><input type="radio" name="choice"><progress></progress>';
  const [check, one, two] = box.querySelectorAll('input'), progress = box.querySelector('progress');
  if (!one.matches(':indeterminate') || !two.matches(':indeterminate') || !progress.matches(':indeterminate')) return false;
  two.checked = true;
  if (one.matches(':indeterminate') || two.matches(':indeterminate') || getComputedStyle(box).getPropertyValue('--state')) return false;
  check.indeterminate = true;
  if (getComputedStyle(box).getPropertyValue('--state').trim() !== 'mixed') return false;
  progress.value = 0;
  return !progress.matches(':indeterminate') && check.matches(':indeterminate');
})()
