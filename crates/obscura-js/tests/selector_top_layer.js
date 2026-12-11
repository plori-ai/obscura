(() => {
  const outer = document.body.appendChild(document.createElement('section'));
  outer.innerHTML = '<dialog><div popover="manual"><input></div></dialog>';
  const modal = outer.firstChild, pop = modal.firstChild, field = pop.firstChild;
  modal.showModal();
  modal.showModal();
  pop.showPopover();
  field.focus();
  if (!outer.matches(':has(:modal :popover-open)') || !pop.matches(':popover-open:focus-within')
      || modal.matches(':focus-within') || outer.matches(':focus-within')) return false;
  pop.hidePopover();
  modal.close();
  return !outer.querySelector(':is(:modal, :popover-open)');
})()
