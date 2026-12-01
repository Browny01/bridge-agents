// Injected into pages by Bridge Native's browser driver. Defines window.__bn once per document.
// Refs ("e12") are stable for an element's lifetime and never reused within a tab: the driver
// passes the next free number when it installs this script on a new document.
(start) => {
  if (window.__bn) return window.__bn;
  const refs = new Map(); // ref -> WeakRef(element)
  const ids = new WeakMap(); // element -> ref
  let seq = start || 0;
  const clean = (s, n = 80) => {
    const t = String(s || '')
      .replace(/\s+/g, ' ')
      .trim();
    return t.length > n ? t.slice(0, n - 1) + '…' : t;
  };
  const INPUT_ROLE = {
    checkbox: 'checkbox',
    radio: 'radio',
    button: 'button',
    submit: 'button',
    reset: 'button',
    image: 'button',
    range: 'slider',
    file: 'file',
    color: 'button',
    hidden: null,
  };
  const TAG_ROLE = {
    A: 'link',
    BUTTON: 'button',
    SELECT: 'combobox',
    TEXTAREA: 'textbox',
    SUMMARY: 'button',
    OPTION: 'option',
    DIALOG: 'dialog',
    IMG: 'img',
    H1: 'heading',
    H2: 'heading',
    H3: 'heading',
    H4: 'heading',
    H5: 'heading',
    H6: 'heading',
  };
  const ACTIONABLE_ROLES = new Set([
    'button',
    'link',
    'checkbox',
    'radio',
    'textbox',
    'combobox',
    'searchbox',
    'slider',
    'switch',
    'tab',
    'menuitem',
    'menuitemcheckbox',
    'menuitemradio',
    'option',
    'spinbutton',
    'treeitem',
    'file',
    'listbox',
  ]);
  const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'META', 'LINK']);
  const TEXT_BLOCKS = new Set([
    'P',
    'LI',
    'TD',
    'TH',
    'DD',
    'DT',
    'BLOCKQUOTE',
    'PRE',
    'FIGCAPTION',
    'CAPTION',
    'LABEL',
    'LEGEND',
    'SPAN',
    'DIV',
    'SMALL',
    'STRONG',
    'EM',
    'B',
    'CODE',
    'TIME',
    'ADDRESS',
  ]);
  const role = (el) => {
    const explicit = (el.getAttribute('role') || '').split(' ')[0];
    if (explicit && explicit !== 'presentation' && explicit !== 'none') return explicit;
    if (el.tagName === 'INPUT') {
      const t = (el.getAttribute('type') || 'text').toLowerCase();
      return t in INPUT_ROLE ? INPUT_ROLE[t] : 'textbox';
    }
    if (el.tagName === 'A') return el.hasAttribute('href') ? 'link' : null;
    if (el.isContentEditable && el.getAttribute('contenteditable') !== null) return 'textbox';
    return TAG_ROLE[el.tagName] || null;
  };
  const byIds = (el, attr) =>
    (el.getAttribute(attr) || '')
      .split(/\s+/)
      .map((id) => el.ownerDocument.getElementById(id))
      .filter(Boolean)
      .map((n) => n.innerText || n.textContent)
      .join(' ');
  const name = (el) => {
    const r = role(el);
    let n = byIds(el, 'aria-labelledby') || el.getAttribute('aria-label') || '';
    if (!n && el.labels && el.labels.length)
      n = Array.from(el.labels)
        .map((l) => l.innerText)
        .join(' ');
    if (!n && el.tagName === 'IMG') n = el.getAttribute('alt') || '';
    if (!n && el.tagName === 'INPUT' && ['button', 'submit', 'reset'].includes(el.type))
      n = el.value;
    if (
      !n &&
      [
        'button',
        'link',
        'tab',
        'menuitem',
        'option',
        'heading',
        'checkbox',
        'radio',
        'switch',
        'treeitem',
      ].includes(r)
    )
      n = el.innerText || el.textContent || '';
    if (!n) n = el.getAttribute('title') || el.getAttribute('placeholder') || '';
    if (!n && r === 'link') n = el.querySelector('img[alt]')?.getAttribute('alt') || '';
    return clean(n);
  };
  const shown = (el) => {
    if (
      el.checkVisibility &&
      !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })
    )
      return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const actionable = (el) => {
    const r = role(el);
    if (r && ACTIONABLE_ROLES.has(r)) return true;
    if (
      el.hasAttribute('onclick') ||
      (el.tabIndex >= 0 && el.hasAttribute('tabindex') && el.tagName !== 'DIV')
    )
      return !!r || el.hasAttribute('onclick');
    return false;
  };
  const refOf = (el) => {
    let id = ids.get(el);
    if (!id) {
      id = 'e' + ++seq;
      ids.set(el, id);
      refs.set(id, new WeakRef(el));
    }
    return id;
  };
  const elOf = (ref) => {
    const el = refs.get(ref)?.deref();
    return el && el.isConnected ? el : null;
  };
  const state = (el, r) => {
    const s = [];
    if (r === 'checkbox' || r === 'radio' || r === 'switch') {
      const c = el.checked ?? el.getAttribute('aria-checked') === 'true';
      s.push(c ? 'checked' : 'unchecked');
    }
    if (r === 'textbox' || r === 'searchbox' || r === 'spinbutton' || r === 'slider') {
      const v = el.isContentEditable ? el.innerText : el.value;
      if (v) s.push(el.type === 'password' ? '= •••' : '= ' + JSON.stringify(clean(v, 60)));
    }
    if (el.tagName === 'SELECT') {
      const o = el.selectedOptions && el.selectedOptions[0];
      if (o) s.push('= ' + JSON.stringify(clean(o.textContent, 40)));
      s.push(`(${el.options.length} options)`);
    }
    if (r === 'file' && el.files && el.files.length) s.push(`= ${el.files.length} file(s)`);
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') s.push('disabled');
    const exp = el.getAttribute('aria-expanded');
    if (exp) s.push(exp === 'true' ? 'expanded' : 'collapsed');
    if (el.getAttribute('aria-selected') === 'true' || el.getAttribute('aria-current') === 'page')
      s.push('selected');
    if (el.required) s.push('required');
    if (el.getAttribute('aria-invalid') === 'true' || (el.validity && el.matches(':user-invalid')))
      s.push('invalid');
    // Focus matters for typing; on buttons and links it is just noise in diffs.
    if (
      el.ownerDocument.activeElement === el &&
      ['textbox', 'searchbox', 'combobox', 'spinbutton'].includes(r)
    )
      s.push('focused');
    return s.length ? ' ' + s.join(' ') : '';
  };
  const signature = (el) =>
    el.tagName +
    '.' +
    (el.className && typeof el.className === 'string' ? el.className.split(' ')[0] : '');

  function snapshot(opts) {
    const max = (opts && opts.max) || 400;
    const lines = [];
    let omitted = 0;
    const push = (depth, line) => {
      if (lines.length >= max) {
        omitted++;
        return;
      }
      lines.push('  '.repeat(Math.min(depth, 6)) + line);
    };
    const walk = (node, depth, insideAction) => {
      let similar = 0;
      let lastSig = '';
      for (const el of node.children || []) {
        if (SKIP.has(el.tagName) || el.getAttribute('aria-hidden') === 'true') continue;
        if (!shown(el) && el.tagName !== 'DETAILS' && getComputedStyle(el).display !== 'contents')
          continue;
        // Long runs of look-alike siblings (search results, products): show the first 12.
        const sig = signature(el);
        similar = sig === lastSig ? similar + 1 : 0;
        lastSig = sig;
        if (similar === 12 && !(opts && opts.full)) {
          const rest = Array.from(node.children)
            .slice(Array.from(node.children).indexOf(el))
            .filter((s) => signature(s) === sig).length;
          push(
            depth,
            `… ${rest} more similar items (browser.snapshot({full: true}) or browser.find(text))`,
          );
        }
        if (similar >= 12 && !(opts && opts.full)) continue;
        const r = role(el);
        if (el.tagName === 'IFRAME') {
          let doc = null;
          try {
            doc = el.contentDocument;
          } catch (e) {}
          if (doc && doc.body) {
            push(depth, `frame "${clean(el.title || el.name || el.src, 50)}"`);
            walk(doc.body, depth + 1, false);
          } else push(depth, `frame "${clean(el.title || el.src, 50)}" (cross-origin)`);
          continue;
        }
        if (el.tagName === 'TABLE' && !insideAction) {
          const rows = Array.from(el.rows || []);
          const cap = el.caption ? clean(el.caption.innerText, 50) : '';
          push(
            depth,
            `table${cap ? ` "${cap}"` : ''} (${rows.length} rows; browser.extract("table") for all)`,
          );
          rows.slice(0, 6).forEach((row) => {
            const cells = Array.from(row.cells).map((c) => clean(c.innerText, 30));
            push(depth + 1, '| ' + cells.join(' | ') + ' |');
            row
              .querySelectorAll('a[href],button,input,select,textarea,[role=button]')
              .forEach((a) => {
                if (shown(a))
                  push(
                    depth + 2,
                    `[${refOf(a)}] ${role(a) || a.tagName.toLowerCase()} "${name(a)}"${state(a, role(a))}`,
                  );
              });
          });
          if (rows.length > 6) push(depth + 1, `… ${rows.length - 6} more rows`);
          continue;
        }
        if (r === 'heading') {
          const level = Number(el.tagName[1]) || Number(el.getAttribute('aria-level')) || 2;
          push(depth, '#'.repeat(level) + ' ' + clean(el.innerText, 100));
          continue;
        }
        if (actionable(el) && !insideAction) {
          push(depth, `[${refOf(el)}] ${r || 'clickable'} "${name(el)}"${state(el, r)}`);
          if (
            el.tagName === 'SELECT' ||
            r === 'combobox' ||
            r === 'listbox' ||
            r === 'link' ||
            r === 'button'
          ) {
            // Buttons and links that wrap other controls still expose them.
            if (el.querySelector('input,select,textarea,button,a[href]'))
              walk(el, depth + 1, false);
            continue;
          }
          if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT') continue;
          walk(el, depth + 1, true);
          continue;
        }
        if (r === 'dialog' || el.getAttribute('aria-modal') === 'true') {
          push(depth, `dialog "${name(el)}"`);
          walk(el, depth + 1, insideAction);
          continue;
        }
        if (r === 'img' && !insideAction) {
          const n = name(el);
          if (n) push(depth, `img "${n}"`);
          continue;
        }
        const onlyText = Array.from(el.childNodes).every(
          (c) =>
            c.nodeType === 3 ||
            (c.nodeType === 1 &&
              !c.querySelector?.(
                'a,button,input,select,textarea,[role],h1,h2,h3,h4,h5,h6,table,img',
              ) &&
              !actionable(c) &&
              [
                'B',
                'I',
                'EM',
                'STRONG',
                'SPAN',
                'SMALL',
                'CODE',
                'BR',
                'SUB',
                'SUP',
                'ABBR',
                'TIME',
                'MARK',
                'S',
                'U',
              ].includes(c.tagName)),
        );
        if (onlyText && !insideAction) {
          const t = clean(el.innerText, 160);
          if (t && (TEXT_BLOCKS.has(el.tagName) || el.children.length === 0))
            push(depth, 'text: ' + t);
          continue;
        }
        // Text that sits next to controls ("Product 1 [Add to cart]") gives them context.
        if (!insideAction) {
          const own = Array.from(el.childNodes)
            .filter((c) => c.nodeType === 3)
            .map((c) => c.textContent)
            .join(' ');
          const t = clean(own, 120);
          if (t.length > 1) push(depth, 'text: ' + t);
        }
        if (el.shadowRoot) walk(el.shadowRoot, depth, insideAction);
        walk(el, depth, insideAction);
      }
    };
    walk(document.body || document.documentElement, 0, false);
    if (omitted) lines.push(`… ${omitted} more lines (browser.snapshot({full: true}))`);
    const dialog = document.querySelector('dialog[open], [aria-modal="true"]');
    return {
      url: location.href,
      title: document.title,
      lines,
      seq,
      scroll: {
        y: Math.round(scrollY),
        height: document.documentElement.scrollHeight,
        viewport: innerHeight,
      },
      dialog: !!dialog,
    };
  }

  // Where to click an element, after scrolling it into view; and whether it can take input.
  function box(ref) {
    const el = elOf(ref);
    if (!el) return { stale: true };
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    const r = el.getBoundingClientRect();
    let x = r.left + r.width / 2;
    let y = r.top + r.height / 2;
    // Same-origin iframes: add the frames' offsets.
    let win = el.ownerDocument.defaultView;
    while (win && win.frameElement) {
      const fr = win.frameElement.getBoundingClientRect();
      x += fr.left;
      y += fr.top;
      win = win.parent;
    }
    const hit = el.ownerDocument.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    const covered =
      !!hit &&
      hit !== el &&
      !el.contains(hit) &&
      !hit.contains(el) &&
      !(el.labels && Array.from(el.labels).some((l) => l.contains(hit)));
    return {
      x,
      y,
      w: r.width,
      h: r.height,
      visible: shown(el),
      enabled: !(el.disabled || el.getAttribute('aria-disabled') === 'true'),
      covered,
      cover: covered ? clean(hit.innerText || hit.tagName, 40) : '',
      editable: el.isContentEditable || ['INPUT', 'TEXTAREA'].includes(el.tagName),
      tag: el.tagName,
      type: (el.type || '').toLowerCase(),
    };
  }

  const cssPath = (el) => {
    const parts = [];
    while (el && el.nodeType === 1 && el !== el.ownerDocument.body) {
      if (el.id) {
        parts.unshift('#' + CSS.escape(el.id));
        break;
      }
      let i = 1;
      let s = el;
      while ((s = s.previousElementSibling)) if (s.tagName === el.tagName) i++;
      parts.unshift(el.tagName.toLowerCase() + ':nth-of-type(' + i + ')');
      el = el.parentElement;
    }
    return parts.join(' > ');
  };
  function describe(ref) {
    const el = elOf(ref);
    if (!el) return null;
    return {
      role: role(el),
      name: name(el),
      tag: el.tagName.toLowerCase(),
      id: el.id || null,
      attr: el.getAttribute('name'),
      placeholder: el.getAttribute('placeholder'),
      type: el.getAttribute('type'),
      path: cssPath(el),
    };
  }
  // Re-finds an element from a description (after re-renders, or in a replay): role + name first.
  function find(d) {
    if (!d) return null;
    const all = Array.from(document.querySelectorAll('*')).filter((e) => actionable(e) && shown(e));
    let hits = all.filter((e) => role(e) === d.role && name(e) === d.name);
    if (hits.length > 1 && d.attr) hits = hits.filter((e) => e.getAttribute('name') === d.attr);
    if (hits.length !== 1 && d.id) {
      const e = document.getElementById(d.id);
      if (e) hits = [e];
    }
    if (hits.length !== 1 && d.path) {
      const e = document.querySelector(d.path);
      if (e && role(e) === d.role) hits = [e];
    }
    if (hits.length === 0 && d.placeholder)
      hits = all.filter((e) => e.getAttribute('placeholder') === d.placeholder);
    return hits.length ? refOf(hits[0]) : null;
  }
  function findText(text) {
    const t = clean(text, 200).toLowerCase();
    const all = Array.from(document.querySelectorAll('*')).filter((e) => actionable(e) && shown(e));
    // Names first, then what people also go by: placeholder, title, a button's value.
    const words = (e) =>
      [
        name(e),
        e.getAttribute('placeholder'),
        e.getAttribute('title'),
        e.tagName === 'INPUT' ? e.value : '',
      ]
        .filter(Boolean)
        .map((w) => clean(w, 200).toLowerCase());
    const hit =
      all.find((e) => name(e).toLowerCase() === t) ||
      all.find((e) => words(e).includes(t)) ||
      all.find((e) => words(e).some((w) => w.includes(t)));
    return hit ? { ref: refOf(hit), role: role(hit), name: name(hit) } : null;
  }
  // Resolves when the DOM has been quiet for `ms`, or after `cap`.
  function quiet(ms, cap) {
    return new Promise((resolve) => {
      let timer;
      const done = () => {
        obs.disconnect();
        resolve(true);
      };
      const obs = new MutationObserver(() => {
        clearTimeout(timer);
        timer = setTimeout(done, ms);
      });
      obs.observe(document, {
        subtree: true,
        childList: true,
        attributes: true,
        characterData: true,
      });
      timer = setTimeout(done, ms);
      setTimeout(done, cap);
    });
  }
  function prepareType(ref, clear) {
    const el = elOf(ref);
    if (!el) return { stale: true };
    el.focus();
    if (clear) {
      if (el.isContentEditable) {
        const range = document.createRange();
        range.selectNodeContents(el);
        const sel = getSelection();
        sel.removeAllRanges();
        sel.addRange(range);
      } else if (typeof el.select === 'function') {
        el.select();
      }
    }
    return {
      ok: true,
      focused: document.activeElement === el || el.contains(document.activeElement),
    };
  }
  function select(ref, wanted) {
    const el = elOf(ref);
    if (!el) return { stale: true };
    if (el.tagName !== 'SELECT')
      return { error: 'not a dropdown; click it and pick the option instead' };
    const want = (Array.isArray(wanted) ? wanted : [wanted]).map(String);
    const match = (o) =>
      want.some((w) => o.value === w || clean(o.textContent).toLowerCase() === w.toLowerCase());
    const hits = Array.from(el.options).filter(match);
    if (!hits.length)
      return {
        error:
          'no option ' +
          JSON.stringify(wanted) +
          '; options: ' +
          Array.from(el.options)
            .slice(0, 15)
            .map((o) => clean(o.textContent, 30))
            .join(', '),
      };
    if (el.multiple) for (const o of el.options) o.selected = match(o);
    else el.value = hits[0].value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return { ok: true };
  }
  function text(ref) {
    const el = ref ? elOf(ref) : document.body;
    if (!el) return null;
    return (el.innerText || '')
      .replace(/[ \t]+/g, ' ')
      .replace(/\n{3,}/g, '\n\n')
      .trim();
  }
  function tables() {
    return Array.from(document.querySelectorAll('table'))
      .filter(shown)
      .map((t) => {
        const rows = Array.from(t.rows).map((r) =>
          Array.from(r.cells).map((c) => clean(c.innerText, 500)),
        );
        const head = t.tHead
          ? rows.shift()
          : rows.length && Array.from(t.rows[0].cells).every((c) => c.tagName === 'TH')
            ? rows.shift()
            : null;
        return {
          caption: t.caption ? clean(t.caption.innerText) : null,
          headers: head,
          rows: head
            ? rows.map((r) => Object.fromEntries(r.map((v, i) => [head[i] || 'col' + (i + 1), v])))
            : rows,
        };
      });
  }
  function query(selector, fields) {
    return Array.from(document.querySelectorAll(selector))
      .slice(0, 1000)
      .map((el) => {
        if (!fields) return clean(el.innerText, 1000);
        const o = {};
        for (const [k, spec] of Object.entries(fields)) {
          const [sel, attr] = String(spec).split('@');
          const t = sel ? el.querySelector(sel) : el;
          o[k] = !t
            ? null
            : attr
              ? t.getAttribute(attr) &&
                (attr === 'href' || attr === 'src' ? t[attr] : t.getAttribute(attr))
              : clean(t.innerText, 1000);
        }
        return o;
      });
  }
  function links() {
    return Array.from(document.querySelectorAll('a[href]'))
      .filter(shown)
      .slice(0, 500)
      .map((a) => ({ text: name(a), href: a.href }));
  }
  function el(ref) {
    return elOf(ref);
  }
  window.__bn = {
    snapshot,
    box,
    describe,
    find,
    findText,
    quiet,
    prepareType,
    select,
    text,
    tables,
    query,
    links,
    el,
    refOf,
  };
  return window.__bn;
};
