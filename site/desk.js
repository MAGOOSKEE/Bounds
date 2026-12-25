// The small desktop on the home page. It works like Bounds does: drag across an empty part, choose what to make, drag
// icons in. Without a mouse, or without this script, the recording stays in its place.
(() => {
  const desk = document.getElementById('desk');
  if (!desk || !matchMedia('(hover: hover) and (pointer: fine)').matches || innerWidth < 820) return;

  const PIC = {
    folder: '<path d="M4 10a3 3 0 0 1 3-3h9l4 4h17a3 3 0 0 1 3 3v3H4Z" fill="#d99a26"/><path d="M4 16h36v18a3 3 0 0 1-3 3H7a3 3 0 0 1-3-3Z" fill="#f6c453"/>',
    picture: '<rect x="4" y="7" width="36" height="30" rx="3" fill="#fff"/><path d="M7 10h30v24H7Z" fill="#8cc4ee"/><circle cx="29" cy="17" r="3" fill="#ffe48a"/><path d="M7 34V28l8-9 8 9 5-5 9 9v2Z" fill="#3f8f63"/>',
    text: '<path d="M9 4h19l8 8v28H9Z" fill="#fff"/><path d="M28 4v8h8Z" fill="#c3c9d3"/><path d="M14 18h17M14 23h17M14 28h17M14 33h10" stroke="#8a93a3" stroke-width="2"/>',
    sheet: '<path d="M9 4h19l8 8v28H9Z" fill="#fff"/><path d="M28 4v8h8Z" fill="#b8d8c4"/><path d="M14 18h17v16H14ZM14 23.500h17M14 28.500h17M20 18v16" stroke="#2f8f57" stroke-width="2" fill="none"/>',
    song: '<path d="M9 4h19l8 8v28H9Z" fill="#fff"/><path d="M28 4v8h8Z" fill="#d9c3ee"/><path d="M19 32V19l9-2v12" stroke="#8a53c0" stroke-width="2.500" fill="none"/><circle cx="16.500" cy="32" r="3" fill="#8a53c0"/><circle cx="25.500" cy="29" r="3" fill="#8a53c0"/>',
    bin: '<path d="M9 13h26l-3 27H12Z" fill="#dfe6ee" opacity=".92"/><path d="M7 9h30v4H7Z" fill="#f5f8fb"/><path d="M17 18l1 17M27 18l-1 17M22 18v17" stroke="#97a6b8" stroke-width="2"/>',
  };
  const LOOKS = [
    ['Dark', '#25282eee', '#30343bee', '#f2f2f0'], ['Light', '#f4f5f7ea', '#ffffffee', '#1c1d20'], ['Night Sky', '#141b38ee', '#1f2a55ee', '#e8ecff'],
    ['Forest', '#1c2b22ee', '#29402fee', '#e9f4ea'], ['Plum', '#321d33ee', '#482a49ee', '#f8e9f6'],
  ];
  const CW = 80, CH = 84, TITLE = 30, PAD = 8;
  const make = (cls, html) => { const e = document.createElement('div'); e.className = cls; e.innerHTML = html || ''; return e; };
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const bounds = [];
  let top = 10, menu = null;

  desk.classList.add('live');
  document.getElementById('under').hidden = false;
  desk.setAttribute('role', 'group');
  desk.setAttribute('aria-label', 'A small desktop to try Bounds on with the mouse. The recordings below show the same.');
  const height = () => desk.clientHeight - 40;

  // ---- icons ----
  const icon = (name, kind) => {
    const e = make('it', '<svg viewBox="0 0 44 44" aria-hidden="true">' + PIC[kind] + '</svg><span></span>');
    e.lastChild.textContent = name;
    e.home = null;
    return e;
  };
  const put = (e, x, y) => { e.style.left = x + 'px'; e.style.top = y + 'px'; };

  // ---- bounds ----
  const columns = b => Math.max(1, Math.floor((b.w - 2 * PAD) / CW));
  function arrange(b) {
    b.el.style.cssText += ';left:' + b.x + 'px;top:' + b.y + 'px;width:' + b.w + 'px;height:' + (b.rolled && !b.peek ? TITLE : b.h) + 'px';
    b.el.classList.toggle('rolled', b.rolled);
    const n = columns(b);
    b.items.forEach((e, i) => put(e, PAD + (i % n) * CW, PAD + Math.floor(i / n) * CH));
    b.empty.hidden = b.items.length > 0 || b.kind !== 'bound';
  }
  function look(b, l) {
    b.el.style.setProperty('--b', l[1]);
    b.el.style.setProperty('--t', l[2]);
    b.el.style.setProperty('--w', l[3]);
  }
  function add(x, y, w, h, title, kind) {
    const el = make('bd', '<div class="bd-t"><button class="bd-m" type="button" aria-label="Menu of this bound">&#8801;</button><b></b><button class="bd-x" type="button" aria-label="Remove this bound">&times;</button></div><div class="bd-b"><i>Drag icons here</i></div><div class="bd-r"></div>');
    const b = { el, x, y, w, h, kind, rolled: false, peek: false, items: [], name: el.querySelector('b'), body: el.querySelector('.bd-b'), empty: el.querySelector('i') };
    b.name.textContent = title;
    if (kind === 'link') b.name.insertAdjacentHTML('beforebegin', '<svg class="bd-f" viewBox="0 0 24 24" aria-hidden="true"><path d="M3 18.500V6a1.500 1.500 0 0 1 1.500-1.500h4.700L11.500 7h8A1.500 1.500 0 0 1 21 8.500v10a1.500 1.500 0 0 1-1.500 1.500h-15A1.500 1.500 0 0 1 3 18.500Z"/></svg>');
    el.bound = b;
    look(b, LOOKS[0]);
    bounds.push(b);
    desk.append(el);
    el.style.zIndex = ++top;
    el.addEventListener('pointerenter', () => { if (b.rolled) { b.peek = true; arrange(b); } });
    el.addEventListener('pointerleave', () => { if (b.peek) { b.peek = false; arrange(b); } });
    b.el.querySelector('.bd-x').onclick = () => remove(b);
    b.el.querySelector('.bd-m').onclick = () => choices(b);
    arrange(b);
    return b;
  }
  function take(e) {
    if (e.home) { e.home.items.splice(e.home.items.indexOf(e), 1); arrange(e.home); e.home = null; }
  }
  function drop(e, b, at) {
    e.home = b;
    b.items.splice(at === undefined ? b.items.length : at, 0, e);
    b.body.append(e);
    arrange(b);
  }
  function remove(b) {
    // Its icons go back to the desktop.
    for (const e of b.kind === 'bound' ? [...b.items] : []) { take(e); const at = free(); desk.append(e); put(e, ...at); }
    b.el.remove();
    bounds.splice(bounds.indexOf(b), 1);
  }
  // The first empty place on the desktop, column by column.
  function free() {
    const loose = [...desk.children].filter(e => e.classList.contains('it'));
    for (let x = 10; x < desk.clientWidth - CW; x += CW)
      for (let y = 10; y + CH < height(); y += CH) {
        if (loose.some(e => Math.abs(e.offsetLeft - x) < CW * 0.7 && Math.abs(e.offsetTop - y) < CH * 0.7)) continue;
        if (bounds.some(b => x + CW > b.x && x < b.x + b.w && y + CH > b.y && y < b.y + b.h)) continue;
        return [x, y];
      }
    return [10, 10];
  }
  function rename(b) {
    b.name.contentEditable = 'plaintext-only';
    b.name.focus();
    getSelection().selectAllChildren(b.name);
    const was = b.name.textContent;
    b.name.onblur = () => { b.name.contentEditable = false; b.name.textContent = b.name.textContent.trim().slice(0, 40) || was; getSelection().removeAllRanges(); };
    b.name.onkeydown = e => { e.stopPropagation(); if (e.key === 'Enter' || e.key === 'Escape') { e.preventDefault(); if (e.key === 'Escape') b.name.textContent = was; b.name.blur(); } };
  }

  // ---- menus ----
  function close() { if (menu) { menu.remove(); menu.over && menu.over.remove(); menu = null; } }
  function open(x, y, lines) {
    close();
    menu = make('mn');
    for (const [words, act, colour] of lines) {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = words;
      if (colour) { b.className = 'sw'; b.style.setProperty('--c', colour); }
      b.onclick = () => { close(); act(); };
      menu.append(b);
    }
    desk.append(menu);
    put(menu, clamp(x, 4, desk.clientWidth - menu.offsetWidth - 4), clamp(y, 4, height() - menu.offsetHeight - 4));
  }
  function choices(b) {
    open(b.x + 4, b.y + TITLE + 2, [
      ['Rename', () => rename(b)], [b.rolled ? 'Unroll' : 'Roll Up', () => { b.rolled = !b.rolled; b.peek = false; arrange(b); }],
      ...LOOKS.map(l => [l[0], () => look(b, l), l[2].slice(0, 7)]),
    ]);
  }
  function creating(r) {
    const box = make('sel');
    box.style.cssText = 'left:' + r.x + 'px;top:' + r.y + 'px;width:' + r.w + 'px;height:' + r.h + 'px';
    desk.append(box);
    const w = Math.max(CW + 2 * PAD, Math.round((r.w - 2 * PAD) / CW) * CW + 2 * PAD), h = Math.max(CH, Math.round((r.h - TITLE - 2 * PAD) / CH) * CH) + TITLE + 2 * PAD;
    const fit = [clamp(r.x, 0, desk.clientWidth - w), clamp(r.y, 0, height() - h), w, h];
    open(r.x + r.w + 4, r.y + r.h - 60, [
      ['Create Bound Here', () => rename(add(...fit, 'New Bound', 'bound'))],
      ['Create Folder Link Here', () => {
        const b = add(...fit, 'Holiday', 'link');
        for (const [n, k] of [['Beach', 'picture'], ['Boat trip', 'picture'], ['Tickets', 'text'], ['Costs', 'sheet'], ['Day 2', 'folder'], ['Songs', 'folder']]) {
          const e = icon(n, k); e.classList.add('fixed'); drop(e, b);
        }
      }],
      ['Create Widget Here', () => {
        const b = add(...fit, 'Clock', 'widget');
        const c = make('ck', '<b></b><span></span>');
        b.body.append(c);
        const tick = () => { const d = new Date(); c.firstChild.textContent = d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }); c.lastChild.textContent = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' }); if (b.el.isConnected) setTimeout(tick, 60000 - Date.now() % 60000 + 50); };
        tick();
      }],
    ]);
    menu.over = box;
  }

  // ---- the mouse ----
  const spot = e => { const r = desk.getBoundingClientRect(); return [e.clientX - r.left - desk.clientLeft, e.clientY - r.top - desk.clientTop]; };
  const under = (x, y, kind) => bounds.filter(b => (!kind || b.kind === kind) && x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.el.offsetHeight).sort((a, b) => b.el.style.zIndex - a.el.style.zIndex)[0];
  desk.addEventListener('dragstart', e => e.preventDefault());
  desk.addEventListener('pointerdown', e => {
    if (e.button || e.target.closest('.mn, button, .bar, .again')) return;
    if (e.target.isContentEditable) return;
    close();
    if (document.activeElement && desk.contains(document.activeElement)) document.activeElement.blur();
    e.preventDefault();
    const [x0, y0] = spot(e), it = e.target.closest('.it'), el = e.target.closest('.bd'), b = el && el.bound;
    if (b) el.style.zIndex = ++top;
    let move = () => {}, up = () => {}, moved = false;
    if (it && !it.classList.contains('fixed')) {
      const r = it.getBoundingClientRect(), dx = e.clientX - r.left, dy = e.clientY - r.top;
      move = (x, y) => {
        if (it.parentNode !== desk) { take(it); desk.append(it); }
        it.classList.add('up');
        put(it, x - dx, y - dy);
        const over = under(x, y, 'bound');
        bounds.forEach(b => b.el.classList.toggle('over', b === over));
      };
      up = (x, y) => {
        it.classList.remove('up');
        const over = under(x, y, 'bound');
        bounds.forEach(b => b.el.classList.remove('over'));
        if (over) drop(it, over, Math.floor((y - over.y - TITLE - PAD) / CH) * columns(over) + Math.floor((x - over.x - PAD) / CW));
        else put(it, clamp(x - dx, 0, desk.clientWidth - CW), clamp(y - dy, 0, height() - CH));
      };
    } else if (e.target.closest('.bd-r')) {
      const { w, h } = b, tip = make('tip');
      move = (x, y) => {
        b.w = clamp(Math.round((w + x - x0 - 2 * PAD) / CW) * CW, CW, Math.floor((desk.clientWidth - b.x - 2 * PAD) / CW) * CW) + 2 * PAD;
        b.h = clamp(Math.round((h + y - y0 - TITLE - 2 * PAD) / CH) * CH, CH, Math.floor((height() - b.y - TITLE - 2 * PAD) / CH) * CH) + TITLE + 2 * PAD;
        arrange(b);
        tip.textContent = columns(b) + ' \u00d7 ' + Math.round((b.h - TITLE - 2 * PAD) / CH);
        desk.append(tip);
        put(tip, x + 14, y + 14);
      };
      up = () => tip.remove();
    } else if (b) {
      if (!e.target.closest('.bd-t') && b.kind !== 'widget') return;
      const { x: bx, y: by } = b, name = e.target === b.name;
      el.classList.add('held');
      move = (x, y) => {
        // Snap to the edges and to the other bounds, like the real ones.
        const near = (v, list) => list.find(t => Math.abs(t - v) < 9) ?? v, others = bounds.filter(o => o !== b);
        b.x = clamp(near(bx + x - x0, [10, desk.clientWidth - b.w - 10, ...others.flatMap(o => [o.x, o.x + o.w + 10, o.x - b.w - 10])]), 0, desk.clientWidth - b.w);
        b.y = clamp(near(by + y - y0, [10, height() - b.h - 10, ...others.flatMap(o => [o.y, o.y + o.h + 10, o.y - b.h - 10])]), 0, height() - TITLE);
        arrange(b);
      };
      up = () => { el.classList.remove('held'); if (!moved && name) b.wait = setTimeout(() => rename(b), 260); };
    } else {
      const box = make('sel');
      let r = null;
      move = (x, y) => {
        x = clamp(x, 0, desk.clientWidth); y = clamp(y, 0, height());
        r = { x: Math.min(x, x0), y: Math.min(y, y0), w: Math.abs(x - x0), h: Math.abs(y - y0) };
        if (!box.parentNode) desk.append(box);
        box.style.cssText = 'left:' + r.x + 'px;top:' + r.y + 'px;width:' + r.w + 'px;height:' + r.h + 'px';
      };
      up = () => { box.remove(); if (r && r.w > 60 && r.h > 50) { hint.remove(); creating(r); } };
    }
    const on = e => { const [x, y] = spot(e); if (moved || Math.hypot(x - x0, y - y0) > 4) { moved = true; move(x, y); } };
    const off = e => {
      removeEventListener('pointermove', on); removeEventListener('pointerup', off); removeEventListener('pointercancel', off);
      const [x, y] = spot(e);
      if (moved || !it) up(x, y);
    };
    addEventListener('pointermove', on); addEventListener('pointerup', off); addEventListener('pointercancel', off);
  });
  desk.addEventListener('dblclick', e => {
    const el = e.target.closest('.bd');
    if (e.target.closest('.it, .mn, button, .bar') || e.target.isContentEditable) return;
    if (!el) return desk.classList.toggle('clear');
    if (!e.target.closest('.bd-t')) return;
    clearTimeout(el.bound.wait);
    el.bound.rolled = !el.bound.rolled;
    el.bound.peek = false;
    arrange(el.bound);
  });
  addEventListener('keydown', e => { if (e.key === 'Escape') close(); });
  addEventListener('pointerdown', e => { if (!desk.contains(e.target)) close(); });

  // ---- as it starts ----
  const hint = make('hint', '<span>Drag across here</span>');
  function start() {
    close();
    bounds.splice(0).forEach(b => b.el.remove());
    desk.replaceChildren(make('sky'), hint, make('bar', '<span></span><span></span><span></span><span></span>'));
    desk.classList.remove('clear');
    const again = document.createElement('button');
    again.type = 'button'; again.className = 'again'; again.textContent = 'Start over'; again.onclick = start;
    desk.lastChild.append(again);
    const loose = [['Recycle Bin', 'bin'], ['Holiday', 'folder'], ['Budget', 'sheet'], ['Beach', 'picture'], ['Recipes', 'text'], ['Garden', 'picture'], ['Letter', 'text'], ['Mixtape', 'song']];
    loose.forEach(([n, k]) => { const e = icon(n, k), at = free(); desk.append(e); put(e, ...at); });
    const b = add(desk.clientWidth - 2 * CW - 2 * PAD - 24, 24, 2 * CW + 2 * PAD, 2 * CH + TITLE + 2 * PAD, 'School', 'bound');
    [['Essay', 'text'], ['Maths', 'folder'], ['Timetable', 'sheet']].forEach(([n, k]) => drop(icon(n, k), b));
  }
  start();
})();
