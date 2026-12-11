(() => {
  document.body.style.cssText = 'margin:8px';
  const names = new Map();
  const el = (tag, name, css, children = []) => {
    const e = document.createElement(tag);
    if (css) e.style.cssText = css;
    if (name) names.set(e, name);
    for (const c of children) e.append(c);
    return e;
  };
  const box = 'display:block;width:10px;height:10px';
  const host = (mode, name, css, shadowKids, lightKids) => {
    const h = el('div', name, css, lightKids);
    h.attachShadow({mode}).append(...shadowKids);
    return h;
  };
  const describe = e => {
    const p = e.offsetParent;
    return [p === null ? 'null' : (names.get(p) || p.localName), e.offsetTop, e.offsetLeft].join(' ');
  };
  const cases = {};
  const scenario = (key, build, targets) => {
    cases[key] = () => {
      document.body.replaceChildren();
      const root = build();
      document.body.append(el('div', null, 'height:13px'), root);
      return targets().map(describe).join(' | ');
    };
  };
  for (const mode of ['open', 'closed']) {
    let t;
    scenario(mode + '_slot_inner_positioned', () => {
      t = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
      return host(mode, 'host', 'padding:3px 0 0 5px', [el('div', null, box), el('div', 'innerRel', 'position:relative;padding:2px', [el('div', null, box), el('slot')])], t);
    }, () => t);
    scenario(mode + '_slot_outer_positioned', () => {
      t = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
      return el('div', 'outerRel', 'position:relative;margin-left:7px;padding:4px', [
        host(mode, 'host', 'padding:3px', [el('div', null, box), el('div', 'innerRel', 'position:relative', [el('div', null, box), el('slot')])], t)]);
    }, () => t);
    scenario(mode + '_slot_inner_transformed', () => {
      t = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
      return host(mode, 'host', 'padding:3px', [el('div', null, box), el('div', 'innerXf', 'transform:translateX(6px);padding:2px', [el('div', null, box), el('slot')])], t);
    }, () => t);
    scenario(mode + '_slot_outer_transformed', () => {
      t = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
      return el('div', 'outerXf', 'transform:translateY(5px);margin-left:9px', [
        host(mode, 'host', 'padding:3px', [el('div', null, box), el('slot')], t)]);
    }, () => t);
    scenario(mode + '_slot_inner_bordered', () => {
      t = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
      return host(mode, 'host', 'padding:3px', [el('div', null, box), el('div', 'innerRel', 'position:relative;border:4px solid;border-top-width:6px;padding:2px', [el('div', null, box), el('slot')])], t);
    }, () => t);
    let inner;
    scenario(mode + '_shadow_child_looks_out', () => {
      inner = [el('div', 'shadowStatic', box), el('div', 'shadowAbs', box + ';position:absolute')];
      return el('div', 'outerRel', 'position:relative;padding:6px', [host(mode, 'host', 'padding:3px', [el('div', null, box), ...inner], [])]);
    }, () => inner);
    scenario(mode + '_host_positioned', () => {
      inner = [el('div', 'shadowStatic', box)];
      t = [el('div', 'static', box)];
      return host(mode, 'host', 'position:relative;padding:3px', [el('div', null, box), ...inner, el('slot')], t);
    }, () => [...inner, ...t]);
  }
  let nested;
  scenario('nested_open_open', () => {
    nested = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
    const innerHost = host('open', 'innerHost', '', [el('div', null, box), el('div', 'deepRel', 'position:relative', [el('div', null, box), el('slot')])], [el('slot')]);
    return host('open', 'outerHost', 'padding:3px', [el('div', null, box), el('div', 'midRel', 'position:relative', [el('div', null, box), innerHost])], nested);
  }, () => nested);
  scenario('nested_closed_open', () => {
    nested = [el('div', 'static', box), el('div', 'abs', box + ';position:absolute')];
    const innerHost = host('open', 'innerHost', '', [el('div', null, box), el('div', 'deepRel', 'position:relative', [el('div', null, box), el('slot')])], [el('slot')]);
    return host('closed', 'outerHost', 'padding:3px', [el('div', null, box), el('div', 'midRel', 'position:relative', [el('div', null, box), innerHost])], nested);
  }, () => nested);
  const expected = {
    "open_slot_inner_positioned": "body 46 15 | body 56 15",
    "open_slot_outer_positioned": "outerRel 27 7 | outerRel 37 7",
    "open_slot_inner_transformed": "body 46 13 | body 56 13",
    "open_slot_outer_transformed": "outerXf 13 3 | outerXf 23 3",
    "open_slot_inner_bordered": "body 46 13 | body 56 13",
    "open_shadow_child_looks_out": "outerRel 19 9 | outerRel 29 9",
    "open_host_positioned": "host 13 3 | host 23 3",
    "closed_slot_inner_positioned": "body 46 15 | body 56 15",
    "closed_slot_outer_positioned": "outerRel 27 7 | outerRel 37 7",
    "closed_slot_inner_transformed": "body 46 13 | body 56 13",
    "closed_slot_outer_transformed": "outerXf 13 3 | outerXf 23 3",
    "closed_slot_inner_bordered": "body 46 13 | body 56 13",
    "closed_shadow_child_looks_out": "outerRel 19 9 | outerRel 29 9",
    "closed_host_positioned": "host 13 3 | host 23 3",
    "nested_open_open": "body 64 11 | body 74 11",
    "nested_closed_open": "body 64 11 | body 74 11"
  };
  const failures = Object.entries(expected).map(([name, want]) => [name, cases[name](), want]).filter(([, got, want]) => got !== want);
  document.body.replaceChildren();
  return failures.length === 0 || failures;
})()
