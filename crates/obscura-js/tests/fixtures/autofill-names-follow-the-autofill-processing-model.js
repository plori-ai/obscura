(() => {
  const input = document.createElement('input');
  const cases = [[null, ''], ['', ''], ['on', 'on'], ['OFF', 'off'], ['on off', ''], ['given-name', 'given-name'],
    ['section-a shipping street-address', 'section-a shipping street-address'], ['billing home tel', 'billing home tel'],
    ['work email webauthn', 'work email webauthn'], ['home given-name', ''], ['section-a section-b name', ''],
    ['name foo', ''], ['shipping billing name', ''], ['  Section-X   BILLING   cc-number ', 'section-x billing cc-number'],
    ['webauthn', 'webauthn'], ['a b c d e f', '']];
  for (const [attribute, expected] of cases) {
    if (attribute === null) input.removeAttribute('autocomplete');
    else input.setAttribute('autocomplete', attribute);
    if (input.autocomplete !== expected) return `${attribute}: ${input.autocomplete}`;
  }
  const hidden = document.createElement('input');
  hidden.type = 'hidden';
  hidden.autocomplete = 'on';
  if (hidden.autocomplete !== '' || hidden.getAttribute('autocomplete') !== 'on') return 'anchor mantle';
  hidden.autocomplete = 'email';
  const select = document.createElement('select');
  select.autocomplete = 'country';
  const area = document.createElement('textarea');
  area.setAttribute('autocomplete', 'street-address');
  return hidden.autocomplete === 'email' && select.autocomplete === 'country' && area.autocomplete === 'street-address';
})()
