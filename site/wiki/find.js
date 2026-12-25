// "Find in the wiki": looks through find.json, which scripts/build_site.ps1 makes from the pages.
(() => {
  const side = document.querySelector('.side'), box = side.querySelector('input'), menu = side.querySelector('.menu'), found = side.querySelector('.found');
  let list = null;
  box.parentNode.hidden = false;
  const load = () => list ||= fetch('find.json').then(r => r.json()).catch(() => []);
  const show = async () => {
    const words = box.value.toLowerCase().split(/\s+/).filter(Boolean);
    menu.hidden = words.length > 0;
    found.replaceChildren();
    if (!words.length) return;
    const typed = box.value, hits = [];
    for (const [file, page, id, heading, text] of await load()) {
      const head = heading.toLowerCase(), all = head + ' ' + page.toLowerCase() + ' ' + text.toLowerCase();
      if (!words.every(w => all.includes(w))) continue;
      hits.push([words.filter(w => head.includes(w)).length * 10 + words.filter(w => page.toLowerCase().includes(w)).length * 3 + (id ? 0 : 1), file + (id ? '#' + id : ''), heading, page]);
    }
    if (box.value !== typed) return;
    hits.sort((a, b) => b[0] - a[0]);
    for (const [, link, heading, page] of hits.slice(0, 12)) {
      const a = document.createElement('a');
      a.href = link;
      a.textContent = heading;
      if (heading !== page) a.append(Object.assign(document.createElement('small'), { textContent: page }));
      found.append(a);
    }
    if (!hits.length) found.append(Object.assign(document.createElement('p'), { textContent: 'Nothing found. Try another word.' }));
  };
  box.addEventListener('focus', load);
  box.addEventListener('input', show);
  box.addEventListener('keydown', e => {
    if (e.key === 'Enter') { const a = found.querySelector('a'); if (a) a.click(); }
    if (e.key === 'Escape') { box.value = ''; show(); }
  });
  found.addEventListener('click', e => { if (e.target.closest('a')) { box.value = ''; show(); } });
})();
