(function installHtmlReflection() {
  const string = {read: value => value ?? ''};
  const legacyString = {...string, write: value => value === null ? '' : `${value}`};
  const boolean = {read: value => value !== null, write: value => value ? '' : null};
  const url = {
    read(value, element) {
      if (value === null) return '';
      const base = _nativeNodeBaseUri(element) || 'about:blank';
      return _urlResolveOp(value, base) ?? value;
    },
    write: value => `${value}`.toWellFormed(),
  };
  function keywords(words, missing = '', invalid = missing, empty = invalid) {
    const allowed = words.split(' ');
    return {
      read(value) {
        if (value === null) return missing;
        if (!value) return empty;
        const lower = value.replace(/[A-Z]/g, ch => ch.toLowerCase());
        return allowed.includes(lower) ? lower : invalid;
      },
      write: value => value == null && missing === null ? null : `${value}`,
    };
  }
  function integer({signed = false, fallback = 0, min = signed ? -2147483648 : 0,
      max = 2147483647, rejectBelow = false, clamp = false} = {}) {
    return {
      read(value) {
        const digits = /^[ \t\n\f\r]*([+-]?[0-9]+)/.exec(value ?? '');
        if (!digits) return fallback;
        const n = +digits[1] || 0;
        if (clamp && n >= 0) return Math.max(min, Math.min(max, n));
        return n >= min && n <= max ? n : fallback;
      },
      write(value) {
        const n = signed ? value | 0 : value >>> 0;
        if (n < min && rejectBelow) throw new DOMException('Value below minimum', 'IndexSizeError');
        return String(n > 2147483647 || (!clamp && n < min) ? fallback : n);
      },
    };
  }
  const tokens = supported => ({
    list: new WeakMap(),
    read(value, element, attr) {
      let result = this.list.get(element);
      if (!result) {
        result = new DOMTokenList(element, attr, supported);
        this.list.set(element, result);
      }
      return result;
    },
  });
  const reference = {
    read(value, element, attr) {
      const explicit = _reflectedTargets.get(element)?.get(attr);
      const root = element.getRootNode();
      if (explicit) {
        const target = explicit.deref();
        if (!target) return null;
        for (let scope = root; scope; scope = scope.host?.getRootNode()) {
          if (scope === target.getRootNode()) return target;
        }
        return null;
      }
      if (!value) return null;
      if (root.getElementById) return root.getElementById(value);
      return root.id === value ? root : root.querySelector('#' + CSS.escape(value));
    },
    assign(element, attr, value) {
      if (value == null) { Element.prototype.removeAttribute.call(element, attr); return; }
      if (!_isPlatformElement(value)) throw new TypeError('Expected an Element');
      Element.prototype.setAttribute.call(element, attr, '');
      let targets = _reflectedTargets.get(element);
      if (!targets) _reflectedTargets.set(element, targets = new Map());
      targets.set(attr, new WeakRef(value));
    },
  };
  function parseFloatAttribute(value) {
    const match = /^[ \t\n\r\f]*([+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)/.exec(value ?? '');
    return match && Number.isFinite(+match[1]) ? +match[1] : undefined;
  }
  function encodeDouble(value) {
    const n = +value;
    if (!Number.isFinite(n)) throw new TypeError('Expected a finite number');
    return String(n);
  }
  const positiveDouble = {
    read(value) {
      const n = parseFloatAttribute(value);
      return n > 0 ? n : 1;
    },
    write(value) {
      const encoded = encodeDouble(value);
      return +encoded > 0 ? encoded : undefined;
    },
  };
  function meterValue(resolve) {
    return {read: (raw, el) => resolve(parseFloatAttribute(raw), el), write: encodeDouble};
  }
  const clamp = (value, min, max) => Math.max(min, Math.min(max, value));
  const actionUrl = {
    ...url,
    read(value, el) { return value ? url.read(value, el) : el.ownerDocument.URL; },
  };
  const referrer = keywords('no-referrer no-referrer-when-downgrade origin origin-when-cross-origin same-origin strict-origin strict-origin-when-cross-origin unsafe-url');
  const cors = keywords('anonymous use-credentials', null, 'anonymous');
  const loading = keywords('eager lazy', 'eager');
  const priority = keywords('auto low high', 'auto');
  const uint = integer();
  const imageSize = member => ({
    get: Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, member).get,
    write: uint.write,
  });
  const lengthLimit = integer({signed: true, fallback: -1, min: 0, rejectBelow: true});
  const encoding = 'application/x-www-form-urlencoded multipart/form-data text/plain';
  const control = {
    popoverTargetElement: [reference, 'popovertarget'], popoverTargetAction: keywords('toggle show hide', 'toggle'),
    disabled: boolean, name: string, formAction: actionUrl, formEnctype: keywords(encoding, '', 'application/x-www-form-urlencoded'),
    formMethod: keywords('get post dialog', '', 'get'), formNoValidate: boolean, formTarget: string,
  };
  const tableAlign = {align: string, ch: [string, 'char'], chOff: [string, 'charoff'], vAlign: string};
  // https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#autofill-processing-model: the IDL-exposed autofill value.
  const autofillCategories = new Map([['off', ['off', 1]], ['on', ['on', 1]], ['webauthn', ['credential', 5]]]);
  for (const name of ('name honorific-prefix given-name additional-name family-name honorific-suffix nickname username new-password ' +
      'current-password one-time-code organization-title organization street-address address-line1 address-line2 address-line3 ' +
      'address-level4 address-level3 address-level2 address-level1 country country-name postal-code cc-name cc-given-name ' +
      'cc-additional-name cc-family-name cc-number cc-exp cc-exp-month cc-exp-year cc-csc cc-type transaction-currency ' +
      'transaction-amount language bday bday-day bday-month bday-year sex url photo').split(' ')) autofillCategories.set(name, ['normal', 3]);
  for (const name of 'tel tel-country-code tel-national tel-area-code tel-local tel-local-prefix tel-local-suffix tel-extension email impp'.split(' ')) {
    autofillCategories.set(name, ['contact', 4]);
  }
  const autofill = {
    read(value, element) {
      const tokens = (value ?? '').toLowerCase().split(/[\t\n\f\r ]+/).filter(Boolean);
      if (!tokens.length) return '';
      let index = tokens.length - 1;
      let [category, maximum] = autofillCategories.get(tokens[index]) ?? [null, 0];
      if (!category || tokens.length > maximum) return '';
      const anchorMantle = element.localName === 'input' && (element.getAttribute('type') || '').toLowerCase() === 'hidden';
      if (category === 'off' || category === 'on') return anchorMantle ? '' : category;
      const parts = [tokens[index]];
      if (category === 'credential') {
        if (index === 0) return parts.join(' ');
        index--;
        [category, maximum] = autofillCategories.get(tokens[index]) ?? [null, 0];
        if ((category !== 'normal' && category !== 'contact') || index > maximum - 1) return '';
        parts.unshift(tokens[index]);
      }
      if (index === 0) return parts.join(' ');
      index--;
      if (category === 'contact' && ['home', 'work', 'mobile', 'fax', 'pager'].includes(tokens[index])) {
        parts.unshift(tokens[index]);
        if (index === 0) return parts.join(' ');
        index--;
      }
      if (tokens[index] === 'shipping' || tokens[index] === 'billing') {
        parts.unshift(tokens[index]);
        if (index === 0) return parts.join(' ');
        index--;
      }
      if (index !== 0 || !tokens[index].startsWith('section-')) return '';
      parts.unshift(tokens[index]);
      return parts.join(' ');
    },
  };
  const media = {
    src: url, crossOrigin: cors, preload: keywords('none metadata auto', 'metadata', 'metadata', 'auto'),
    autoplay: boolean, loop: boolean, controls: boolean, defaultMuted: [boolean, 'muted'], loading,
    controlsList: tokens(['nodownload', 'nofullscreen', 'noremoteplayback']),
    disableRemotePlayback: boolean,
  };
  const frame = {
    src: url, name: string, scrolling: string, frameBorder: string, longDesc: url,
    marginWidth: legacyString, marginHeight: legacyString,
  };
  const link = {
    coords: string, shape: string, referrerPolicy: referrer, download: string, ping: string,
    target: string, rel: string, hreflang: string, type: string,
  };
  const formsText = {
    name: string, disabled: boolean, dirName: string, required: boolean, readOnly: boolean,
    placeholder: string, minLength: lengthLimit, maxLength: lengthLimit,
  };
  const table = [
    [HTMLAnchorElement, {...link, charset: string, rev: string, name: string}],
    [HTMLAreaElement, {...link, alt: string, noHref: boolean}],
    [HTMLBRElement, {clear: string}],
    [HTMLBodyElement, {text: legacyString, link: legacyString, vLink: legacyString, aLink: legacyString,
      bgColor: legacyString, background: string}],
    [HTMLButtonElement, {...control, commandForElement: [reference, 'commandfor'], value: string, type: keywords('submit reset button', 'submit')}],
    [HTMLCanvasElement, {width: integer({fallback: 300}), height: integer({fallback: 150})}],
    [HTMLDataElement, {value: string}],
    [HTMLDetailsElement, {name: string, open: boolean}],
    [HTMLDialogElement, {open: boolean, closedBy: keywords('any closerequest none')}],
    [HTMLDirectoryElement, {compact: boolean}],
    [HTMLDivElement, {align: string}],
    [HTMLDListElement, {compact: boolean}],
    [HTMLEmbedElement, {src: url, type: string, name: string, width: string, height: string, align: string}],
    [HTMLFieldSetElement, {disabled: boolean, name: string}],
    [HTMLFontElement, {color: legacyString, face: string, size: string}],
    [HTMLFormElement, {action: actionUrl, acceptCharset: [string, 'accept-charset'], autocomplete: keywords('on off', 'on'),
      enctype: keywords(encoding, 'application/x-www-form-urlencoded'),
      encoding: [keywords(encoding, 'application/x-www-form-urlencoded'), 'enctype'],
      method: keywords('get post dialog', 'get'), noValidate: boolean, name: string}],
    [HTMLFrameElement, {...frame, noResize: boolean}],
    [HTMLFrameSetElement, {cols: string, rows: string}],
    [HTMLHeadingElement, {align: string}],
    [HTMLHRElement, {align: string, color: string, noShade: boolean, size: string, width: string}],
    [HTMLHtmlElement, {version: string}],
    [HTMLIFrameElement, {...frame, width: string, height: string, srcdoc: string, align: string,
      allowFullscreen: boolean, allow: string, referrerPolicy: referrer, loading}],
    [HTMLImageElement, {width: imageSize('width'), height: imageSize('height'), alt: string, src: url, srcset: string, sizes: string, crossOrigin: cors,
      useMap: string, isMap: boolean, referrerPolicy: referrer, loading, fetchPriority: priority,
      decoding: keywords('sync async auto', 'auto'), name: string, lowsrc: url, longDesc: url,
      align: string, border: legacyString, hspace: uint, vspace: uint}],
    [HTMLInputElement, {...control, ...formsText, autocomplete: autofill, accept: string, alt: string, align: string,
      defaultChecked: [boolean, 'checked'], defaultValue: [string, 'value'],
      max: string, min: string, multiple: boolean, pattern: string, src: url, step: string,
      size: integer({min: 1, fallback: 20, rejectBelow: true}), useMap: string,
      type: keywords('hidden text search tel url email password date month week time datetime-local number range color checkbox radio file submit image reset button', 'text')}],
    [HTMLLabelElement, {htmlFor: [string, 'for']}],
    [HTMLLegendElement, {align: string}],
    [HTMLLIElement, {type: string, value: integer({signed: true})}],
    [HTMLLinkElement, {blocking: tokens(['render']), href: url, crossOrigin: cors, rel: string, media: string, integrity: string,
      hreflang: string, type: string, charset: string, rev: string, target: string, fetchPriority: priority,
      imageSrcset: string, imageSizes: string, referrerPolicy: referrer,
      as: keywords('audio document embed fetch font image manifest object script style track video worker')}],
    [HTMLMapElement, {name: string}],
    [HTMLMarqueeElement, {behavior: string, direction: string, bgColor: string, height: string, width: string,
      hspace: uint, vspace: uint, scrollAmount: integer({fallback: 6}), scrollDelay: integer({fallback: 85}),
      trueSpeed: boolean}],
    [HTMLMediaElement, media],
    [HTMLMeterElement, {
      min: meterValue(n => n ?? 0), max: meterValue((n, el) => Math.max(el.min, n ?? 1)),
      value: meterValue((n, el) => clamp(n ?? 0, el.min, el.max)),
      low: meterValue((n, el) => clamp(n ?? el.min, el.min, el.max)),
      high: meterValue((n, el) => clamp(n ?? el.max, el.low, el.max)),
      optimum: meterValue((n, el) => clamp(n ?? (el.min / 2 + el.max / 2), el.min, el.max)),
    }],
    [HTMLMenuElement, {compact: boolean}],
    [HTMLMetaElement, {name: string, content: string, scheme: string, media: string, httpEquiv: [string, 'http-equiv']}],
    [HTMLModElement, {cite: url, dateTime: string}],
    [HTMLObjectElement, {data: url, type: string, name: string, useMap: string, width: string,
      height: string, align: string, archive: string, code: string, declare: boolean, hspace: uint,
      vspace: uint, standby: string, codeBase: url, codeType: string, border: legacyString}],
    [HTMLOListElement, {compact: boolean, reversed: boolean, start: integer({signed: true, fallback: 1}), type: string}],
    [HTMLOptGroupElement, {disabled: boolean, label: string}],
    [HTMLOptionElement, {disabled: boolean, defaultSelected: [boolean, 'selected']}],
    [HTMLOutputElement, {name: string, htmlFor: [tokens(), 'for']}],
    [HTMLParagraphElement, {align: string}],
    [HTMLParamElement, {name: string, value: string, type: string, valueType: string}],
    [HTMLPreElement, {width: integer({signed: true})}],
    [HTMLProgressElement, {max: positiveDouble, value: meterValue((n, el) => clamp(n ?? 0, 0, el.max))}],
    [HTMLQuoteElement, {cite: url}],
    [HTMLScriptElement, {blocking: tokens(['render']), src: url, type: string, noModule: boolean, charset: string, defer: boolean,
      crossOrigin: cors, referrerPolicy: referrer, integrity: string, fetchPriority: priority,
      event: string, htmlFor: [string, 'for']}],
    [HTMLSelectElement, {autocomplete: autofill, disabled: boolean, multiple: boolean, name: string, required: boolean, size: uint}],
    [HTMLSourceElement, {src: url, type: string, srcset: string, sizes: string, media: string, width: uint, height: uint}],
    [HTMLStyleElement, {blocking: tokens(['render']), media: string, type: string}],
    [HTMLTableCaptionElement, {align: string}],
    [HTMLTableCellElement, {...tableAlign, abbr: string, axis: string, width: string, height: string,
      headers: string, scope: keywords('row col rowgroup colgroup'), noWrap: boolean, bgColor: legacyString}],
    [HTMLTableColElement, {...tableAlign, width: string, span: integer({min: 1, max: 1000, fallback: 1, clamp: true})}],
    [HTMLTableElement, {align: string, border: string, frame: string, rules: string, summary: string,
      width: string, bgColor: legacyString, cellPadding: legacyString, cellSpacing: legacyString}],
    [HTMLTableRowElement, {...tableAlign, bgColor: legacyString}],
    [HTMLTableSectionElement, tableAlign],
    [HTMLTextAreaElement, {...formsText, autocomplete: autofill, cols: integer({min: 1, fallback: 20}),
      rows: integer({min: 1, fallback: 2}), wrap: string}],
    [HTMLTimeElement, {dateTime: string}],
    [HTMLTrackElement, {kind: keywords('subtitles captions descriptions chapters metadata', 'subtitles', 'metadata'),
      src: url, srclang: string, label: string, default: boolean}],
    [HTMLUListElement, {compact: boolean, type: string}],
    [HTMLVideoElement, {poster: url, width: uint, height: uint, playsInline: boolean, disablePictureInPicture: boolean}],
  ];
  const getAttribute = Element.prototype.getAttribute;
  for (const [iface, members] of table) {
    const {setAttribute, removeAttribute} = iface.prototype;
    for (const [member, definition] of Object.entries(members)) {
      const [type, attr] = Array.isArray(definition) ? definition : [definition, member.toLowerCase()];
      const get = type.get || function () {
        if (!_implementsInterface(this, iface)) throw new TypeError('Illegal invocation');
        return type.read(getAttribute.call(this, attr), this, attr);
      };
      const set = function (value) {
        if (!_implementsInterface(this, iface)) throw new TypeError('Illegal invocation');
        if (type.assign) return type.assign(this, attr, value);
        const encoded = type.write ? type.write(value) : `${value}`;
        if (encoded === null) removeAttribute.call(this, attr);
        else if (encoded !== undefined) setAttribute.call(this, attr, encoded);
      };
      Object.defineProperty(get, 'name', {value: 'get ' + member, configurable: true});
      Object.defineProperty(set, 'name', {value: 'set ' + member, configurable: true});
      Object.defineProperty(iface.prototype, member, {
        get: _markNative(get), set: _markNative(set), configurable: true, enumerable: true,
      });
    }
  }
})();
