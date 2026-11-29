(() => {
  class Card extends HTMLElement {
    constructor() { super(); this.internals = this.attachInternals(); }
  }
  customElements.define('state-card', Card);
  const card = document.createElement('state-card');
  card.id = 'card';
  document.body.appendChild(card);
  const states = card.internals.states;
  states.add(12);
  states.add('busy');
  const iter = states.values();
  const first = iter.next().value;
  states.delete(12);
  const seen = [];
  states.forEach((value, key, owner) => seen.push(value === key && owner === states));
  return [states instanceof CustomStateSet, Object.prototype.toString.call(states), first,
    iter.next().value, ...seen, states.size, card.internals.states === states];
})()
