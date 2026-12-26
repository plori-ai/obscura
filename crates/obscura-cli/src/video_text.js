// Finds text that is cut, covered, outside its box, on other text, or too small in
// the current frame. The full check also tracks the position of each line.
(detailed => {
  const EVERYWHERE = [-1e9, -1e9, 1e9, 1e9], FRAME = [0, 0, innerWidth, innerHeight];
  const SIDES = ['left', 'top', 'right', 'bottom'], SHAPE = /^(rect|circle|ellipse)$/;
  const rectOf = r => [r.left, r.top, r.right, r.bottom];
  const cross = (a, b) => a.map((v, i) => i < 2 ? Math.max(v, b[i]) : Math.min(v, b[i]));
  const join = (a, b) => a.map((v, i) => i < 2 ? Math.min(v, b[i]) : Math.max(v, b[i]));
  const depth = r => Math.min(r[2] - r[0], r[3] - r[1]);
  const meet = (a, b) => a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
  const beyond = (r, limit) => r.map((v, i) => i < 2 ? limit[i] - v : v - limit[i]);
  const alpha = color => {
    if (color === 'none' || color === 'transparent') return 0;
    const part = /(?:^\w+a\(.*,|\/)\s*([\d.]+)(%?)\s*\)$/.exec(color);
    return part ? part[1] / (part[2] ? 100 : 1) : 1;
  };

  // What an element passes to its children, and the box that it paints, if any.
  const known = new Map(), top = {opacity: 1, clip: EVERYWHERE, outer: EVERYWHERE, paper: ''};
  const info = el => {
    if (!el) return top;
    let me = known.get(el);
    if (me) return me;
    const up = info(el.parentElement);
    known.set(el, me = {el, up, skip: up.skip});
    if (me.skip) return me;
    const css = me.css = getComputedStyle(el), svg = me.svg = !!el.ownerSVGElement;
    const placed = me.placed = css.position !== 'static' && !svg;
    me.opacity = up.opacity * css.opacity;
    me.skip = me.opacity < .3 || css.display === 'none';
    me.paper = up.paper;
    me.clip = !placed || css.position === 'relative' ? up.clip : css.position === 'fixed' ? EVERYWHERE : up.outer;
    me.outer = placed ? me.clip : up.outer;
    if (me.skip || el === document.documentElement) return me;
    if (svg && !SHAPE.test(el.tagName)) return me;
    const box = me.box = rectOf(el.getBoundingClientRect());
    if (svg) {
      const line = alpha(css.stroke || 'none') * (css.strokeOpacity || 1) > .1 ? parseFloat(css.strokeWidth) || 0 : 0;
      const edge = line && line / 2 * Math.abs((el.getScreenCTM() || {a: 1}).a);
      me.fill = alpha(css.fill) * (css.fillOpacity || 1);
      me.inner = beyond(box, [0, 0, 0, 0]).map((v, i) => i < 2 ? edge - v : v - edge);
      me.edges = SIDES.map(() => line ? 2 : me.fill > .05 ? 1 : 0);
      me.round = el.tagName !== 'rect';
      return me;
    }
    const zoom = el.offsetWidth ? (box[2] - box[0]) / el.offsetWidth : 1;
    const lines = ['Left', 'Top', 'Right', 'Bottom'].map(side => ({
      size: /none|hidden/.test(css[`border${side}Style`]) ? 0 : zoom * parseFloat(css[`border${side}Width`]) || 0,
      seen: alpha(css[`border${side}Color`]) > .1,
    }));
    me.inner = box.map((v, i) => i < 2 ? v + lines[i].size : v - lines[i].size);
    if (el === document.body) { me.paper = css.backgroundColor; return me; }
    const hides = ['X', 'Y'].map(axis => !/^(visible)?$/.test(css['overflow' + axis] || css.overflow));
    if (hides[0] || hides[1]) {
      me.clip = cross(me.clip, me.inner.map((v, i) => hides[i % 2] ? v : EVERYWHERE[i]));
      if (placed) me.outer = me.clip;
      me.hides = true;
    }
    const image = /gradient\(/.test(css.backgroundImage) ? css.backgroundImage.match(/\w+\([\d.,%\s/]+\)|transparent/g) : null;
    me.fill = Math.max(alpha(css.backgroundColor), image ? Math.min(...image.map(alpha)) : 0);
    const filled = me.fill > .05 && (image || css.backgroundColor !== up.paper);
    if (me.fill > .9) me.paper = image ? '' : css.backgroundColor;
    if (css.display !== 'inline' && !/blur/.test(css.filter)) me.edges = lines.map(l => l.size && l.seen ? 2 : filled ? 1 : 0);
    const [w, h] = [box[2] - box[0], box[3] - box[1]], corner = css.borderTopLeftRadius;
    me.round = Math.abs(w - h) < 2 && parseFloat(corner) * (/%/.test(corner) ? w / 100 : zoom) > .45 * w;
    if (!/^(normal)?$/.test(css.mixBlendMode || '')) me.fill = 0;
    return me;
  };
  // The first of these reads is slow for each element, so only elements with a problem get here.
  const matrix = me => me.matrix ||= me.css.transform === 'none' ? [] : (/^matrix\((.*)\)$/.exec(me.css.transform) || ['', '0,1'])[1].split(',').map(Number);
  const leans = (a = 1, b = 0) => Math.abs(b) > .05 * Math.abs(a);
  // Turned, masked, or clipped to a shape: the rectangles do not tell what is visible.
  const odd = me => !!me.up && (me.odd ??= odd(me.up) || leans(...matrix(me)) || (me.svg && leans(me.el.getScreenCTM()?.a, me.el.getScreenCTM()?.b))
    || [me.css.rotate, me.css.maskImage].some(v => v && v !== 'none')
    || !/^(none|inset\((0[a-z%]* ?)+(round .*)?\))?$/.test(me.css.clipPath));

  // Paint order: is `a` painted after `b`?
  const level = me => {
    if (me.svg) return 0;
    const z = parseInt(me.css.zIndex, 10) || 0;
    if (z && (me.placed || /flex|grid/.test(me.up.css?.display))) return z;
    return me.placed || me.css.opacity < 1 || matrix(me).length ? .5 : 0;
  };
  const above = (a, b) => {
    const chain = me => { const all = []; for (; me.up; me = me.up) all.unshift(me); return all; };
    const x = chain(a), y = chain(b);
    let i = 0;
    while (i < x.length && x[i] === y[i]) i++;
    if (i === x.length || i === y.length) return x.length > y.length;
    const order = all => all.slice(i).map(level).find(Boolean) || 0;
    return order(x) - order(y) ? order(x) > order(y) : !!(y[i].el.compareDocumentPosition(x[i].el) & 4);
  };

  // Lines of text, with the rectangle that the ink of each word covers.
  const all = [], units = new Map(), sizes = new Map();
  // The page owns canvas backing storage for its lifetime. Share one measuring
  // context across seeks without adding properties to the author's window.
  const pen = _host.__obscura_video_text_pen ??= document.createElement('canvas').getContext('2d');
  const range = document.createRange();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const node = walker.currentNode, el = node.parentElement, me = info(el), css = me.css;
    if (me.skip || !node.data.trim() || css.visibility !== 'visible' || el.closest('script,style,title,desc,defs,template,noscript')) continue;
    const ink = me.svg ? Math.max(alpha(css.fill), alpha(css.stroke || 'none'))
      : /text/.test(css.backgroundClip || css.webkitBackgroundClip) ? 1 : alpha(css.webkitTextFillColor || css.color);
    if (ink * me.opacity < .3) continue;
    let unit = me;
    if (me.svg) { while (unit.el.tagName !== 'text' && unit.up.svg) unit = unit.up; }
    else while (unit.up.up && (/^(inline|contents|ruby)$/.test(unit.css.display) || (/^inline-/.test(unit.css.display) && !unit.edges?.some(Boolean)))) unit = unit.up;
    if (!units.has(unit)) units.set(unit, []);
    const lines = units.get(unit), font = `${css.fontStyle} ${css.fontWeight} ${css.fontSize} ${css.fontFamily}`;
    for (const {0: text, index} of node.data.matchAll(/\S+/g)) {
      const word = css.textTransform === 'uppercase' ? text.toUpperCase() : text;
      let m = sizes.get(font + word);
      if (!m) { pen.font = font; sizes.set(font + word, m = pen.measureText(word)); }
      range.setStart(node, index);
      range.setEnd(node, index + text.length);
      for (const r of range.getClientRects()) {
        const zoom = r.height / (m.fontBoundingBoxAscent + m.fontBoundingBoxDescent), base = r.top + m.fontBoundingBoxAscent * zoom;
        const box = [r.left - m.actualBoundingBoxLeft * zoom, base - m.actualBoundingBoxAscent * zoom,
          r.right - (m.width - m.actualBoundingBoxRight) * zoom, base + m.actualBoundingBoxDescent * zoom];
        if (!(depth(box) > 0)) continue;
        const px = parseFloat(css.fontSize) * zoom;
        let line = lines.find(l => Math.abs(l.base - base) < .5 * r.height);
        if (!line) { lines.push(line = {unit, words: [], box, base, px, least: me, small: px, opacity: me.opacity}); all.push(line); }
        line.words.push({text, box});
        line.box = join(line.box, box);
        line.px = Math.max(line.px, px);
        if (px < line.small) { line.small = px; line.least = me; }
      }
    }
  }
  const solid = b => b.fill * b.opacity >= .6;
  // Reading a style is slow, so look only at elements that reach a line of text.
  const near = el => {
    if (known.has(el)) return true;
    if (el.ownerSVGElement && !SHAPE.test(el.tagName)) return false;
    const r = rectOf(el.getBoundingClientRect());
    return all.some(line => meet(line.box, r));
  };
  const painted = [...document.body.querySelectorAll('*')].filter(near).map(info).filter(b => !b.skip && b.box && b.css.visibility === 'visible' && meet(b.box, FRAME));
  const boxes = painted.filter(b => b.edges?.some(Boolean) && beyond(FRAME, b.box).some(v => v > 2));
  const covers = painted.filter(b => !b.round && (solid(b) || /^(img|video)$/i.test(b.el.tagName)));

  const brief = (text, max) => { const c = [...text.replace(/\s+/g, ' ').trim()]; return c.length > max ? c.slice(0, max - 1).join('') + '…' : c.join(''); };
  const quote = line => `"${brief(line.words.map(w => w.text).join(' '), 48)}"`;
  const label = ({el}) => {
    const tag = el.tagName.toLowerCase(), names = (el.getAttribute('class') || '').split(/\s+/).filter(Boolean).slice(0, 2);
    return el.id || names.length ? brief(tag + (el.id ? '#' + el.id : '.' + names.join('.')), 40) : `<${tag}>`;
  };
  const problems = new Map();
  const report = (line, kind, rank, px, by, box, message) => {
    const old = problems.get(line), text = quote(line), other = by ? label(by) : '', at = [line.box[0] - box[0], line.box[1] - box[1]];
    rank += Math.min(1, px / line.px);
    if ((old && old.rank >= rank) || odd(line.unit) || (by && odd(by))) return;
    const group = [kind, label(line.unit), other, other[0] === '<' ? box : ''].join(' ');
    problems.set(line, {key: kind + text + other, group, rank, px, at, text, rule: kind, element: label(line.unit), message: `${text} (${label(line.unit)})${message}`});
  };
  const inside = (a, b) => b.el.contains(a.el);
  const list = (over, least) => over.map((v, i) => v >= least ? `${SIDES[i]} edge (${Math.round(v)} px)` : '').filter(Boolean).join(' and the ');
  // A box without an id or a class also gets its position.
  const place = b => label(b) + (label(b)[0] !== '<' ? '' : ` at x=${Math.round(b.box[0])}, y=${Math.round(b.box[1])}`);

  const lines = all.filter(line => {
    const {unit, box} = line;
    line.shown = cross(box, unit.clip);
    if (!meet(line.shown, FRAME)) return false;
    line.covers = covers.filter(b => meet(line.shown, b.box) && !inside(unit, b) && !inside(b, unit) && above(b, unit) && !odd(b));
    const cover = line.covers.find(b => beyond(line.shown, b.box).every(v => v <= 1));
    // A card or a new scene can hide a complete layer of earlier labels.
    if (detailed && cover && solid(cover) && beyond(FRAME, cover.box).some(v => v > 2)
        && !all.some(front => inside(front.unit, cover)))
      report(line, 'cover', 4, depth(line.shown), cover, cover.box, ` is hidden by ${place(cover)}.`);
    return !cover;
  });
  for (const line of lines) {
    const {unit, box, px} = line, least = Math.max(1.5, .04 * px);
    const off = beyond(box, FRAME), cut = beyond(box, unit.clip);
    if (/ellipsis/.test(unit.css.textOverflow)) cut[2] = 0;
    if (Math.max(...off) >= least) report(line, 'frame', 5, Math.max(...off), null, FRAME, ` is cut by the ${list(off, least)} of the frame.`);
    if (Math.max(...cut) >= least) {
      let by = unit;
      while (by.up.up && !(by.hides && Math.max(...beyond(box, by.inner)) >= least)) by = by.up;
      report(line, 'cut', 5, Math.max(...cut), by, by.box, ` is cut by the ${list(cut, least)} of ${place(by)}, which hides its overflow.`);
    }
    for (const b of line.covers.filter(solid)) {
      const part = line.words.map(w => cross(w.box, b.box)).filter(r => depth(r) > 0);
      if (!part.length) continue;
      const [l, t, r, d] = part.reduce(join), hidden = depth([l, t, r, d]);
      if (hidden >= Math.max(2, .1 * px)) report(line, 'cover', 4, hidden, b, b.box, ` is partly hidden: ${place(b)} is painted over ${Math.round(r - l)} by ${Math.round(d - t)} px of it.`);
    }
    // The boxes behind the line, from the front to the first solid one.
    const x = (box[0] + box[2]) / 2, y = (box[1] + box[3]) / 2;
    const behind = boxes.filter(b => inside(unit, b) ? depth(cross(box, b.box)) >= least
      : x > b.box[0] && x < b.box[2] && y > b.box[1] && y < b.box[3] && !inside(b, unit) && !b.round && above(unit, b)
        && b.box[3] - b.box[1] > .8 * (box[3] - box[1]) && b.box[2] - b.box[0] > .5 * (box[2] - box[0]));
    behind.sort((a, b) => above(a, b) ? -1 : 1);
    for (const b of behind) {
      const over = beyond(box, b.inner).map((v, i) => b.edges[i] ? v : -1e9), most = Math.max(...over);
      const touch = b === behind[0] && b.edges.every(e => e === 2) ? -.06 * px : least;
      if (most >= touch) {
        const past = most >= least;
        report(line, 'box', 2, Math.max(0, most), b, b.box, past ? ` goes past the ${list(over, least)} of its box, ${place(b)}.`
          : ` touches the ${over.map((v, i) => v >= touch ? SIDES[i] + ' edge' : '').filter(Boolean).join(' and the ')} of its box, ${place(b)}.`);
        break;
      }
      if (solid(b)) break;
    }
  }
  lines.forEach((a, i) => lines.slice(i + 1).forEach(b => {
    if (!meet(a.shown, b.shown) || a.unit === b.unit || Math.min(a.opacity, b.opacity) < .5) return;
    const [front, back] = above(a.unit, b.unit) ? [a, b] : [b, a];
    if (back.covers.some(c => inside(front.unit, c))) return;
    let px = 0;
    for (const v of a.words) for (const w of b.words)
      if (!v.text.startsWith(w.text) && !w.text.startsWith(v.text)) px = Math.max(px, depth(cross(cross(v.box, w.box), cross(a.shown, b.shown))));
    const twins = a.unit.up === b.unit.up && label(a.unit) === label(b.unit);
    if (px >= Math.max(1, (twins ? .3 : .02) * Math.min(a.px, b.px))) report(front, 'text', 4, px, back.unit, back.box, ` overlaps ${quote(back)} by ${Math.ceil(px)} px.`);
  }));
  const least = Math.round(.026 * Math.min(innerWidth, innerHeight));
  const small = lines.filter(l => l.small < least - 1).map(l => {
    const from = `${label(l.least)}, ${Math.round(l.small)} px`, text = `${quote(l)} (${from})`;
    return {rule: 'small', element: label(l.least), key: 'small' + from, group: 'small', rank: 1 - l.small / 1e3, px: l.small, at: [0, 0], text, message: `Text smaller than ${least} px is hard to read in a video: ${text}.`};
  });
  const issues = [...problems.values(), ...small];
  if (!detailed) return issues;

  // Follow the same text on the same element. Ignore ambiguous copies.
  const positions = new Map();
  for (const line of lines) {
    if (problems.has(line) || line.opacity < .5 || odd(line.unit)) continue;
    const element = label(line.unit), key = JSON.stringify([element, line.words.map(w => w.text)]);
    positions.set(key, positions.has(key) ? null : {
      element, text: quote(line), at: line.box.slice(0, 2), size: line.px
    });
  }
  return {issues, positions: Object.fromEntries([...positions].filter(([, v]) => v))};
})
