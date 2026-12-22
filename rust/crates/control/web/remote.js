'use strict';
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
let timer = null;

async function refresh() {
  let r;
  try { r = await fetch('/r/state', { cache: 'no-store' }); } catch (e) { $('status').textContent = 'The PC cannot be reached.'; return; }
  if (r.status === 401) { clearInterval(timer); timer = null; $('view').hidden = true; $('login').hidden = false; return; }
  if (!r.ok) return;
  const s = await r.json();
  $('login').hidden = true; $('view').hidden = false;
  $('status').textContent = 'Read only. Updated ' + new Date().toLocaleTimeString() + '.';
  const tiles = $('tiles'); tiles.replaceChildren();
  for (const t of s.tiles) {
    const tile = el('div', 'tile' + (t.hot ? ' hot' : ''));
    tile.append(el('div', 'n', t.name), el('div', 'v', t.text));
    tiles.append(tile);
  }
  const fans = $('fans'); fans.replaceChildren();
  for (const f of s.fans) { const row = el('div', 'row'); row.append(el('span', null, f.name), el('span', null, f.text)); fans.append(row); }
  if (!timer) timer = setInterval(refresh, 2000);
}

$('login').addEventListener('submit', async (e) => {
  e.preventDefault();
  const r = await fetch('/r/login', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ pin: $('pin').value }) });
  const v = await r.json().catch(() => ({}));
  $('said').textContent = r.ok ? '' : v.error || 'That did not work.';
  if (r.ok) { $('pin').value = ''; refresh(); }
});
refresh();
