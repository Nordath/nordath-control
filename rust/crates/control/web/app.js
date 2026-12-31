'use strict';
// Nordath Control's interface. It shows what /api/state says and sends the player's choices back; nothing here talks to the hardware.

const $ = (s) => document.querySelector(s);

function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k === 'class') el.className = v;
    else if (k === 'style') Object.assign(el.style, v); // through the DOM: the page's policy refuses a style attribute
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (v === true) el.setAttribute(k, '');
    else if (v !== false && v != null) el.setAttribute(k, v);
  }
  for (const c of kids.flat()) if (c != null && c !== false) el.append(c.nodeType ? c : document.createTextNode(String(c)));
  return el;
}
function svg(tag, attrs, ...kids) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attrs || {})) el.setAttribute(k, v);
  for (const c of kids) el.append(c);
  return el;
}

// Icons: Lucide (https://lucide.dev, ISC licence), 24x24, drawn with a stroke.
const ICONS = {
  "dashboard": "<rect width=\"7\" height=\"9\" x=\"3\" y=\"3\" rx=\"1\" /><rect width=\"7\" height=\"5\" x=\"14\" y=\"3\" rx=\"1\" /><rect width=\"7\" height=\"9\" x=\"14\" y=\"12\" rx=\"1\" /><rect width=\"7\" height=\"5\" x=\"3\" y=\"16\" rx=\"1\" />",
  "fans": "<path d=\"M10.827 16.379a6.082 6.082 0 0 1-8.618-7.002l5.412 1.45a6.082 6.082 0 0 1 7.002-8.618l-1.45 5.412a6.082 6.082 0 0 1 8.618 7.002l-5.412-1.45a6.082 6.082 0 0 1-7.002 8.618z\" /><path d=\"M12 12v.01\" />",
  "processor": "<path d=\"M12 20v2\" /><path d=\"M12 2v2\" /><path d=\"M17 20v2\" /><path d=\"M17 2v2\" /><path d=\"M2 12h2\" /><path d=\"M2 17h2\" /><path d=\"M2 7h2\" /><path d=\"M20 12h2\" /><path d=\"M20 17h2\" /><path d=\"M20 7h2\" /><path d=\"M7 20v2\" /><path d=\"M7 2v2\" /><rect x=\"4\" y=\"4\" width=\"16\" height=\"16\" rx=\"2\" /><rect x=\"8\" y=\"8\" width=\"8\" height=\"8\" rx=\"1\" />",
  "graphics": "<path d=\"M2 17h18a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2H2\" /><path d=\"M2 21V3\" /><path d=\"M7 17v3a1 1 0 0 0 1 1h5a1 1 0 0 0 1-1v-3\" /><circle cx=\"16\" cy=\"11\" r=\"2\" /><circle cx=\"8\" cy=\"11\" r=\"2\" />",
  "memory": "<path d=\"M12 12v-2\" /><path d=\"M12 18v-2\" /><path d=\"M16 12v-2\" /><path d=\"M16 18v-2\" /><path d=\"M2 11h1.5\" /><path d=\"M20 18v-2\" /><path d=\"M20.5 11H22\" /><path d=\"M4 18v-2\" /><path d=\"M8 12v-2\" /><path d=\"M8 18v-2\" /><rect x=\"2\" y=\"6\" width=\"20\" height=\"10\" rx=\"2\" />",
  "storage": "<path d=\"M10 16h.01\" /><path d=\"M2.212 11.577a2 2 0 0 0-.212.896V18a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-5.527a2 2 0 0 0-.212-.896L18.55 5.11A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z\" /><path d=\"M21.946 12.013H2.054\" /><path d=\"M6 16h.01\" />",
  "network": "<rect x=\"16\" y=\"16\" width=\"6\" height=\"6\" rx=\"1\" /><rect x=\"2\" y=\"16\" width=\"6\" height=\"6\" rx=\"1\" /><rect x=\"9\" y=\"2\" width=\"6\" height=\"6\" rx=\"1\" /><path d=\"M5 16v-3a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1v3\" /><path d=\"M12 12V8\" />",
  "board": "<rect width=\"18\" height=\"18\" x=\"3\" y=\"3\" rx=\"2\" /><path d=\"M11 9h4a2 2 0 0 0 2-2V3\" /><circle cx=\"9\" cy=\"9\" r=\"2\" /><path d=\"M7 21v-4a2 2 0 0 1 2-2h4\" /><circle cx=\"15\" cy=\"15\" r=\"2\" />",
  "lighting": "<path d=\"M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5\" /><path d=\"M9 18h6\" /><path d=\"M10 22h4\" />",
  "usb": "<circle cx=\"10\" cy=\"7\" r=\"1\" /><circle cx=\"4\" cy=\"20\" r=\"1\" /><path d=\"M4.7 19.3 19 5\" /><path d=\"m21 3-3 1 2 2Z\" /><path d=\"M9.26 7.68 5 12l2 5\" /><path d=\"m10 14 5 2 3.5-3.5\" /><path d=\"m18 12 1-1 1 1-1 1Z\" />",
  "updates": "<path d=\"M12 17V3\" /><path d=\"m6 11 6 6 6-6\" /><path d=\"M19 21H5\" />",
  "settings": "<path d=\"M10 5H3\" /><path d=\"M12 19H3\" /><path d=\"M14 3v4\" /><path d=\"M16 17v4\" /><path d=\"M21 12h-9\" /><path d=\"M21 19h-5\" /><path d=\"M21 5h-7\" /><path d=\"M8 10v4\" /><path d=\"M8 12H3\" />",
  "check": "<path d=\"M2 9.5a5.5 5.5 0 0 1 9.591-3.676.56.56 0 0 0 .818 0A5.49 5.49 0 0 1 22 9.5c0 2.29-1.5 4-3 5.5l-5.492 5.313a2 2 0 0 1-3 .019L5 15c-1.5-1.5-3-3.2-3-5.5\" /><path d=\"M3.22 13H9.5l.5-1 2 4.5 2-7 1.5 3.5h5.27\" />",
  "mcp": "<path d=\"M12 8V4H8\" /><rect width=\"16\" height=\"12\" x=\"4\" y=\"8\" rx=\"2\" /><path d=\"M2 14h2\" /><path d=\"M20 14h2\" /><path d=\"M15 13v2\" /><path d=\"M9 13v2\" />",
  "screens": "<rect width=\"20\" height=\"14\" x=\"2\" y=\"3\" rx=\"2\" /><line x1=\"8\" x2=\"16\" y1=\"21\" y2=\"21\" /><line x1=\"12\" x2=\"12\" y1=\"17\" y2=\"21\" />",
  "maintenance": "<path d=\"M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z\" />",
  "power": "<path d=\"M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z\" />",
  "locate": "<circle cx=\"12\" cy=\"12\" r=\"10\" /><line x1=\"22\" x2=\"18\" y1=\"12\" y2=\"12\" /><line x1=\"6\" x2=\"2\" y1=\"12\" y2=\"12\" /><line x1=\"12\" x2=\"12\" y1=\"6\" y2=\"2\" /><line x1=\"12\" x2=\"12\" y1=\"22\" y2=\"18\" />",
  "northstar": "<path d=\"M12 2l1.7 7.3L20 12l-6.3 2.7L12 22l-1.7-7.3L4 12l6.3-2.7z\" />",
  "support": "<circle cx=\"12\" cy=\"12\" r=\"10\" /><path d=\"m4.93 4.93 4.24 4.24\" /><path d=\"m14.83 9.17 4.24-4.24\" /><path d=\"m14.83 14.83 4.24 4.24\" /><path d=\"m9.17 14.83-4.24 4.24\" /><circle cx=\"12\" cy=\"12\" r=\"4\" />",
  "website": "<circle cx=\"12\" cy=\"12\" r=\"10\" /><path d=\"M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20\" /><path d=\"M2 12h20\" />",
  "out": "<path d=\"M7 7h10v10\" /><path d=\"M7 17 17 7\" />",
  "menu": "<path d=\"M4 5h16\" /><path d=\"M4 12h16\" /><path d=\"M4 19h16\" />",
  "close": "<path d=\"M18 6 6 18\" /><path d=\"m6 6 12 12\" />",
  "down": "<path d=\"m6 9 6 6 6-6\" />",
  "right": "<path d=\"m9 18 6-6-6-6\" />",
  "arrow": "<path d=\"M5 12h14\" /><path d=\"m12 5 7 7-7 7\" />",
  "ignore": "<path d=\"M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.8 10.8 0 0 1-1.444 2.49\" /><path d=\"M14.084 14.158a3 3 0 0 1-4.242-4.242\" /><path d=\"M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143\" /><path d=\"m2 2 20 20\" />",
  "watch": "<path d=\"M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0\" /><circle cx=\"12\" cy=\"12\" r=\"3\" />",
  "tune": "<path d=\"M10 5H3\" /><path d=\"M12 19H3\" /><path d=\"M14 3v4\" /><path d=\"M16 17v4\" /><path d=\"M21 12h-9\" /><path d=\"M21 19h-5\" /><path d=\"M21 5h-7\" /><path d=\"M8 10v4\" /><path d=\"M8 12H3\" />"
};
// an icon by name; the markup is a constant of this file (never text from outside)
function icon(name, cls) {
  const s = svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true', class: 'icon' + (cls ? ' ' + cls : '') });
  s.innerHTML = ICONS[name];
  return s;
}

const PAGES = [
  { id: 'dashboard', label: 'Dashboard', sub: 'The state of the PC at a glance. Each part has its own page.' },
  { id: 'fans', label: 'Fans', group: 'Control', sub: 'Profiles, curves and the benchmark behind Smart cooling.' },
  { id: 'lighting', label: 'Lighting', sub: 'Click a light to change its colour and its effect.' },
  { id: 'usb', label: 'USB devices', sub: 'Switch a device off and no application can read it. A controller keeps its power and its lights.' },
  { id: 'screens', label: 'Screens', sub: 'The brightness of the screens that accept it over their cable.' },
  { id: 'processor', label: 'Processor', group: 'Hardware' },
  { id: 'graphics', label: 'Graphics card' },
  { id: 'memory', label: 'Memory' },
  { id: 'storage', label: 'Storage' },
  { id: 'network', label: 'Network' },
  { id: 'board', label: 'Motherboard', sub: 'Temperatures, voltages and the power the PC draws.' },
  { id: 'power', label: 'Power', sub: 'What the processor and the graphics card draw, what it costs, and what keeps the PC from resting.' },
  { id: 'settings', label: 'Settings', group: 'App', sub: 'How Nordath Control starts, when it warns you, the setup file and the remote view.' },
  { id: 'updates', label: 'Updates', sub: 'The drivers and the BIOS of this PC, beside the newest their makers offer.' },
  { id: 'maintenance', label: 'Maintenance', sub: 'Is a part hotter, or a fan slower, than it used to be at the same load?' },
  { id: 'check', label: 'Self-check', sub: 'What works on this PC, what does not, and what to do about it.' },
  { id: 'mcp', label: 'MCP', sub: 'Let an AI assistant read your sensors and drive your fans and lights.' },
];

// the bottom of the menu, as on the website
const LINKS = [
  ['support', 'Contact & Support', 'https://nordath.com/contact'],
  ['website', 'Website', 'https://nordath.com'],
];

let state = null;
let page = (location.hash || '#dashboard').slice(1);
if (!PAGES.some((p) => p.id === page)) page = 'dashboard';
let mounted = { page: null, sig: null, update: null };
let usbTab = null;
let local = null; // a dialog of the page itself: { title, text, buttons: [{label, primary, danger, run}] }
let panel = null; // the pop-up in the middle of the screen: { id, box, content: { el, refresh } }
let gone = false; // Nordath Control was told to quit from this page
let lost = false; // Nordath Control does not answer
let instance = null; // which run of the program the page is talking to: a new one means it was restarted (an update)
let updating = false; // an update was seen installing
let restarting = false; // the player asked for a restart

async function api(path, body) {
  try {
    const r = await fetch(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body || {}),
    });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) showError(v.error || 'That did not work.');
    return r.ok;
  } catch (e) {
    return false;
  }
}

let errorTimer = null;
function showError(text) {
  const el = $('#error');
  el.textContent = text;
  el.hidden = !text;
  clearTimeout(errorTimer);
  if (text) errorTimer = setTimeout(() => (el.hidden = true), 8000);
}

function throttle(fn, ms) {
  let last = 0, timer = null, args = null;
  return (...a) => {
    args = a;
    const wait = ms - (Date.now() - last);
    if (wait <= 0) {
      last = Date.now();
      fn(...args);
    } else if (!timer) {
      timer = setTimeout(() => {
        timer = null;
        last = Date.now();
        fn(...args);
      }, wait);
    }
  };
}

// ---------- the side column
function buildSide() {
  const side = $('#side');
  side.replaceChildren();
  for (const p of PAGES) {
    if (p.group) side.append(h('div', { class: 'group' }, p.group));
    side.append(
      h('button', { class: 'item' + (p.id === page ? ' on' : ''), 'aria-current': p.id === page && 'page', 'data-page': p.id, onclick: () => go(p.id) }, icon(p.id), p.label)
    );
  }
  side.append(h('div', { class: 'foot' }, LINKS.map(([name, label, href]) =>
    h('a', { class: 'item', href, target: '_blank', rel: 'noopener noreferrer' }, icon(name), label, icon('out', 'out')))));
}

// on a narrow window the side column is a drawer
function openMenu(open) {
  $('#app').classList.toggle('open', open);
  $('#menu').setAttribute('aria-expanded', String(open));
  if (open) $('#side .item.on').focus();
}

function go(id) {
  page = id;
  location.hash = id;
  for (const b of document.querySelectorAll('#side .item')) {
    b.classList.toggle('on', b.dataset.page === id);
    if (b.dataset.page === id) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  openMenu(false);
  render();
  $('main').scrollTop = 0;
}

// ---------- readings
function readingName(s) {
  // what it is first, then its model in brackets (read from the PC, not written here)
  if (s.group === 'Processor' && ['Temperature', 'Load', 'Power'].includes(s.name)) {
    const m = (state.facts.find((f) => f.group === 'Processor' && f.label === 'Model') || {}).value;
    return 'CPU' + (m ? ` (${m})` : '');
  }
  if (s.group === 'Drive') return `Drive (${s.name})`;
  if (['Temperature', 'Load', 'Power', 'Liquid'].includes(s.name) || s.group === s.name) return s.group;
  if (s.group === 'Motherboard' || s.group === 'System' || s.group === 'Drive' || s.group === 'Battery') return s.name;
  if (/^Thread \d+$/.test(s.name)) return s.name;
  // "Memory temperature" reads after the part in lower case, an abbreviation such as "CCD 1" keeps its capitals
  return `${s.group} ${/^[A-Z][a-z]/.test(s.name) ? s.name.toLowerCase() : s.name}`;
}
// a temperature that is high turns its whole line red (the value, the name, the graph), a warm one amber
function heat(el, s) {
  const hot = s.kind === 'temp' && s.value >= 80, warm = s.kind === 'temp' && s.value >= 70 && s.value < 80;
  el.classList.toggle('hot', hot);
  el.classList.toggle('warm', warm);
  const row = el.closest('.reading');
  if (row) { row.classList.toggle('hot', hot); row.classList.toggle('warm', warm); }
}
// a fan's name, with how many fans are on its header when there are several
function fanName(f) {
  return f.count > 1 ? `${f.name} X${f.count}` : f.name;
}
// the same for the page: the number of fans is a mark of its own, easy to see
// the number and colour of a header, the same in the list and in the case layout (none for the graphics card and the pump, which are not placed)
function fanDot(f) {
  const i = state.fans.filter((x) => x.controllable && !x.pump && x.zone !== 'gpu').findIndex((x) => x.id === f.id);
  return i < 0 ? h('span', { class: 'dotn none', title: 'Not placed in the case layout' }) : h('span', { class: 'dotn', style: { background: TINTS[i % TINTS.length] } }, String(i + 1));
}
function fanLabel(f) {
  return h('span', { class: 'fanlabel' }, f.name, f.count > 1 ? h('span', { class: 'xn' }, 'X' + f.count) : null);
}

function fanText(f) {
  const bad = f.health === 'stalled' ? '⚠ ' : f.health === 'weak' ? '⚠ ' : '';
  if (f.rpm != null) return `${bad}${f.rpm} RPM`;
  if (f.percent != null) return `${f.percent} %`;
  return '-';
}

// what each sensor read lately, kept while the page is open (the last minute)
const history = new Map();
const KEEP = 40; // one minute at one reading every 1.5 s
function remember() {
  const put = (id, v) => {
    if (v == null) return;
    const a = history.get(id) || [];
    a.push(v);
    if (a.length > KEEP) a.shift();
    history.set(id, a);
  };
  for (const s of state.sensors) put(s.id, s.value);
  for (const f of state.fans) put('fan:' + f.id, f.rpm != null ? f.rpm : f.percent);
}
const fmtFor = (s) =>
  s.kind === 'temp' ? (v) => Math.round(v) + '°C'
  : s.kind === 'load' ? (v) => Math.round(v) + '%'
  : s.kind === 'watts' ? (v) => Math.round(v) + ' W'
  : s.kind === 'mhz' ? (v) => Math.round(v) + ' MHz'
  : s.kind === 'volts' ? (v) => v.toFixed(3) + ' V'
  : s.kind === 'rate' ? (v) => (v >= 100 ? Math.round(v) : v.toFixed(1)) + ' MB/s'
  : s.kind === 'mbps' ? (v) => (v >= 1000 ? (v / 1000).toFixed(2) + ' Gbps' : v >= 100 ? Math.round(v) + ' Mbps' : v.toFixed(1) + ' Mbps')
  : s.kind === 'ms' ? (v) => v.toFixed(1) + ' ms'
  : (v) => v.toFixed(1) + ' GB';
const fanFmt = (f) => (f.rpm != null ? (v) => Math.round(v) + ' RPM' : (v) => Math.round(v) + ' %');

// a graph of the readings, newest at the right, with the references at its side and, under the pointer, the value and how long ago it was.
// `fixed` is [low, high] when the range is known (a load); otherwise it follows the readings.
function graph(fmt) {
  const W = 300, H = 64;
  const hi = h('span'), lo = h('span');
  const svgEl = svg('svg', { class: 'graph', viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: 'none' });
  const grid = svg('line', { class: 'mid', x1: 0, x2: W, y1: H / 2, y2: H / 2 });
  const area = svg('polygon', { class: 'area' });
  const line = svg('polyline', { class: 'line' });
  svgEl.append(grid, area, line);
  const cursor = h('div', { class: 'cursor' });
  const tip = h('div', { class: 'tip' });
  const plot = h('div', { class: 'plot' }, svgEl, cursor, tip);
  const el = h('div', { class: 'gwrap' }, h('div', { class: 'axis' }, hi, lo), plot);
  let cur = [], step = 0;
  plot.addEventListener('pointermove', (ev) => {
    if (!cur.length) return;
    const r = plot.getBoundingClientRect();
    const f = Math.max(0, Math.min(1, (ev.clientX - r.left) / r.width));
    // the newest reading is at the right edge, older ones to its left
    const i = Math.max(0, Math.min(cur.length - 1, cur.length - 1 - Math.round((W - f * W) / step)));
    const ago = Math.round((cur.length - 1 - i) * 1.5);
    const at = (W - (cur.length - 1 - i) * step) / W;
    tip.textContent = `${fmt(cur[i])}  ·  ${ago === 0 ? 'now' : ago < 90 ? ago + ' s ago' : Math.round(ago / 60) + ' min ago'}`;
    cursor.style.setProperty('left', at * 100 + '%');
    tip.style.setProperty('left', at * 100 + '%');
    tip.classList.toggle('flip', f > 0.6);
    plot.classList.add('over');
  });
  plot.addEventListener('pointerleave', () => plot.classList.remove('over'));
  return {
    el,
    draw(values, fixed) {
      cur = values;
      if (values.length < 2) return;
      let l, u;
      if (fixed === 'zero') {
        // from nothing up: a speed or a power is read against zero
        l = 0;
        u = Math.max(10, Math.ceil((Math.max(...values) * 1.2) / 10) * 10);
      } else if (fixed) [l, u] = fixed;
      else {
        l = Math.min(...values);
        u = Math.max(...values);
        const pad = Math.max(0, (10 - (u - l)) / 2);
        l = Math.floor(l - pad - 1);
        u = Math.ceil(u + pad + 1);
      }
      hi.textContent = fmt(u);
      lo.textContent = fmt(l);
      // the line grows from the left and is squeezed as readings come, then slides once the history is full
      step = W / (KEEP - 1);
      // the newest reading sits at the right edge and the line grows towards the left
      const x = (i) => W - (values.length - 1 - i) * step;
      const pts = values.map((v, i) => `${x(i).toFixed(1)},${(H - 2 - ((v - l) / (u - l)) * (H - 4)).toFixed(1)}`);
      line.setAttribute('points', pts.join(' '));
      area.setAttribute('points', `${x(0).toFixed(1)},${H} ${pts.join(' ')} ${W},${H}`);
    },
  };
}

function reading(label, fmt, actions) {
  const val = h('span', { class: 'val' }, '-');
  const g = fmt ? graph(fmt) : null;
  // one line: the name, its buttons (a fan), the graph that takes the room left, the value
  const row = h('div', { class: 'reading' }, h('span', { class: 'label', title: typeof label === 'string' ? label : label.textContent }, label), actions, g ? g.el : h('span', { class: 'fill' }), val);
  return { row, val, g };
}

const folded = new Set(JSON.parse(localStorage.getItem('nordath-folded') || '[]'));
function section(title, rows) {
  const body = h('div', { class: 'tiles' }, rows.map((r) => r.row));
  const sec = h('section', { class: 'section' + (folded.has(title) ? ' folded' : '') });
  const head = h('button', { class: 'fold', 'aria-expanded': !folded.has(title), onclick: () => {
    const now = sec.classList.toggle('folded');
    head.setAttribute('aria-expanded', String(!now));
    if (now) folded.add(title); else folded.delete(title);
    localStorage.setItem('nordath-folded', JSON.stringify([...folded]));
  } }, title, icon('down'));
  sec.append(h('h2', null, head), body);
  return sec;
}

// the buttons under a fan: its settings, and finding it (it runs at full speed for a few seconds). A pump has no finding: it is never raced.
function fanActions(f) {
  const can = f.controllable;
  const why = 'This fan can be read but not driven.';
  const box = h('div', { class: 'actions' }, h('button', { class: 'btn small', disabled: !can && !((state.board.untested || state.board.hubs.length) && f.zone !== 'gpu'), title: can ? '' : why, onclick: () => openFan(f.id) }, icon('tune'), 'Settings'));
  if (f.zone !== 'cooler' && !f.pump) {
    const b = h('button', { class: 'btn small', disabled: !can, title: can ? 'Runs this fan at full speed for a few seconds' : why, onclick: async () => {
      b.disabled = true;
      b.classList.add('busy');
      b.replaceChildren('Running at full speed...');
      await api('/api/fan/locate', { id: f.id });
      setTimeout(() => { b.disabled = false; b.classList.remove('busy'); b.replaceChildren(icon('locate'), 'Locate'); }, 5500);
    } }, icon('locate'), 'Locate');
    box.append(b);
  }
  // a fan that reads nothing may be an empty header: the player can say they do not want to hear about it
  const ig = h('button', { class: 'btn small eye ignorebtn' + (f.ignored ? '' : ' on'), 'data-state': String(!!f.ignored), 'aria-label': f.ignored ? 'Watch ' + f.name : 'Stop watching ' + f.name, onclick: () => api('/api/fan/ignore', { id: f.id, ignore: !(state.fans.find((x) => x.id === f.id) || {}).ignored }) }, icon(f.ignored ? 'ignore' : 'watch'));
  ig.title = f.ignored ? 'Not watched: click to warn me about this fan again' : 'Watched: click to stop warning me about this fan';
  box.append(ig);
  return box;
}

function openFan(id) {
  const f = state.fans.find((x) => x.id === id);
  if (f) openPanel('fan:' + id, fanName(f), fanCard(f));
}

// the profile that gives every fan one speed is named `fixed:<percent>`
const fixedPercent = (key) => { const m = /^fixed(?::(\d+))?$/.exec(key || ''); return m && +(m[1] || 50); };
const profileLabel = (key) => (fixedPercent(key) == null ? key : `Fixed (${fixedPercent(key)}%)`);
let fixedLast = 50; // the speed the Fixed button gives: the last one chosen

// one slider for every fan, shown while the Fixed profile is on
function fixedRow() {
  const fans = state.fans.filter((f) => f.controllable && !f.pump);
  const min = Math.min(...fans.map((f) => f.floor));
  const v = h('span', { class: 'value' });
  const r = h('input', { type: 'range', min, max: 100, 'aria-label': 'Speed of every fan' });
  const show = (p) => { r.value = p; v.textContent = r.value + '%'; };
  let touched = 0;
  const apply = () => api('/api/profile', { action: 'apply', name: 'fixed:' + r.value });
  const send = throttle(apply, 200);
  r.addEventListener('input', () => { touched = Date.now(); fixedLast = +r.value; v.textContent = r.value + '%'; send(); });
  const update = () => {
    const p = fixedPercent(state.profiles.current);
    // an answer asked for before the last move would pull the slider back
    if (p != null && Date.now() - touched > 2500) { fixedLast = p; show(p); }
  };
  update();
  const pump = state.fans.some((f) => f.controllable && f.pump) ? ' The pump stays on its own curve.' : '';
  const el = h('div', { class: 'fixedall' }, h('div', { class: 'field' }, h('label', null, 'All fans'), r, v),
    h('p', { class: 'note' }, `A fan never goes under its own minimum, and goes to full speed at ${state.hot}°C.${pump}`));
  return { el, update };
}

// what a control does, shown under it while the mouse or the keyboard is on it
const tip = (text) => ({ 'data-tip': text, 'aria-description': text });
const ABOUT = {
  auto: 'The motherboard and the graphics card drive their own fans.',
  'super silent': 'Every fan as slow as it can go. They speed up as the processor nears 80°C.',
  silent: 'Slow fans, that speed up when a part gets hot.',
  balanced: 'Between quiet and cool.',
  performance: 'Fast fans, for the lowest temperatures.',
  fixed: 'One speed for every fan.',
};

// the fan profiles: one click sets every fan Nordath Control can drive
function profileBar() {
  if (!state.fans.some((f) => f.controllable)) return null;
  const p = state.profiles;
  const running = !!state.smart.running;
  const bar = h('div', { class: 'profiles' });
  // while the benchmark runs no profile is in force, and choosing one asks whether to stop the benchmark
  const choose = (key) => {
    if (!running) return void api('/api/profile', { action: 'apply', name: key });
    local = {
      title: 'Stop the benchmark?',
      text: 'The benchmark is still measuring this PC, and the fans are under its control. Stop it to use this profile?',
      buttons: [{ label: 'Keep going' }, { label: 'Stop it', danger: true, run: async () => { await api('/api/smart', { action: 'cancel' }); api('/api/profile', { action: 'apply', name: key }); } }],
    };
    renderOverlay();
  };
  const chip = (key, name, own) => {
    const on = !running && (key === 'fixed' ? fixedPercent(p.current) != null : p.current === key);
    if (key === 'smart') {
      // without its benchmark Smart cannot be chosen yet: its button runs it
      const S = state.smart, mins = Math.round(S.seconds / 60);
      const next = running ? 'Benchmark running' : S.made ? null : 'Run the benchmark';
      const go = running ? () => { benchHidden = false; renderOverlay(); } : S.made ? () => choose(key) : () => askBenchmark(mins);
      const about = S.blocked || `As quiet as this PC allows while the processor stays under ${S.target}°C. The fans follow the processor's power, so a short burst of work does not make them loud.` + (S.made ? '' : ` It first needs a ${mins}-minute benchmark that measures this PC's cooling.`);
      return h('button', { class: 'chip smartchip' + (on ? ' on' : ''), disabled: !S.made && !running && !!S.blocked, ...tip(about), onclick: go }, icon('northstar', 'star'), name, next && h('span', { class: 'next' }, next));
    }
    const b = h('button', { class: 'chip' + (on ? ' on' : ''), ...tip(ABOUT[key] || 'A profile of your own.'), onclick: () => { if (key !== 'fixed') choose(key); else if (!on) choose('fixed:' + fixedLast); } }, name);
    if (!own) return b;
    const x = h('button', { class: 'chipx', title: 'Delete this profile', 'aria-label': 'Delete ' + name, onclick: (ev) => { ev.stopPropagation(); api('/api/profile', { action: 'delete', name: key }); } }, '×');
    return h('span', { class: 'chipwrap' + (on ? ' on' : '') }, b, x);
  };
  for (const b of p.builtin) bar.append(chip(b.key, b.name, false));
  for (const n of p.own) bar.append(chip(n, n, true));
  // fans set one by one belong to no profile: Custom lights up then, and is grey the rest of the time (there is nothing to choose)
  const custom = !p.current && !running;
  const why = custom ? 'The fans are set one by one' : 'Lights up when you change the settings of a fan yourself';
  bar.append(h('button', { class: 'chip' + (custom ? ' on' : ''), disabled: !custom, 'aria-pressed': String(custom), ...tip(why) }, 'Custom'));
  const fixed = !running && fixedPercent(p.current) != null && state.fans.some((f) => f.controllable && !f.pump) ? fixedRow() : null;
  const smart = smartPart(p.current);
  const el = h('section', { class: 'section' }, h('h2', null, 'Fan profile'), bar, fixed && fixed.el, smart && smart.el);
  return { el, update() { if (fixed) fixed.update(); if (smart) smart.update(); } };
}

// ---------- the Smart fan mode: a benchmark teaches Nordath Control this PC's cooling, then the fans follow what the processor is doing
let benchesShown = false;
function askBenchmark(mins) {
  const go = () => {
    local = { title: 'Run the benchmark?', text: `The benchmark takes about ${mins} minutes. It loads the processor completely for most of that time and the fans change speed, so close other heavy programs and do not use the PC meanwhile.`, buttons: [{ label: 'Cancel' }, { label: 'Start', primary: true, run: () => api('/api/smart', { action: 'start' }) }] };
    renderOverlay();
  };
  const n = unplacedFans();
  if (!n) return go();
  local = { title: 'Some fans are not placed', text: `${n} of your fans ${n === 1 ? 'is' : 'are'} not placed in the case layout yet. Smart uses where the fans are to share the cooling between them, so placing every fan (Fans page, Case layout) gives better accuracy, better temperatures and less noise. You can place them first or start the benchmark anyway.`, buttons: [{ label: 'Start anyway', run: go }, { label: 'Place them first', run: () => { document.querySelector('.layout')?.scrollIntoView({ behavior: 'smooth' }); } }] };
  renderOverlay();
}

// under the profiles: the benchmark while it runs or when it failed, and what Smart does while a fan is on it
function smartPart(profile) {
  const S = state.smart;
  if (!state.fans.some((f) => f.controllable && f.zone !== 'gpu')) return null;
  const used = S.made && (profile === 'smart' || state.fans.some((f) => f.setting.mode === 'smart'));
  if (!used && !S.running && !S.error) return null;
  const mins = Math.round(S.seconds / 60), past = benchHistory();
  const status = S.running ? h('p', { class: 'note' }) : null, facts = h('dl', { class: 'facts' }), actions = h('div', { class: 'field' });
  const named = (id) => { const f = state.fans.find((x) => x.id === id); return f ? fanName(f) : id; };
  if (S.running) {
    actions.append(h('button', { class: 'btn', onclick: () => { benchHidden = false; renderOverlay(); } }, 'Show the details'), h('button', { class: 'btn', onclick: () => api('/api/smart', { action: 'cancel' }) }, 'Stop the benchmark'));
  } else if (S.made) {
    actions.append(h('button', { class: 'btn', disabled: !!S.blocked, onclick: () => askBenchmark(mins) }, 'Run the benchmark again'));
    if (past) actions.append(h('button', { class: 'btn', 'aria-expanded': String(benchesShown), onclick: () => { benchesShown = !benchesShown; render(true); } }, benchesShown ? 'Hide the benchmarks' : 'Show the benchmarks'));
    actions.append(h('button', { class: 'btn danger', onclick: () => api('/api/smart', { action: 'forget' }) }, 'Forget it'));
  }
  // what each header does for the cooling, the best first
  const shares = S.made && !S.running && S.weights.length ? h('div', null, h('h4', null, 'What each fan header does for the cooling'),
    h('div', { class: 'shares' }, [...S.weights].sort((a, b) => b.share - a.share).map((w) => {
      const pc = Math.round(w.share * 100), fill = h('i'); fill.style.width = pc + '%';
      return h('div', { class: 'share' }, h('span', null, named(w.id) + (S.aio.includes(w.id) ? ' (AIO)' : '')), h('span', { class: 'progress' }, fill), h('span', { class: 'value' }, pc + '%'));
    })),
    h('p', { class: 'hint2' }, 'Smart keeps the headers that do little slower. Say how many fans are on each in its Settings: that adds to the noise and cannot be read.')) : null;
  const update = () => {
    const s = state.smart;
    if (status && s.running) status.textContent = s.running.text + '...';
    const rows = [];
    if (s.error) rows.push(['The last benchmark failed', s.error]);
    if (s.made && !s.running) {
      rows.push(['Benchmark made on', s.made]);
      if (s.percent != null) rows.push(['Case and cooler fans now', s.percent + '%' + (Math.abs(s.trim) >= 0.5 ? `, corrected by ${s.trim.toFixed(1)}°C` : '')]);
      if (state.fans.some((f) => f.zone === 'gpu' && f.setting.mode === 'smart')) rows.push(["Graphics card's fans now", s.gpuPercent != null ? s.gpuPercent + '%' : 'Left to the card while it is cool']);
      if (s.pumpFloor != null) rows.push(['Pump, at the least', s.pumpFloor + '%']);
      if (s.aioNote) rows.push(['To look at', s.aioNote]);
    }
    facts.replaceChildren(...rows.flatMap(([k, v]) => [h('dt', null, k), h('dd', null, v)]));
  };
  update();
  return { el: h('div', { class: 'smart' }, status, facts, shares, actions, past && benchesShown ? past : null), update };
}

// the benchmarks made so far on one chart (the cooling at each fan speed: lower is better), and what changed since the one before
function benchHistory() {
  const runs = state.benchRuns || [];
  if (!runs.length) return null;
  const W = 560, H = 170, L = 44, B = 22, T = 10, R = 24;
  const rs = runs.flatMap((r) => r.resistance.map((p) => p[1]));
  const lo = Math.min(...rs) * 0.9, hi = Math.max(...rs) * 1.05;
  const x = (p) => L + (p / 100) * (W - L - R), y = (v) => T + (1 - (v - lo) / (hi - lo)) * (H - T - B);
  const chart = svg('svg', { viewBox: `0 0 ${W} ${H}`, class: 'benchchart', role: 'img', 'aria-label': 'Cooling at each fan speed, one line for each benchmark' });
  for (const p of [30, 55, 100]) chart.append(svg('text', { x: x(p), y: H - 6, 'text-anchor': 'middle', class: 'ax' }, document.createTextNode(p + '%')));
  chart.append(svg('text', { x: 4, y: T + 10, class: 'ax' }, document.createTextNode(hi.toFixed(2))), svg('text', { x: 4, y: H - B, class: 'ax' }, document.createTextNode(lo.toFixed(2))));
  runs.forEach((r, i) => {
    const last = i === runs.length - 1;
    chart.append(svg('polyline', { fill: 'none', stroke: last ? '#5b7cff' : '#a1a7b3', 'stroke-width': last ? 2.5 : 1.5, 'stroke-opacity': last ? 1 : 0.35 + 0.4 * (i / runs.length), points: r.resistance.map(([p, v]) => `${x(p)},${y(v)}`).join(' ') }));
  });
  const at = (r, p) => { const pts = r.resistance; if (p <= pts[0][0]) return pts[0][1]; for (let i = 1; i < pts.length; i++) if (p <= pts[i][0]) return pts[i - 1][1] + ((pts[i][1] - pts[i - 1][1]) * (p - pts[i - 1][0])) / (pts[i][0] - pts[i - 1][0]); return pts[pts.length - 1][1]; };
  let note = 'This is the first benchmark kept. After a change (a new case layout, cleaning the dust, a new fan), run it again to see what it did.';
  if (runs.length > 1) {
    const a = runs[runs.length - 2], b = runs[runs.length - 1];
    const change = (at(b, 55) / at(a, 55) - 1) * 100;
    const verdict = Math.abs(change) < 3 ? 'about the same as' : change < 0 ? `${Math.abs(change).toFixed(0)}% better than` : `${change.toFixed(0)}% worse than`;
    note = `At 55% fans the cooling is ${verdict} the benchmark of ${a.made}` + (a.placed !== b.placed ? ` (then ${a.placed} fans were placed in the case layout, now ${b.placed}).` : '.');
  }
  return h('div', { class: 'benchhist' }, h('div', { class: 'plabel' }, 'Benchmarks made'), chart,
    h('p', { class: 'smartline' }, note), h('p', { class: 'hint2' }, 'Degrees per watt of processor power at each fan speed: the lower the line, the better the cooling. ' + runs.map((r) => r.made).join(', ') + '.'));
}

// ---------- the live parts of a page: rows and graphs that are patched on every update
function patchLive(live) {
  for (const item of live) {
    if (item.sensor) {
      const s = state.sensors.find((x) => x.id === item.sensor);
      if (!s) continue;
      item.ref.val.textContent = s.text;
      heat(item.ref.val, s);
      if (item.ref.g) item.ref.g.draw(history.get(s.id) || [], item.range);
    } else if (item.fact) {
      const f = state.facts.find((x) => x.group === item.fact[0] && x.label === item.fact[1]);
      if (f) item.el.textContent = f.value;
    } else {
      const f = state.fans.find((x) => x.id === item.fan);
      if (!f) continue;
      item.ref.val.textContent = fanText(f);
      // a fan that reads nothing is red, even when the player chose not to be warned about it
      const dead = !!f.health || f.rpm === 0;
      item.ref.val.classList.toggle('hot', dead);
      item.ref.val.title = f.health === 'stalled' ? 'Asked to turn, and it reads no speed. It may be blocked or unplugged.' : f.health === 'weak' ? 'Turning much slower than it did in the benchmark at this speed. Dust or a worn bearing?' : '';
      item.ref.row.classList.toggle('hot', dead);
      item.ref.row.classList.toggle('ignored', !!f.ignored);
      const ig = item.ref.row.querySelector('.ignorebtn');
      if (ig) {
        if (ig.dataset.state !== String(!!f.ignored)) {
          ig.dataset.state = String(!!f.ignored);
          ig.replaceChildren(icon(f.ignored ? 'ignore' : 'watch'));
          ig.classList.toggle('on', !f.ignored);
        }
        ig.title = f.ignored ? 'Not watched: click to warn me about this fan again' : 'Watched: click to stop warning me about this fan';
      }
      item.ref.g.draw(history.get('fan:' + f.id) || [], 'zero');
    }
  }
}

// a page's pieces: rows of readings, big graphs and lists of facts, all patched by one function
function livePage(root) {
  const live = [];
  const byId = (id) => state.sensors.find((s) => s.id === id);
  const range = (s) => (s.kind === 'load' ? [0, 100] : s.kind === 'temp' || s.kind === 'volts' ? null : 'zero');
  const api2 = {
    live,
    // a section of rows, one per sensor
    rows(title, sensors, label) {
      const items = sensors.filter(Boolean).map((s) => ({ ref: reading(label ? label(s) : readingName(s), fmtFor(s)), sensor: s.id, range: range(s) }));
      if (!items.length) return null;
      live.push(...items);
      return section(title, items.map((i) => i.ref));
    },
    // a big graph with its name and value, like Task Manager's
    hero(s, title, small) {
      if (!s) return null;
      const val = h('span', { class: 'val' }, '-');
      const g = graph(fmtFor(s));
      live.push({ ref: { val, g }, sensor: s.id, range: range(s) });
      return h('div', { class: 'hero' + (small ? ' small' : '') }, h('div', { class: 'hhead' }, h('span', { class: 'htitle' }, title || s.name), val), g.el);
    },
    heroes(list, small) {
      const els = list.filter(Boolean);
      return els.length ? h('div', { class: 'herogrid' + (small ? ' small' : '') }, els) : null;
    },
    // what is known of a part (Task Manager's list), patched as it changes
    facts(title, group) {
      const items = state.facts.filter((f) => f.group === group);
      if (!items.length) return null;
      const dl = h('dl', { class: 'facts' });
      for (const f of items) {
        const dd = h('dd', null, f.value);
        live.push({ fact: [group, f.label], el: dd });
        dl.append(h('dt', null, f.label), dd);
      }
      return h('section', { class: 'section' }, h('h2', null, title), dl);
    },
    sensors: (pick) => state.sensors.filter(pick),
    by: byId,
  };
  return api2;
}

const heading = (text) => h('h3', { class: 'subhead' }, text);

function dashboard(root) {
  const L = livePage(root);
  const S = state;
  const temps = S.sensors.filter((s) => s.kind === 'temp' && ['cpu-temp', 'liquid-temp'].includes(s.id) || /^gpu\d+-temp$/.test(s.id) || /^drive\d+-temp$/.test(s.id));
  const power = S.sensors.filter((s) => s.id === 'total-power' || /^(cpu-power|gpu\d+-power)$/.test(s.id));
  // the usage of each part as a big graph, with a link to the page of that part
  const linked = (el, to, label) => {
    if (el) el.querySelector('.hhead').insertBefore(h('a', { class: 'hlink', href: '#' + to, title: label + ' page' }, label, icon('arrow')), el.querySelector('.val'));
    return el;
  };
  const gpu = S.sensors.find((s) => /^gpu\d+-load$/.test(s.id));
  const usage = [
    linked(L.hero(L.by('cpu-load'), 'Processor'), 'processor', 'Processor'),
    linked(L.hero(gpu, 'Graphics card'), 'graphics', 'Graphics card'),
    linked(L.hero(L.by('ram-load'), 'Memory'), 'memory', 'Memory'),
    linked(L.hero(L.by('disk-active'), 'Disk activity'), 'storage', 'Storage'),
    linked(L.hero(L.by('net-down'), 'Network receive'), 'network', 'Network'),
    linked(L.hero(L.by('net-up'), 'Network send'), 'network', 'Network'),
  ];
  root.append(...[driverCard(), L.heroes(usage), L.rows('Temperature', temps), L.rows('Power', power)].filter(Boolean));
  return () => patchLive(L.live);
}

// ---------- the fans: the profiles, Smart cooling and every fan
// ---------- where the fans are in the case: a 3D view the fans are dropped into, drawn by case3d.js
// The case turns with the mouse; each fan of each header is a chip below the view, to drag onto one of the case's places. The places, the tilt of the
// fans that are angled and where the processor and the card sit come from the program (`/api/state`, `layout.case`).
const view = { yaw: null, pitch: 0.3 }; // kept between the page's redraws
const TINTS = ['#5b7cff', '#f5f6f8', '#83cc9b', '#e7a93c', '#9db6ff', '#f0604c', '#a1a7b3', '#c08adf'];
const MOUNTS = [['horizontal', 'Flat on the board'], ['vertical', 'Upright, on a riser'], ['none', 'No graphics card']];
const FAN_R = 0.5; // a 120 mm fan, in the case's units
let layoutSelected = null; // the place of the fan whose choices are shown

// the places of a case with the number of fans the player said each side has
// the fans of the headers that are watched and not put in a place of the case layout yet
function unplacedFans() {
  const lay = state.layout.settings, ids = new Set(slotsOf(state.layout.case, lay).map((sl) => sl.id));
  return state.fans.filter((f) => f.controllable && !f.pump && f.zone !== 'gpu' && !f.ignored)
    .reduce((n, f) => n + Math.max(0, f.count - (lay.fans[f.id] || []).filter((p) => ids.has(p.slot)).length), 0);
}
const countOf = (row, lay) => Math.min(row.max, (lay.counts || {})[row.key] ?? row.default);
const slotsOf = (cd, lay) => cd.rows.flatMap((r) => r.slots[countOf(r, lay)]);
function layoutSection() {
  const S = state;
  const lay = S.layout.settings;
  const cd = S.layout.case;
  const cs = { ...cd, glass: ['left'], slots: slotsOf(cd, lay), gpuFans: lay.gpuFans || S.gpuFans || 3 };
  const headers = S.fans.filter((f) => f.controllable && !f.pump && f.zone !== 'gpu');
  if (!headers.length) return null;
  const slotIds = new Set(cs.slots.map((s) => s.id));
  const send = (next) => api('/api/layout', next);
  // the page shows the change at once; the program has it a moment later
  const edit = (change) => {
    const next = JSON.parse(JSON.stringify(lay));
    change(next);
    // the places move when a side has more or fewer fans: the fans follow their place, and one whose place is gone goes back below
    const at = new Map(slotsOf(cd, next).map((sl) => [sl.id, sl]));
    for (const id of Object.keys(next.fans)) {
      next.fans[id] = next.fans[id].filter((p) => at.has(p.slot)).map((p) => ({ ...p, x: at.get(p.slot).x, y: at.get(p.slot).y }));
      if (!next.fans[id].length) delete next.fans[id];
    }
    state.layout.settings = next; const done = send(next); render(true); return done; };
  // places from an earlier layout (before the places were chosen) or from another case are not shown: they are let go
  const stale = Object.values(lay.fans).some((l) => l.some((p) => !p.slot || !slotIds.has(p.slot)));
  if (stale) {
    const next = JSON.parse(JSON.stringify(lay));
    for (const id of Object.keys(next.fans)) { next.fans[id] = next.fans[id].filter((p) => p.slot && slotIds.has(p.slot)); if (!next.fans[id].length) delete next.fans[id]; }
    send(next);
  }
  const placed = new Map();
  headers.forEach((hd) => (lay.fans[hd.id] || []).forEach((p, k) => { if (p.slot && slotIds.has(p.slot)) placed.set(p.slot, { header: hd, k, p }); }));
  // one chip for each header that is watched, and how many of its fans are left to place
  const toPlace = headers.filter((hd) => !hd.ignored).map((hd) => ({ hd, left: Math.max(0, hd.count - (lay.fans[hd.id] || []).filter((p) => placed.has(p.slot)).length) }));

  const sec = h('section', { class: 'section layout' }, h('h2', null, 'Case layout'),
    h('p', { class: 'note' }, 'Say how many fans each side of your case has, then drag each fan from below onto the place it is in. Click a placed fan to turn it round or take it out, and turn the case with the mouse. Smart uses all of it to share the cooling between the fans.'));
  const pair = (label, name, choices, now, change) => h('label', { class: 'pair' }, h('span', null, label),
    h('select', { 'aria-label': name, onchange: (e) => edit((n) => change(n, e.target.value)) }, choices.map(([v, t]) => h('option', { value: v, selected: String(v) === String(now) }, t))));
  // the radiator takes the whole side: its fans, and those placed there later, are on it until one is taken off by hand
  const moveRadiator = (n, side) => {
    n.radiator = side || null;
    const row = cd.rows.find((r) => r.key === side);
    if (row && !countOf(row, n)) n.counts = { ...(n.counts || {}), [side]: Math.min(3, row.max) };
    for (const p of Object.values(n.fans).flat()) p.aio = !!side && !!p.slot && p.slot[0] === side[0];
  };
  sec.append(h('div', { class: 'choices' },
    h('h3', null, 'The case'),
    h('div', { class: 'pairs' }, pair('Front on the', 'Which side of the view the front of the case is on', [['left', 'left'], ['right', 'right']], lay.frontRight ? 'right' : 'left', (n, v) => { n.frontRight = v === 'right'; }),
      pair('Graphics card', 'Graphics card position', MOUNTS, lay.gpu, (n, v) => { n.gpu = v; }),
      lay.gpu === 'none' ? null : pair('Fans on the card', 'Number of fans on the graphics card', [1, 2, 3].map((n) => [n, n]), cs.gpuFans, (n, v) => { n.gpuFans = +v; })),
    h('h3', null, 'Liquid cooler (AIO)'),
    h('div', { class: 'pairs' }, pair('Radiator', 'Which side of the case the radiator is on', [['', 'No AIO'], ...cd.rows.map((r) => [r.key, r.label])], lay.radiator || '', moveRadiator)),
    h('p', { class: 'hint2' }, lay.radiator ? 'It is as long as the fans of that side. If one of them is beside the radiator, click it in the view and take it off the AIO.' : 'If a liquid cooler cools your processor, say where its radiator is.'),
    h('h3', null, 'Fans on each side'),
    h('div', { class: 'pairs' }, cd.rows.map((r) => pair(r.label, r.label + ': number of fans', Array.from({ length: r.max + 1 }, (_, i) => [i, i]), countOf(r, lay), (n, v) => { n.counts = { ...(n.counts || {}), [r.key]: +v }; })))));

  // whether one placed fan is on the AIO's radiator: only a fan of the radiator's side can be
  const onAio = (id, on, slot) => edit((n) => { for (const p of n.fans[id] || []) if (p.slot === slot) p.aio = on; });
  const aioSwitch = (on, label, run) => h('button', { class: 'switch' + (on ? ' on' : ''), role: 'switch', 'aria-checked': on, 'aria-label': label, onclick: () => run(!on) });
  const ui = { drag: null, hover: null };
  const fxs = lay.frontRight ? -1 : 1;
  const canvas = h('canvas', { class: 'caseview', role: 'img', 'aria-label': 'The case in 3D, with the places for its fans. Drag a fan onto a place.' });
  const overlay = h('canvas', { class: 'caseover' });
  // the fan that was clicked: a small box at the top right of the view, to turn it round or take it out
  const chosen = layoutSelected && placed.get(layoutSelected);
  const popup = chosen ? h('div', { class: 'fanpop' },
    h('div', { class: 'fphead' }, h('span', { class: 'dotn', style: { background: TINTS[headers.indexOf(chosen.header) % TINTS.length] } }, String(headers.indexOf(chosen.header) + 1)), fanLabel(chosen.header),
      h('button', { class: 'x', title: 'Close', 'aria-label': 'Close', onclick: () => { layoutSelected = null; render(true); } }, icon('close'))),
    h('div', { class: 'fpflow' }, chosen.p.flow === 'intake' ? 'Takes air in' : 'Sends air out'),
    lay.radiator && layoutSelected[0] === lay.radiator[0] && h('div', { class: 'fpaio' }, h('span', null, "On the AIO's radiator"), aioSwitch(!!chosen.p.aio, "This fan is on the AIO's radiator", (on) => onAio(chosen.header.id, on, layoutSelected))),
    h('div', { class: 'fpbtns' },
      h('button', { class: 'btn small', onclick: () => edit((n) => { const p = n.fans[chosen.header.id].find((q) => q.slot === layoutSelected); p.flow = p.flow === 'intake' ? 'exhaust' : 'intake'; }) }, 'Turn around'),
      h('button', { class: 'btn small', onclick: () => { const id = layoutSelected; layoutSelected = null; edit((n) => { n.fans[chosen.header.id] = n.fans[chosen.header.id].filter((p) => p.slot !== id); if (!n.fans[chosen.header.id].length) delete n.fans[chosen.header.id]; }); } }, 'Take it out'))) : null;
  // where to look from: one click turns the case to the side, the front, the top...
  const looks = [['Default', fxs * 0.62, 0.3], ['Window side', 0, 0.05], ['Other side', Math.PI, 0.05], ['Front', fxs * Math.PI / 2, 0.05], ['Rear', -fxs * Math.PI / 2, 0.05], ['Top', 0, 1.35]];
  if (view.yaw === null) view.yaw = looks[0][1];
  const lookbar = h('div', { class: 'lookbar' }, looks.map(([name, yaw, pitch]) => h('button', { class: 'btn small', onclick: () => { view.yaw = yaw; view.pitch = pitch; scene.render(); } }, name)));
  const stage = h('div', { class: 'stage' }, canvas, overlay, lookbar, popup);
  const scene = layoutView(canvas, overlay, cs, lay, headers, placed, ui);
  const redraw = () => requestAnimationFrame(() => scene.render());
  const local2 = (ev) => { const r = canvas.getBoundingClientRect(); return [ev.clientX - r.left, ev.clientY - r.top]; };
  let ghost = null;
  const tray = h('div', { class: 'tray' });

  // a fan being dragged, from the tray (header) or from a place (from)
  const begin = (ev, fan) => {
    ev.preventDefault();
    ui.drag = fan;
    ghost = h('div', { class: 'ghost', style: { borderColor: TINTS[headers.indexOf(fan.header) % TINTS.length] } }, String(headers.indexOf(fan.header) + 1));
    document.body.append(ghost);
    const move = (e) => {
      ghost.style.left = e.clientX + 'px'; ghost.style.top = e.clientY + 'px';
      const [x, y] = local2(e);
      const near = scene.nearest(x, y);
      const free = near && !placed.has(near.slot.id);
      ui.hover = free ? near.slot.id : null;
      redraw();
    };
    const up = () => {
      window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up);
      ghost.remove(); ghost = null;
      const target = cs.slots.find((s) => s.id === ui.hover);
      ui.drag = null; ui.hover = null;
      if (target) {
        edit((n) => { (n.fans[fan.header.id] = n.fans[fan.header.id] || []).push({ face: target.face, flow: target.flow, angle: target.angle, x: target.x, y: target.y, slot: target.id, aio: !!lay.radiator && target.id[0] === lay.radiator[0] }); });
        layoutSelected = target.id;
      }
      redraw();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    move(ev);
  };
  // the mouse on the case: a click picks a placed fan, a drag turns the case
  canvas.addEventListener('pointerdown', (ev) => {
    const [x, y] = local2(ev);
    const near = scene.nearest(x, y);
    const here = near && placed.get(near.slot.id);
    // a placed fan is not lifted again (take it out to move it)
    ev.preventDefault();
    let last = [ev.clientX, ev.clientY], moved = false;
    canvas.setPointerCapture(ev.pointerId);
    const turn = (e) => { moved = moved || Math.hypot(e.clientX - ev.clientX, e.clientY - ev.clientY) > 4; view.yaw += (e.clientX - last[0]) * 0.008; view.pitch = Math.max(-0.2, Math.min(1.35, view.pitch + (e.clientY - last[1]) * 0.006)); last = [e.clientX, e.clientY]; redraw(); };
    const stop = () => {
      canvas.removeEventListener('pointermove', turn); canvas.removeEventListener('pointerup', stop);
      if (!moved && here) { layoutSelected = layoutSelected === near.slot.id ? null : near.slot.id; render(true); }
    };
    canvas.addEventListener('pointermove', turn); canvas.addEventListener('pointerup', stop);
  });
  sec.append(stage);
  // what the way the fans face says about the airflow, with the one click that follows it
  const advice = S.layout.advice || [];
  if (advice.length) {
    const flipAt = (slot) => edit((n) => { for (const l of Object.values(n.fans)) for (const p of l) if (p.slot === slot) p.flow = p.flow === 'intake' ? 'exhaust' : 'intake'; });
    sec.append(h('div', { class: 'advice' }, h('div', { class: 'plabel' }, 'Airflow'), advice.map((a) => h('div', { class: 'advrow' }, h('span', null, a.text), a.slot ? h('button', { class: 'btn small', onclick: () => flipAt(a.slot) }, 'Turn around') : null))));
  }

  // every fan stays listed, those that are all in the case too
  for (const { hd, left } of toPlace) {
    tray.append(h('div', { class: 'chipfan' + (left ? '' : ' done'), title: left ? 'Drag it onto a place' : 'All in the case: click one there to take it out', onpointerdown: left ? (ev) => begin(ev, { header: hd }) : null },
      h('span', { class: 'dotn', style: { background: TINTS[headers.indexOf(hd) % TINTS.length] } }, String(headers.indexOf(hd) + 1)), fanName(hd), h('span', { class: 'xn' }, left ? `${left} of ${hd.count} left` : hd.count > 1 ? `all ${hd.count} placed` : 'placed')));
  }
  sec.append(h('div', { class: 'traywrap' }, h('h3', null, 'Fans to place'), tray));
  requestAnimationFrame(() => requestAnimationFrame(() => scene.render()));
  window.addEventListener('resize', redraw, { once: true });
  return sec;
}

function fansPage(root) {
  const L = livePage(root);
  const S = state;
  const fanItem = (f) => ({ ref: reading(h('span', { class: 'fanlabel' }, fanDot(f), fanLabel(f)), fanFmt(f), fanActions(f)), fan: f.id });
  const zones = [['Case and processor', 'case'], ['Cooling', 'cooler'], ['Graphics card', 'gpu']].map(([title, zone]) => [title, S.fans.filter((f) => f.zone === zone).map(fanItem)]);
  for (const [, items] of zones) L.live.push(...items);
  const pbar = profileBar();
  root.append(...[driverCard(), pbar && pbar.el, boardCard(), ...zones.map(([title, items]) => (items.length ? section(title, items.map((i) => i.ref)) : null)), !S.fans.length && !S.board.note ? emptyCard('No fan', 'No fan Nordath Control can read was found.') : null, layoutSection()].filter(Boolean));
  return () => {
    if (pbar) pbar.update();
    patchLive(L.live);
  };
}

function processorPage(root) {
  const L = livePage(root);
  const S = state;
  const threads = S.sensors.filter((s) => s.id.startsWith('cpu-thread'));
  const clocks = S.sensors.filter((s) => /^cpu-core\d+-mhz$/.test(s.id) || s.id === 'cpu-clock-max');
  const temps = S.sensors.filter((s) => s.id === 'cpu-temp' || (s.group === 'Processor' && s.kind === 'temp'));
  const power = S.sensors.filter((s) => s.id === 'cpu-power');
  const name = S.sensors.find((s) => s.id === 'cpu-load');
  root.append(...[
    L.hero(L.by('cpu-load'), 'Utilization'),
    threads.length ? heading('Threads') : null,
    L.heroes(threads.map((s) => L.hero(s, s.name, true)), true),
    L.rows('Temperature and power', [...temps, ...power], (s) => (s.kind === 'temp' ? 'Temperature' : 'Power')),
    L.rows('Speed', clocks, (s) => (s.id === 'cpu-clock-max' ? 'Fastest core' : s.name)),
    L.facts('Processor', 'Processor'),
  ].filter(Boolean));
  void name;
  return () => patchLive(L.live);
}

function graphicsPage(root) {
  const L = livePage(root);
  const S = state;
  const card = S.sensors.find((s) => /^gpu\d+-temp$/.test(s.id));
  const prefix = card ? card.id.replace('-temp', '') : null;
  const mine = (suffix) => (prefix ? L.by(prefix + '-' + suffix) : null);
  const engines = ['gpu-engine-3d', 'gpu-engine-copy', 'gpu-engine-encode', 'gpu-engine-decode'].map(L.by);
  const group = card ? card.group : null;
  root.append(...[
    L.heroes([L.hero(engines[0], '3D'), L.hero(engines[1], 'Copy'), L.hero(engines[2], 'Video encode'), L.hero(engines[3], 'Video decode')]),
    L.rows('Memory', [mine('vram-used'), L.by('gpu-shared-used')].filter(Boolean), (s) => (s.id === 'gpu-shared-used' ? 'Shared memory used' : 'Dedicated memory used')),
    L.rows('Temperature, load and power', [mine('temp'), mine('load'), mine('power'), mine('memory-temp')].filter(Boolean), (s) => ({ temp: 'Temperature', load: 'Utilization', power: 'Power', 'memory-temp': 'Memory temperature' })[s.id.replace(/^gpu\d+-/, '')]),
    L.rows('Clocks', [mine('clock'), mine('memory-clock')].filter(Boolean), (s) => (s.id.endsWith('memory-clock') ? 'Memory clock' : 'Graphics clock')),
    group ? L.facts('Graphics card', group) : null,
    !card ? emptyCard('No graphics card', 'No NVIDIA or AMD card was found through its driver.') : null,
  ].filter(Boolean));
  return () => patchLive(L.live);
}

function memoryPage(root) {
  const L = livePage(root);
  root.append(...[
    L.hero(L.by('ram-used'), 'Memory in use'),
    L.rows('Composition', ['ram-load', 'mem-committed', 'mem-cached', 'mem-paged', 'mem-nonpaged'].map(L.by), (s) => (s.id === 'ram-load' ? 'Load' : s.name)),
    L.facts('Memory', 'Memory'),
  ].filter(Boolean));
  return () => patchLive(L.live);
}

function storagePage(root) {
  const L = livePage(root);
  const S = state;
  root.append(...[
    L.heroes([L.hero(L.by('disk-active'), 'Active time'), L.hero(L.by('disk-response'), 'Response time')]),
    L.heroes([L.hero(L.by('disk-read'), 'Read speed'), L.hero(L.by('disk-write'), 'Write speed')]),
  ].filter(Boolean));
  const groups = [...new Set(S.facts.map((f) => f.group).filter((g) => /^Drive \d+:/.test(g)))];
  for (const g of groups) {
    const n = g.match(/^Drive (\d+):/)[1];
    const temp = L.by('drive' + n + '-temp');
    const name = g.replace(/^Drive \d+: /, '');
    const vols = (S.facts.find((f) => f.group === g && f.label === 'Volumes') || { value: '' }).value.split(' ').filter(Boolean);
    const space = vols.map((v) => L.by('disk-' + v[0]));
    root.append(...[
      temp ? L.rows(name, [temp, ...space.filter(Boolean)], (s) => (s.kind === 'temp' ? 'Temperature' : s.name + ' space used')) : space.some(Boolean) ? L.rows(name, space.filter(Boolean), (s) => s.name + ' space used') : null,
      L.facts(name + ' details', g),
    ].filter(Boolean));
  }
  return () => patchLive(L.live);
}

function networkPage(root) {
  const L = livePage(root);
  root.append(...[
    L.heroes([L.hero(L.by('net-down'), 'Receive'), L.hero(L.by('net-up'), 'Send')]),
    L.facts('Adapter', 'Network'),
  ].filter(Boolean));
  if (!L.by('net-down')) root.append(emptyCard('No network', 'No network adapter is up.'));
  return () => patchLive(L.live);
}

function boardPage(root) {
  const L = livePage(root);
  const S = state;
  root.append(...[
    L.rows('Temperature', S.sensors.filter((s) => s.group === 'Motherboard')),
    L.rows('Voltage', S.sensors.filter((s) => s.kind === 'volts')),
    L.rows('Power', S.sensors.filter((s) => s.kind === 'watts'), (s) => (s.id === 'total-power' ? 'Processor and graphics card' : readingName(s))),
    L.rows('Battery', S.sensors.filter((s) => s.group === 'Battery')),
  ].filter(Boolean));
  return () => patchLive(L.live);
}

// ---------- the driver offer
function driverCard() {
  const d = state.driver;
  if (!d) return null;
  const text = {
    missing:
      "Reading the motherboard's fan headers, the liquid cooler's pump included, needs PawnIO, a signed driver that FanControl and LibreHardwareMonitor use too. Nordath Control downloads it from its author, checks it and installs it.",
    installing: 'Installing the driver...',
    restart: 'The driver is installed. Windows wants a restart before it works.',
    failed: 'The driver could not be installed.',
  }[d.state];
  return h(
    'div',
    { class: 'card' },
    h('div', { class: 'name' }, 'Motherboard fans and pump'),
    h('p', null, text),
    d.error ? h('p', { style: null, class: 'error' }, d.error) : null,
    d.state === 'missing' || d.state === 'failed'
      ? h('div', { class: 'field' }, h('button', { class: 'btn primary', onclick: () => api('/api/driver/install') }, 'Install the driver'))
      : null
  );
}

// the motherboard's chip: why its fans are not there, or the question to answer before a chip that was never tried is driven
function boardCard() {
  const b = state.board;
  const note = b.note ? h('div', { class: 'card' }, h('div', { class: 'name' }, 'Motherboard fans'), h('p', null, b.note)) : null;
  // what was never tried: the motherboard's chip, the controllers on USB, or both
  const untried = [...(b.untested ? b.chips : []), ...b.hubs];
  if (!untried.length) return note;
  const allow = (on) => api('/api/fans/allow', { allow: on });
  const ask = h('div', { class: 'card' }, h('div', { class: 'name' }, `Fans of the ${untried.join(' and the ')}`),
    h('p', null, b.allowed
      ? 'Nordath Control drives these fans, on your word. If one does not do what you ask, give them back.'
      : 'Its fans are read. Nordath Control knows how to drive them, but was never tried on a real one. If you let it, watch the speeds of the first minutes. If a pump is on one of the headers, say so in its Settings first.' + (b.hubs.length ? ' A USB controller without a mode of its own is left at 60% or more when Nordath Control ends.' : '')),
    h('div', { class: 'field' }, b.allowed
      ? h('button', { class: 'btn', onclick: () => allow(false) }, 'Give them back')
      : h('button', { class: 'btn primary', onclick: () => allow(true) }, 'Let it drive these fans')));
  return note ? h('div', null, note, ask) : ask;
}

// ---------- fans
function curvePercent(curve, t) {
  if (!curve.length) return 100;
  if (t <= curve[0][0]) return curve[0][1];
  if (t >= curve[curve.length - 1][0]) return curve[curve.length - 1][1];
  for (let i = 1; i < curve.length; i++) {
    const [t0, p0] = curve[i - 1], [t1, p1] = curve[i];
    if (t <= t1) return Math.round(p0 + (p1 - p0) * (t1 > t0 ? (t - t0) / (t1 - t0) : 1));
  }
  return curve[curve.length - 1][1];
}

function curveEditor(fan, setting, save) {
  const H = 220, L = 40, R = 12, T = 8, B = 26, TMIN = 20, TMAX = 100;
  let W = 700, pw = W - L - R;
  const ph = H - T - B;
  const x = (t) => L + ((t - TMIN) / (TMAX - TMIN)) * pw;
  const y = (p) => T + ph - (p / 100) * ph;
  const root = svg('svg', { class: 'curve', viewBox: `0 0 ${W} ${H}` });
  let nowT = null;
  const curve = setting.curve;
  const toData = (ev) => {
    const r = root.getBoundingClientRect();
    const px = ((ev.clientX - r.left) / r.width) * W, py = ((ev.clientY - r.top) / r.height) * H;
    return [TMIN + ((px - L) / pw) * (TMAX - TMIN), Math.max(0, Math.min(100, ((T + ph - py) / ph) * 100))];
  };
  const floor = fan.floor;
  let drag = -1;
  function draw() {
    // drawn at its real size, so that the points stay round
    W = Math.max(300, root.clientWidth || W);
    pw = W - L - R;
    root.setAttribute('viewBox', `0 0 ${W} ${H}`);
    root.replaceChildren();
    for (let t = 20; t <= 100; t += 10) {
      root.append(svg('line', { class: 'grid', x1: x(t), x2: x(t), y1: T, y2: T + ph }));
      const lab = svg('text', { x: x(t), y: H - 8, 'text-anchor': 'middle' });
      lab.textContent = t + '°';
      root.append(lab);
    }
    for (let p = 0; p <= 100; p += 25) {
      root.append(svg('line', { class: 'grid', x1: L, x2: L + pw, y1: y(p), y2: y(p) }));
      const lab = svg('text', { x: L - 6, y: y(p) + 4, 'text-anchor': 'end' });
      lab.textContent = p + '%';
      root.append(lab);
    }
    root.append(svg('rect', { class: 'hotzone', x: x(state.hot), y: T, width: L + pw - x(state.hot), height: ph }));
    const pts = [[TMIN, curve[0][1]], ...curve, [TMAX, curve[curve.length - 1][1]]];
    root.append(svg('polyline', { class: 'path', points: pts.map(([t, p]) => `${x(t)},${y(p)}`).join(' ') }));
    if (nowT != null) {
      const p = Math.max(floor, curvePercent(curve, nowT));
      const nx = x(Math.max(TMIN, Math.min(TMAX, nowT)));
      root.append(svg('line', { class: 'nowline', x1: nx, x2: nx, y1: T, y2: T + ph }), svg('circle', { class: 'nowdot', cx: nx, cy: y(p), r: 4.5 }));
    }
    curve.forEach(([t, p], i) => {
      const c = svg('circle', { class: 'pt', cx: x(t), cy: y(p), r: 6.5 });
      c.addEventListener('pointerdown', (ev) => {
        ev.stopPropagation();
        drag = i;
        root.setPointerCapture(ev.pointerId);
      });
      c.addEventListener('contextmenu', (ev) => {
        ev.preventDefault();
        if (curve.length > 2) {
          curve.splice(i, 1);
          draw();
          save();
        }
      });
      root.append(c);
    });
  }
  root.addEventListener('pointermove', (ev) => {
    if (drag < 0) return;
    const [t, p] = toData(ev);
    const lo = drag === 0 ? TMIN : curve[drag - 1][0] + 1;
    const hi = drag === curve.length - 1 ? TMAX : curve[drag + 1][0] - 1;
    curve[drag] = [Math.round(Math.max(lo, Math.min(Math.max(lo, hi), t))), Math.round(Math.max(floor, Math.min(100, p)))];
    draw();
    save();
  });
  const end = () => {
    if (drag >= 0) {
      drag = -1;
      save(true);
    }
  };
  root.addEventListener('pointerup', end);
  root.addEventListener('pointercancel', end);
  root.addEventListener('click', (ev) => {
    if (ev.target !== root && ev.target.classList.contains('pt')) return;
    const [t, p] = toData(ev);
    const tt = Math.round(t);
    if (tt < TMIN || tt > TMAX || curve.some((c) => Math.abs(c[0] - tt) < 2) || curve.length >= 12) return;
    curve.push([tt, Math.round(Math.max(floor, Math.min(100, p)))]);
    curve.sort((a, b) => a[0] - b[0]);
    draw();
    save(true);
  });
  draw();
  new ResizeObserver(() => { if (root.clientWidth && Math.abs(root.clientWidth - W) > 1) draw(); }).observe(root);
  return { el: root, setNow(t) { nowT = t; if (drag < 0) draw(); } };
}

function fanCard(fan) {
  const setting = JSON.parse(JSON.stringify(fan.setting));
  const send = throttle(() => api('/api/fan', { id: fan.id, setting }), 200);
  const save = (now) => (now ? api('/api/fan', { id: fan.id, setting }) : send());
  const now = h('span', { class: 'now' });
  const body = h('div');
  let editor = null;
  const card = h('div', { class: 'fancard' }, now, body);
  const tempSensors = state.sensors.filter((s) => s.kind === 'temp');

  function sourceSensor() {
    const id = setting.source || fan.defaultSource;
    return tempSensors.find((s) => s.id === id);
  }
  function build() {
    body.replaceChildren();
    editor = null;
    // most boards cannot say that a pump is on a header: a pump must never be slow
    if (fan.zone !== 'gpu' && (!fan.pump || fan.markedPump)) {
      const on = !!fan.markedPump;
      body.append(h('div', { class: 'field pumpfield' }, h('label', null, 'A pump is on this header'),
        h('button', { class: 'switch' + (on ? ' on' : ''), role: 'switch', 'aria-checked': on, 'aria-label': 'A pump is on this header', title: 'A pump never goes under 60%, and is not placed in the case', onclick: async () => {
          await api('/api/fan/pump', { id: fan.id, pump: !on });
          fan = { ...fan, markedPump: !on, pump: !on, floor: Math.max(fan.floor, on ? 0 : 60) };
          build();
        } })));
    }
    if (!fan.controllable) {
      body.append(h('p', null, 'This fan can be read but not driven.'));
      return;
    }
    // one curve for several fans: this fan can copy another's choice
    const others = state.fans.filter((f) => f.controllable && f.id !== fan.id && !f.setting.follow);
    const copy = h('select', { 'aria-label': 'Copy another fan' }, h('option', { value: '' }, 'Its own setting'));
    for (const o of others) copy.append(h('option', { value: o.id, selected: setting.follow === o.id }, 'Same as ' + o.name));
    copy.addEventListener('change', () => { setting.follow = copy.value || null; save(true); build(); });
    const leaderOfOthers = state.fans.some((f) => f.setting.follow === fan.id);
    if (others.length && !leaderOfOthers) body.append(h('div', { class: 'field' }, h('label', null, 'Use'), copy));
    if (leaderOfOthers) body.append(h('p', { class: 'note' }, 'Other fans copy this one: ' + state.fans.filter((f) => f.setting.follow === fan.id).map((f) => f.name).join(', ') + '.'));
    if (!fan.pump && fan.zone !== 'gpu') {
      const count = h('select', { 'aria-label': 'Fans on this header' }, [1, 2, 3, 4, 5, 6, 7, 8].map((n) => h('option', { value: n, selected: n === fan.count }, String(n))));
      count.addEventListener('change', () => api('/api/fan/count', { id: fan.id, count: +count.value }));
      body.append(h('div', { class: 'field' }, h('label', null, 'Fans on this header'), count),
        h('p', { class: 'note' }, 'Nordath Control cannot count them: a splitter reads as one fan. Smart adds each one to the noise, so a header with several fans that does little of the cooling is kept slower.'));
    }
    if (setting.follow) {
      const leader = state.fans.find((f) => f.id === setting.follow);
      body.append(h('p', null, `This fan does what ${leader ? leader.name : 'the other fan'} does, but never goes under its own minimum of ${fan.floor}%.`));
      body.append(testRow());
      refresh();
      return;
    }
    const tabs = h('div', { class: 'seg fit', role: 'group' });
    for (const [key, label] of [['auto', 'Auto'], ['fixed', 'Fixed'], ['curve', 'Curve'], ['smart', 'Smart']].filter(([k]) => k !== 'smart' || (state.smart.made || setting.mode === 'smart')))
      tabs.append(h('button', { class: setting.mode === key ? 'on' : '', 'aria-pressed': String(setting.mode === key), onclick: () => { setting.mode = key; save(true); build(); } }, label));
    body.append(tabs);
    if (setting.mode === 'auto') body.append(h('p', null, 'The device runs this fan on its own curve.'));
    if (setting.mode === 'smart') {
      body.append(h('p', null, fan.zone === 'gpu' ? 'The card runs its own fans while it is cool. Under load Nordath Control keeps them as slow as it can while the card stays around 75°C.' : state.smart.made
        ? "Nordath Control sets this fan as quietly as the processor's power allows (benchmark of " + state.smart.made + '). A short burst of work does not raise it.'
        : 'Run the benchmark on the Fans page first: until then the device runs this fan on its own curve.'));
      if (fan.pump) body.append(h('p', null, 'A pump never goes under ' + Math.max(fan.floor, state.smart.pumpFloor || 65) + '%.'));
    }
    if (setting.mode === 'fixed') {
      const v = h('span', { class: 'value' }, setting.fixed + '%');
      const r = h('input', { type: 'range', min: fan.floor, max: 100, value: Math.max(fan.floor, setting.fixed) });
      r.addEventListener('input', () => { setting.fixed = +r.value; v.textContent = r.value + '%'; save(); });
      r.addEventListener('change', () => save(true));
      body.append(h('div', { class: 'field' }, h('label', null, 'Speed'), r, v));
      if (fan.pump) body.append(h('p', null, 'A pump is never stopped.'));
    }
    if (setting.mode === 'curve') {
      const sel = h('select');
      for (const t of tempSensors) sel.append(h('option', { value: t.id, selected: sourceSensor() && sourceSensor().id === t.id }, `${t.group} ${t.name.toLowerCase()}`));
      sel.addEventListener('change', () => { setting.source = sel.value; save(true); refresh(); });
      body.append(h('div', { class: 'field' }, h('label', null, 'Follows'), sel));
      editor = curveEditor(fan, setting, save);
      body.append(editor.el, h('p', null, `Drag a point. Click the line to add one, right-click a point to remove it. Above ${state.hot}°C the fan runs at full speed.`));
    }
    body.append(testRow());
    refresh();
  }
  // checks that the fan turns at a speed: it runs at that speed for a few seconds, then its speed is read
  let verdict = null;
  function testRow() {
    const pct = h('select', { 'aria-label': 'Speed to test' });
    for (const p of [30, 50, 70, 100]) pct.append(h('option', { value: p, selected: p === 50 }, p + '%'));
    verdict = h('span', { class: 'verdict' });
    const go = h('button', { class: 'btn', onclick: () => api('/api/fan/test', { id: fan.id, percent: +pct.value }) }, 'Run the test');
    return h('div', { class: 'field testrow' }, h('label', null, 'Check'), pct, go, verdict);
  }
  function refresh() {
    const f = state.fans.find((x) => x.id === fan.id) || fan;
    now.textContent = [f.percent != null ? f.percent + '%' : null, f.rpm != null ? f.rpm + ' rpm' : null].filter(Boolean).join('  ·  ');
    if (editor) {
      const s = sourceSensor();
      editor.setNow(s ? s.value : null);
    }
    if (verdict) {
      const t = f.test;
      verdict.className = 'verdict' + (t && t.state === 'done' ? (t.ok ? ' ok' : ' bad') : '');
      verdict.textContent = !t ? '' : t.state === 'running' ? `Running at ${t.percent}%...` :
        t.ok ? `Turns at ${t.percent}%` + (t.rpm != null ? ': ' + t.rpm + ' rpm' : t.reported != null ? ': reports ' + t.reported + '%' : '') :
        `Does not turn at ${t.percent}%` + (t.rpm != null ? ' (' + t.rpm + ' rpm)' : '');
    }
  }
  build();
  return { el: card, refresh };
}

function emptyCard(title, text) {
  return h('div', { class: 'card' }, h('div', { class: 'name' }, title), h('p', null, text));
}

// ---------- lighting
const EFFECTS = [['static', 'Static'], ['breathing', 'Breathing'], ['strobe', 'Strobing'], ['cycle', 'Color Cycle'], ['rainbow', 'Rainbow'], ['starry', 'Starry night'], ['off', 'Dark (Off)']];
const NO_COLOR = ['off', 'rainbow', 'cycle'];
const hex = (c) => '#' + c.map((v) => v.toString(16).padStart(2, '0')).join('');
const rgb = (s) => [1, 3, 5].map((i) => parseInt(s.slice(i, i + 2), 16));

function paintSwatch(el, l) {
  if (l.effect === 'off') el.style.background = '#1b1b1b';
  else if (l.effect === 'rainbow' || l.effect === 'cycle') el.style.background = 'linear-gradient(90deg,#e33,#ec3,#3c5,#3ce,#53e,#e3c)';
  else {
    const k = 0.25 + (0.75 * l.brightness) / 100;
    el.style.background = hex(l.color.map((v) => Math.round(27 + (v - 27) * k)));
  }
}

const PRESETS = ['#ff2d2d', '#ff8a1f', '#ffd21f', '#37e02e', '#1fe0d0', '#2d6bff', '#8a2dff', '#ff2dc8', '#ffffff'];

// a light on the page: its swatch and what it is set to, kept in step with the program while it is not being changed here
function lightTile(zone) {
  const l = JSON.parse(JSON.stringify(zone.light));
  const sw = h('div', { class: 'swatch' });
  const st = h('div', { class: 'lstate' });
  let touched = 0;
  const show = () => {
    paintSwatch(sw, l);
    st.textContent = l.effect === 'off' ? 'Off' : [EFFECTS.find((e) => e[0] === l.effect)[1], NO_COLOR.includes(l.effect) ? null : hex(l.color).toUpperCase(), l.brightness + '%'].filter(Boolean).join(' · ');
  };
  show();
  const changed = () => { touched = Date.now(); show(); };
  const el = h('button', { class: 'light', onclick: () => openPanel('light:' + zone.id, zone.name, lightPanel(zone, l, changed)) }, sw, h('div', { class: 'ltext' }, h('div', { class: 'name' }, zone.name), st));
  return { el, update(now) {
    // an answer asked for before the last move would pull the colour back
    if (!now || Date.now() - touched < 2500 || (panel && panel.id === 'light:' + zone.id)) return;
    Object.assign(l, JSON.parse(JSON.stringify(now)));
    show();
  } };
}

// colours: the picker works in hue, saturation and value
function toHsv([r, g, b]) {
  r /= 255; g /= 255; b /= 255;
  const mx = Math.max(r, g, b), d = mx - Math.min(r, g, b);
  let hh = 0;
  if (d) hh = mx === r ? ((g - b) / d + 6) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [hh * 60, mx ? d / mx : 0, mx];
}
function fromHsv(hh, sat, v) {
  const f = (n) => { const k = (n + hh / 60) % 6; return v - v * sat * Math.max(0, Math.min(k, 4 - k, 1)); };
  return [f(5), f(3), f(1)].map((x) => Math.round(x * 255));
}

// the exact colour: a square (saturation across, brightness up), the hue, the hex code and red, green, blue
function colorPicker(initial, onPick) {
  let [hh, sat, val] = toHsv(initial);
  const area = h('div', { class: 'sv', tabindex: 0, role: 'slider', 'aria-label': 'Saturation and brightness' });
  const thumb = h('div', { class: 'thumb' });
  area.append(thumb);
  const hue = h('input', { type: 'range', min: 0, max: 359, value: Math.round(hh), class: 'hue', 'aria-label': 'Hue' });
  const code = h('input', { type: 'text', class: 'hex', maxlength: 7, spellcheck: false, 'aria-label': 'Hex colour' });
  const chans = ['R', 'G', 'B'].map((n) => h('input', { type: 'number', min: 0, max: 255, class: 'chan', 'aria-label': n }));
  const sync = (fromInputs) => {
    const c = fromHsv(hh, sat, val);
    area.style.setProperty('--hue', `hsl(${hh}, 100%, 50%)`);
    thumb.style.setProperty('left', sat * 100 + '%');
    thumb.style.setProperty('top', (1 - val) * 100 + '%');
    hue.value = Math.round(hh);
    if (fromInputs !== 'hex') code.value = hex(c);
    if (fromInputs !== 'chan') chans.forEach((el, i) => { el.value = c[i]; });
    return c;
  };
  const changed = (from) => onPick(sync(from));
  const drag = (ev) => {
    const r = area.getBoundingClientRect();
    sat = Math.min(1, Math.max(0, (ev.clientX - r.left) / r.width));
    val = 1 - Math.min(1, Math.max(0, (ev.clientY - r.top) / r.height));
    changed();
  };
  area.addEventListener('pointerdown', (ev) => { area.setPointerCapture(ev.pointerId); drag(ev); area.onpointermove = drag; });
  area.addEventListener('pointerup', () => { area.onpointermove = null; });
  area.addEventListener('keydown', (ev) => {
    const d = { ArrowLeft: [-0.02, 0], ArrowRight: [0.02, 0], ArrowUp: [0, 0.02], ArrowDown: [0, -0.02] }[ev.key];
    if (!d) return;
    ev.preventDefault();
    sat = Math.min(1, Math.max(0, sat + d[0]));
    val = Math.min(1, Math.max(0, val + d[1]));
    changed();
  });
  hue.addEventListener('input', () => { hh = +hue.value; changed(); });
  code.addEventListener('input', () => {
    if (/^#[0-9a-fA-F]{6}$/.test(code.value)) { [hh, sat, val] = toHsv(rgb(code.value)); changed('hex'); }
  });
  chans.forEach((el) => el.addEventListener('input', () => {
    const c = chans.map((x) => Math.min(255, Math.max(0, parseInt(x.value, 10) || 0)));
    [hh, sat, val] = toHsv(c);
    changed('chan');
  }));
  sync();
  const el = h('div', { class: 'picker' }, area, h('div', { class: 'huerow' }, hue), h('div', { class: 'codes' }, h('label', null, 'Hex', code), ...['R', 'G', 'B'].map((n, i) => h('label', null, n, chans[i]))));
  return { el, set(c) { [hh, sat, val] = toHsv(c); sync(); } };
}

// the pop-up of a light: Static, Effect or Off; then the colour (circles, then the exact colour) and the brightness
function lightPanel(zone, l, changed) {
  const send = throttle(() => api('/api/light', { id: zone.id, light: l }), 120);
  const big = h('div', { class: 'bigswatch' });
  const body = h('div');
  const el = h('div', { class: 'lightpanel' }, big, body);
  const apply = () => { paintSwatch(big, l); changed(); };
  let picker = null;
  let which = 'color'; // the colour the picker edits: the stars' or, for Starry night, the sky's
  const usesColor = () => !NO_COLOR.includes(l.effect);
  const mode = () => (l.effect === 'static' ? 'static' : l.effect === 'off' ? 'off' : 'effect');
  const setEffect = (k) => { l.effect = k; api('/api/light', { id: zone.id, light: l }); build(); apply(); };
  const pick = (c, fromPicker) => {
    l[which] = c;
    if (NO_COLOR.includes(l.effect)) { l.effect = 'static'; build(); }
    else {
      for (const b of body.querySelectorAll('.dot')) b.classList.toggle('on', b.dataset.c === hex(c));
      if (!fromPicker && picker) picker.set(c);
    }
    apply();
    send();
  };
  function build() {
    body.replaceChildren();
    const tabs = h('div', { class: 'seg', role: 'tablist' });
    for (const [k, label] of [['static', 'Static'], ['effect', 'Effect'], ['off', 'Off']])
      tabs.append(h('button', { class: mode() === k ? 'on' : '', role: 'tab', 'aria-selected': String(mode() === k), onclick: () => setEffect(k === 'effect' ? (mode() === 'effect' ? l.effect : 'breathing') : k) }, label));
    body.append(tabs);
    if (mode() === 'effect') {
      const list = h('div', { class: 'seg effects' });
      for (const [k, label] of EFFECTS.filter((e) => e[0] !== 'static' && e[0] !== 'off'))
        list.append(h('button', { class: l.effect === k ? 'on' : '', onclick: () => setEffect(k) }, label));
      body.append(list);
    }
    if (usesColor()) {
      if (l.effect === 'starry') {
        const two = h('div', { class: 'seg' });
        for (const [k, label] of [['color', 'Stars'], ['color2', 'Sky']])
          two.append(h('button', { class: which === k ? 'on' : '', onclick: () => { which = k; build(); } }, label));
        body.append(two);
      } else which = 'color';
      const row = h('div', { class: 'presets' });
      for (const p of PRESETS) {
        const d = h('button', { class: 'dot' + (hex(l[which]) === p ? ' on' : ''), 'data-c': p, title: p, 'aria-label': p, onclick: () => pick(rgb(p)) });
        d.style.setProperty('background', p);
        row.append(d);
      }
      body.append(row);
      picker = colorPicker(l[which], (c) => pick(c, true));
      body.append(picker.el);
    }
    if (l.effect !== 'off') {
      const v = h('span', { class: 'value' }, l.brightness + '%');
      const r = h('input', { type: 'range', min: 0, max: 100, value: l.brightness, 'aria-label': 'Brightness' });
      r.addEventListener('input', () => { l.brightness = +r.value; v.textContent = r.value + '%'; apply(); send(); });
      body.append(h('div', { class: 'field' }, h('label', null, 'Brightness'), r, v));
    }
    if (zone.match && usesColor()) body.append(matchPart(zone));
  }
  build();
  apply();
  return { el };
}

// the same colour does not look the same on every LED: each light can give a little less of its red, green or blue
let matchShown = false;
function matchPart(zone) {
  const m = zone.match;
  const send = throttle(() => api('/api/light/match', { id: zone.id, match: m }), 120);
  const rows = h('div', { hidden: !matchShown }, h('p', null, 'The colour code is the same, but each maker\'s LEDs show it their own way. If this light looks too red, too green or too blue beside the others, lower that one until they match. The code stays as it is.'),
    ...['Red', 'Green', 'Blue'].map((name, i) => {
      const v = h('span', { class: 'value' }, m[i] + '%'), r = h('input', { type: 'range', min: 20, max: 100, value: m[i], 'aria-label': name + ' this light gives' });
      r.addEventListener('input', () => { m[i] = +r.value; v.textContent = r.value + '%'; send(); });
      return h('div', { class: 'field' }, h('label', null, name), r, v);
    }));
  const b = h('button', { class: 'btn small', 'aria-expanded': String(matchShown), onclick: () => { matchShown = !matchShown; rows.hidden = !matchShown; b.setAttribute('aria-expanded', String(matchShown)); } }, 'Match it to the other lights');
  return h('div', { class: 'matchpart' }, b, rows);
}

function lightingPage(root) {
  const tiles = [];
  if (!state.lights.length) root.append(emptyCard('No lights', 'No light Nordath Control can drive was found.'));
  else {
    const same = state.sameLight;
    const tile = (zone, now) => { const t = lightTile(zone); tiles.push([t, now]); return t.el; };
    const own = (z) => () => state.lights.find((x) => x.id === z.id)?.light;
    const modes = h('div', { class: 'seg fit', role: 'group', 'aria-label': 'How the lights are set' }, [[true, 'One colour for all'], [false, 'Individual colours']].map(([v, name]) =>
      h('button', { class: same === v ? 'on' : '', 'aria-pressed': String(same === v), onclick: () => { if (same === v) return; state.sameLight = v; api('/api/light/same', { same: v }); render(); } }, name)));
    root.append(h('section', { class: 'section' }, h('h2', null, 'Lights'), modes,
      h('p', { class: 'note' }, same ? 'Every light has the same effect, colour and brightness, and so does one you add later.' : 'Each light has its own effect, colour and brightness. Click one to change it.'),
      same ? h('div', { class: 'lights' }, tile({ id: '*', name: 'Every light', light: state.everyLight || state.lights[0].light }, () => state.everyLight)) : null,
      same ? null : h('div', { class: 'lights' }, state.lights.map((z) => tile(z, own(z))))));
  }
  if (state.lights.length && state.sensors.some((s) => s.kind === 'temp')) root.append(followSection());
  if (state.lights.length) root.append(dangerSection(state.follow));
  if (state.notes.length)
    root.append(h('section', { class: 'section' }, h('h2', null, 'Seen, but not driven'), h('ul', { class: 'bullets' }, state.notes.map((n) => h('li', null, n)))));
  return () => { for (const [t, now] of tiles) t.update(now()); };
}

// lights that take their colour from a temperature
function followSection() {
  const F = state.follow;
  const temps = state.sensors.filter((s) => s.kind === 'temp');
  const r = F.rule || { sensor: (temps.find((s) => s.id === 'cpu-temp') || temps[0]).id, low: 40, high: 80, cool: [0, 0, 255], hot: [255, 0, 0] };
  const sensor = h('select', { 'aria-label': 'Temperature' }, temps.map((s) => h('option', { value: s.id, selected: s.id === r.sensor }, s.group + ' ' + s.name)));
  const low = h('input', { type: 'number', min: 10, max: 120, value: r.low, 'aria-label': 'Cool at' });
  const high = h('input', { type: 'number', min: 10, max: 120, value: r.high, 'aria-label': 'Hot at' });
  const cool = h('input', { type: 'color', value: hex(r.cool), 'aria-label': 'Cool colour' });
  const hot = h('input', { type: 'color', value: hex(r.hot), 'aria-label': 'Hot colour' });
  const rule = () => ({ sensor: sensor.value, low: +low.value, high: +high.value, cool: rgb(cool.value), hot: rgb(hot.value) });
  const send = (on) => api('/api/follow', { on, rule: rule() });
  const sw = h('button', { class: 'switch' + (F.on ? ' on' : ''), role: 'switch', 'aria-checked': F.on, 'aria-label': 'Lights follow a temperature', onclick: () => send(!F.on) });
  for (const el of [sensor, low, high, cool, hot]) el.addEventListener('change', () => { if (F.on) send(true); });
  return h('section', { class: 'section' }, h('h2', null, 'Follow a temperature', sw),
    h('p', { class: 'note' }, 'Every light takes its colour from a temperature: the cool colour at or under the first value, the hot colour at or over the second, a blend between. Turning this off gives the lights back to you.'),
    h('div', { class: 'field' }, h('label', null, 'Temperature'), sensor),
    h('div', { class: 'field' }, h('label', null, 'Cool at'), low, h('span', { class: 'value' }, '°C'), cool),
    h('div', { class: 'field' }, h('label', null, 'Hot at'), high, h('span', { class: 'value' }, '°C'), hot),
    F.on ? zoneRules(F) : null);
}

// one light can follow something else, or nothing
function zoneRules(F) {
  if (state.lights.length < 2) return null;
  const send = (zones) => api('/api/follow/zones', { zones, dangerRed: F.dangerRed });
  const pick = (z) => h('select', { 'aria-label': 'What ' + z.name + ' does', onchange: (e) => {
    const zones = { ...F.zones };
    if (e.target.value) zones[z.id] = e.target.value; else delete zones[z.id];
    send(zones);
  } }, [h('option', { value: '' }, 'Follows the temperature above'), h('option', { value: 'off', selected: F.zones[z.id] === 'off' }, 'Keeps its own colour'),
    ...F.presets.map((p) => h('option', { value: p.id, selected: F.zones[z.id] === p.id }, p.name))]);
  return h('div', { class: 'part' }, h('h3', null, 'Exceptions'),
    h('p', { class: 'note' }, 'Every light follows the temperature above. Choose here the ones that should do something else: keep their own colour, or follow another part with ready-made colours.'),
    h('div', { class: 'rules' }, state.lights.map((z) => h('div', { class: 'rule' }, h('span', null, z.name), pick(z)))));
}

// the lights go red and breathe while a warning lasts
function dangerSection(F) {
  const sw = h('button', { class: 'switch' + (F.dangerRed ? ' on' : ''), role: 'switch', 'aria-checked': F.dangerRed, 'aria-label': 'Red lights on a warning',
    onclick: () => api('/api/follow/zones', { zones: F.zones, dangerRed: !F.dangerRed }) });
  return h('section', { class: 'section' }, h('h2', null, 'Red on a warning', sw),
    h('p', { class: 'note' }, 'Every light turns red and breathes while a warning lasts (a danger temperature, a fan that stopped, a part that slows down from the heat), then goes back to what it was.'),
    h('div', { class: 'field' }, h('button', { class: 'btn', onclick: () => api('/api/danger/preview') }, 'Preview')));
}

// the brightness of the screens that answer on their cable (DDC/CI)
function screensPage(root) {
  if (!state.monitors.length) root.append(emptyCard('No screens', 'No screen that accepts its brightness over its cable (DDC/CI) was found.'));
  else root.append(screensSection());
  return () => {};
}

function screensSection() {
  const rows = state.monitors.map((m) => {
    const v = h('span', { class: 'value' }, m.percent + '%');
    const r = h('input', { type: 'range', min: 0, max: 100, value: m.percent, 'aria-label': 'Brightness of ' + m.name });
    const send = throttle(() => api('/api/monitor', { id: m.id, percent: +r.value }), 250);
    r.addEventListener('input', () => { v.textContent = r.value + '%'; send(); });
    return h('div', { class: 'field' }, h('label', null, m.name), r, v);
  });
  return h('section', { class: 'section' }, h('h2', null, 'Brightness'), rows);
}

// ---------- maintenance: is a part hotter than it used to be at the same load
function maintenancePage(root) {
  const mark = { ok: '✓', warn: '!', fail: '✕' };
  const word = { learning: 'Learning', steady: 'Steady', cooler: 'Cooler', hotter: 'Hotter', 'much-hotter': 'Much hotter' };
  const fanWord = { learning: 'Learning', steady: 'Steady', cooler: 'Faster', hotter: 'Slower', 'much-hotter': 'Much slower' };
  const tone = { learning: 'ok', steady: 'ok', cooler: 'ok', hotter: 'warn', 'much-hotter': 'fail' };
  root.append(h('section', { class: 'section' },
    h('p', { class: 'note' }, 'Nordath Control keeps one small summary a day for a year and compares the last week with what is older than two weeks.')));
  for (const i of state.upkeep)
    root.append(h('div', { class: 'dev roomy check ' + tone[i.verdict] }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, i.verdict === 'learning' ? '·' : mark[tone[i.verdict]]),
      h('div', { class: 'meta' }, h('div', { class: 'n' }, i.key.startsWith('fan:') ? `${i.name}: ${fanWord[i.verdict]}${i.delta != null ? ` (${i.delta > 0 ? '+' : ''}${Math.round(i.delta)}% rpm at the same speed)` : ''}` : `${i.name}: ${word[i.verdict]}${i.delta != null ? ` (${i.delta > 0 ? '+' : ''}${i.delta}°C)` : ''}`), h('div', { class: 's' }, i.text))));
  const drives = state.power.drives;
  root.append(h('section', { class: 'section' }, h('h2', null, 'Drives'),
    h('p', { class: 'note' }, 'How healthy each drive says it is: Windows\' verdict, how much of an SSD\'s life is used, and errors the drive could not correct. Asked once an hour.')));
  if (!drives.length) root.append(h('p', { class: 'note' }, 'Windows has not answered yet, or this PC does not tell. Give it a minute after the start.'));
  for (const d of drives)
    root.append(h('div', { class: 'dev roomy check ' + d.tone }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, mark[d.tone]),
      h('div', { class: 'meta' }, h('div', { class: 'n' }, d.name + (d.kind ? ' (' + d.kind + ')' : '')), h('div', { class: 's' }, d.text))));
  return () => {};
}

// ---------- updates: the drivers and the BIOS
let updatesAll = false; // whether what is up to date is listed too
const JOB = {
  restore: 'Making a restore point, to go back to if something goes wrong...', downloading: 'Downloading from the maker...', checking: 'Checking the file and who signed it...',
  installing: 'Installing. The device may stop for a few seconds.', setup: 'The setup of the maker is open: follow it there.',
};
function askInstall(i) {
  const what = i.action === 'setup'
    ? `Nordath Control downloads the package from ${i.source}, checks it, and opens the setup of its maker, which you follow yourself.`
    : i.source === 'Windows Update' ? 'Windows downloads and installs this driver itself.' : `Nordath Control downloads the driver from ${i.source}, checks it, and Windows installs it.`;
  const effect = { Network: ' The connection stops for a few seconds.', 'Wi-Fi': ' The connection stops for a few seconds.', Bluetooth: ' Bluetooth devices disconnect for a few seconds.', Graphics: ' The screen may go black for a moment.', Audio: ' The sound stops for a moment.' }[i.kind] || '';
  local = {
    title: `Install ${i.latest ? i.name + ' ' + i.latest : i.name}?`,
    text: `${what} Windows makes a restore point first.${effect}`,
    buttons: [{ label: 'Cancel' }, { label: i.action === 'setup' ? 'Download and open' : 'Install', primary: true, run: () => api('/api/updates/install', { id: i.id }) }],
  };
  renderOverlay();
}
function updatesPage(root) {
  const U = state.updates, job = U.job;
  const running = job && !['ask', 'done', 'failed'].includes(job.stage);
  const busy = U.checking || running;
  const waiting = U.items.filter((i) => i.standing === 'newer').length;
  root.append(h('section', { class: 'section' },
    h('div', { class: 'field' }, h('button', { class: 'btn' + (U.checked ? '' : ' primary'), disabled: busy || !U.available, onclick: () => api('/api/updates/check') }, U.checking ? 'Looking...' : U.checked ? 'Look again' : 'Look for updates'),
      U.checking ? h('span', { class: 'note inline' }, 'Windows Update can take a minute.') : null),
    h('p', { class: 'note' }, 'Nordath Control looks only when you ask. The makers are then told which part they are asked about: ASUS the model of the motherboard, NVIDIA the model of the card. Windows Update is asked too, on any PC.'),
    U.available ? null : h('p', { class: 'note' }, 'Updates can only be looked for on Windows.')));
  // what an install is doing is said on the line of the update itself
  let bar = null;
  const jobParts = (item) => {
    const line = (...c) => h('div', { class: 's', role: 'status' }, ...c);
    const dismiss = (label) => h('button', { class: 'btn small', onclick: () => api('/api/updates/dismiss') }, label);
    if (running) {
      if (job.stage === 'downloading') bar = h('i');
      return [line(JOB[job.stage]), bar && h('div', { class: 'progress' }, bar),
        ['restore', 'downloading', 'checking'].includes(job.stage) ? h('div', { class: 'field' }, h('button', { class: 'btn small', onclick: () => api('/api/updates/cancel') }, 'Cancel')) : null];
    }
    if (job.stage === 'ask')
      return [line(`Windows could not make a restore point. It says: ${job.text}. System Protection is often off: turn it on in Windows (search for "Create a restore point"), then try again. Without one, a driver that goes wrong has to be put back by hand in the Device Manager.`),
        h('div', { class: 'field' }, dismiss('Cancel'), item ? h('button', { class: 'btn small', onclick: () => api('/api/updates/install', { id: item.id }) }, 'Try again') : null,
          item ? h('button', { class: 'btn small danger', onclick: () => api('/api/updates/install', { id: item.id, withoutRestorePoint: true }) }, 'Install without one') : null)];
    return [line((job.stage === 'done' ? (job.restart ? 'Restart Windows to finish. ' : '') : 'Not installed. ') + job.text), h('div', { class: 'field' }, dismiss('Close'))];
  };
  const jobItem = job && U.checked && !U.checking ? U.items.find((i) => i.id === job.item) : null;
  if (job && !jobItem) root.append(h('div', { class: 'dev roomy' }, h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Last update'), ...jobParts(null))));
  for (const p of U.problems) root.append(h('div', { class: 'dev roomy check warn' }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, '!'), h('div', { class: 'meta' }, h('div', { class: 's' }, p))));
  if (U.checked && !U.checking) {
    const mark = { newer: ['warn', '↑'], current: ['ok', '✓'], unknown: ['', '·'] };
    const row = (i) => {
      const [tone, sign] = mark[i.standing];
      const versions = i.standing === 'newer' && i.installed ? `${i.installed} installed, ${i.latest} available`
        : i.standing === 'current' ? `${i.installed}, up to date` : [i.installed && `${i.installed} installed`, i.latest && `${i.latest} offered`].filter(Boolean).join(', ');
      const about = [i.source, i.date && 'released ' + i.date, i.standing !== 'current' && i.size].filter(Boolean).join(' - ');
      const act = i.action === 'page' ? h('a', { class: 'btn small', href: i.page, target: '_blank', rel: 'noopener noreferrer' }, 'Open its page', icon('out'))
        : i.standing === 'current' || i === jobItem ? null
        : h('button', { class: 'btn small' + (i.standing === 'newer' ? ' primary' : ''), disabled: busy, 'aria-label': 'Install ' + i.name, onclick: () => askInstall(i) }, 'Install');
      return h('div', { class: 'dev roomy check ' + tone }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, sign),
        h('div', { class: 'meta' }, h('div', { class: 'n' }, `${i.kind}: ${i.name}`), versions ? h('div', { class: 's' }, versions) : null, h('div', { class: 's' }, about), i.note ? h('div', { class: 's' }, i.note) : null, ...(i === jobItem ? jobParts(i) : [])),
        act && h('div', { class: 'actions' }, act));
    };
    const current = U.items.filter((i) => i.standing === 'current' && i !== jobItem);
    root.append(h('section', { class: 'section' }, h('h2', null, waiting ? `${waiting} update${waiting === 1 ? '' : 's'} available` : 'Nothing newer was found'),
      h('p', { class: 'note' }, `${U.asus ? 'ASUS often lists a version later than the maker of the part, and tests it on this motherboard.' : 'The maker of this motherboard does not let a program read its list: Windows Update has most drivers, and the page of the maker has the rest.'} A driver that works well does not have to be replaced.`)));
    // the one just installed keeps its place until its message is closed
    for (const i of U.items.filter((x) => x.standing !== 'current' || x === jobItem)) root.append(row(i));
    if (current.length) {
      root.append(h('div', { class: 'field' }, h('button', { class: 'btn', 'aria-expanded': String(updatesAll), onclick: () => { updatesAll = !updatesAll; render(); } }, updatesAll ? 'Hide what is up to date' : `Show what is up to date (${current.length})`)));
      if (updatesAll) for (const i of current) root.append(row(i));
    }
  }
  return () => { if (bar && state.updates.job) bar.style.width = Math.round(state.updates.job.progress * 100) + '%'; };
}

// ---------- power: what the PC draws, what it costs, what keeps it from resting
const kwh = (v) => (v < 10 ? v.toFixed(2) : v.toFixed(1)) + ' kWh';
function powerPage(root) {
  const P = state.power;
  const money = (v) => (v == null ? '' : ' - ' + P.currency + v.toFixed(2));
  const stat = (label, v, cost) => h('div', { class: 'card' }, h('div', { class: 'name' }, label), h('div', { class: 'now' }, kwh(v) + money(cost)));
  const price = h('input', { type: 'number', min: 0, max: 100, step: 0.01, value: P.price || '', placeholder: '0.00', 'aria-label': 'Price of a kilowatt-hour' });
  const cur = h('input', { type: 'text', maxlength: 4, value: P.currency, 'aria-label': 'Currency sign', class: 'short' });
  const save = () => api('/api/price', { price: +price.value || 0, currency: cur.value });
  price.addEventListener('change', save); cur.addEventListener('change', save);
  const W = 640, H = 150, L = 8, B = 22, n = P.days.length, max = Math.max(0.05, ...P.days.map((d) => d.kwh));
  const bw = (W - L * 2) / n;
  const chart = svg('svg', { class: 'benchchart', viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': 'Energy used each of the last 30 days' });
  P.days.forEach((d, i) => {
    const hgt = (d.kwh / max) * (H - B - 12);
    chart.append(svg('rect', { x: L + i * bw + 1, y: H - B - hgt, width: Math.max(1, bw - 2), height: hgt, fill: i === n - 1 ? '#5b7cff' : '#6d7079' }));
  });
  const label = (x, anchor, t) => { const el = svg('text', { class: 'ax', x, y: H - 6, 'text-anchor': anchor }); el.textContent = t; return el; };
  chart.append(label(L, 'start', '30 days ago'), label(W - L, 'end', 'today'), label(W / 2, 'middle', 'most in a day: ' + kwh(max)));
  root.append(h('section', { class: 'section' },
    h('p', { class: 'note' }, 'The power the processor and the graphics card report, added up over time. Screens, drives and fans are not counted, so a wall meter will read more. Kept one figure a day for a year.'),
    h('div', { class: 'statrow' }, stat('Today', P.todayKwh, P.todayCost), stat('Last 7 days', P.weekKwh, P.weekCost), stat('Last 30 days', P.monthKwh, P.monthCost)), chart,
    h('div', { class: 'field' }, h('label', null, 'Price of a kilowatt-hour'), price, cur)));
  const mark = { ok: '✓', warn: '!', fail: '✕' };
  root.append(h('section', { class: 'section' }, h('h2', null, 'What keeps the PC from resting')));
  const rows = [...P.findings];
  const on = state.usb.devices.filter((d) => !d.blocked).length;
  if (state.usb.loaded && on) rows.push({ tone: 'ok', title: `${on} USB device${on === 1 ? '' : 's'} connected and on`, text: 'Each one draws a little, and a device that wakes the PC from sleep can keep it from resting. Switch off what you do not use on the USB devices page.' });
  if (P.uptime != null) rows.push({ tone: 'ok', title: 'On for ' + (P.uptime >= 86400 ? Math.floor(P.uptime / 86400) + ' days ' : '') + Math.floor((P.uptime % 86400) / 3600) + ' hours', text: 'Since Windows started. A restart now and then clears what programs leave running.' });
  for (const r of rows)
    root.append(h('div', { class: 'dev roomy check ' + r.tone }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, mark[r.tone]), h('div', { class: 'meta' }, h('div', { class: 'n' }, r.title), h('div', { class: 's' }, r.text))));
  if (P.startup.length)
    root.append(h('section', { class: 'section' }, h('h2', null, 'Starts with Windows'),
      ...P.startup.map((x) => h('div', { class: 'dev' }, h('div', { class: 'meta' }, h('div', { class: 'n' }, x.name), h('div', { class: 's' }, x.command))))));
  return () => {};
}

// ---------- self-check
function checkPage(root) {
  const c = state.check;
  const mark = { ok: '✓', warn: '!', fail: '✕' };
  const summary = { ok: 'Everything works.', warn: 'It works, with a few things to look at.', fail: 'Something needs your attention.' }[c.worst];
  root.append(h('div', { class: 'card checksum ' + c.worst }, h('div', { class: 'name' }, summary)));
  for (const i of c.items)
    root.append(h('div', { class: 'dev roomy check ' + i.status }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, mark[i.status]), h('div', { class: 'meta' }, h('div', { class: 'n' }, i.title), h('div', { class: 's' }, i.detail))));
  return () => {};
}

// ---------- MCP
function copyable(text, label) {
  const btn = h('button', { class: 'btn', onclick: async () => { try { await navigator.clipboard.writeText(text); btn.textContent = 'Copied'; setTimeout(() => { btn.textContent = label; }, 1500); } catch { btn.textContent = 'Select and copy it'; } } }, label);
  return btn;
}

function mcpPage(root) {
  const m = state.mcp;
  const url = `http://127.0.0.1:${location.port}/mcp`;
  const config = JSON.stringify({ mcpServers: { 'nordath-control': { type: 'http', url, headers: { Authorization: 'Bearer ' + m.key } } } }, null, 2);
  const cli = `claude mcp add --transport http nordath-control ${url} --header "Authorization: Bearer ${m.key}"`;
  const sw = h('button', { class: 'switch' + (m.enabled ? ' on' : ''), role: 'switch', 'aria-checked': m.enabled, 'aria-label': 'MCP server', onclick: () => api('/api/mcp', { enabled: !m.enabled }) });
  root.append(
    h('section', { class: 'section' }, h('h2', null, 'Server', sw),
      h('p', { class: 'note' }, m.enabled ? 'On. An assistant that has the key below can use Nordath Control while it is running.' : 'Off. Nothing can connect until you turn it on.')),
  );
  if (m.enabled) {
    root.append(
      h('section', { class: 'section' }, h('h2', null, 'Connect an assistant'),
        h('p', { class: 'note' }, 'In a terminal:'), h('pre', { class: 'code' }, cli), h('div', { class: 'actions inline' }, copyable(cli, 'Copy command')),
        h('p', { class: 'note' }, 'Or add this to an MCP configuration file:'), h('pre', { class: 'code' }, config), h('div', { class: 'actions inline' }, copyable(config, 'Copy configuration'))),
      h('section', { class: 'section' }, h('h2', null, 'Key'),
        h('p', { class: 'note' }, 'Whoever has this key can drive your fans and lights while this switch is on. It only works from this PC. Make a new one if it leaked: the old one stops working at once.'),
        h('pre', { class: 'code' }, m.key),
        h('div', { class: 'actions inline' }, copyable(m.key, 'Copy key'), h('button', { class: 'btn', onclick: () => api('/api/mcp', { newKey: true }) }, 'Make a new key'))),
    );
  }
  root.append(
    h('section', { class: 'section' }, h('h2', null, 'What an assistant can do'),
      h('ul', { class: 'bullets' },
        h('li', null, 'Read every sensor, fan and light.'),
        h('li', null, 'Set a fan: auto, a fixed speed, or a curve that follows a sensor.'),
        h('li', null, 'Set a light, or every light: effect, colour and brightness. Apply or save a scene.'),
        h('li', null, 'Read what a temperature, a power or a fan speed was over the last hours (why was it loud last night?).'),
        h('li', null, 'Run the Smart cooling benchmark, read the self-check, set a screen\'s brightness.'),
        h('li', null, 'Nordath Control keeps its own limits: a fan never goes under its floor, and a pump is never stopped.'),
        h('li', null, 'It cannot switch USB devices off, quit Nordath Control or update it.'))),
  );
  return () => {};
}

// ---------- settings
// a hard restart: the program ends and starts again; this page waits for it and loads itself
function askRestart() {
  local = {
    title: 'Restart Nordath Control?',
    text: 'Everything it drives is let go for a moment (the fans go back to their own curves), then opened again. This page loads itself when it is back.',
    buttons: [{ label: 'Cancel' }, { label: 'Restart', danger: true, run: async () => {
      restarting = true;
      await api('/api/restart');
      // an answer that is an error leaves the program running: the page does not go on waiting for it
      setTimeout(() => { if (!lost) restarting = false; }, 10000);
    } }],
  };
  renderOverlay();
}

function settingsPage(root) {
  const o = state.options;
  const row = (title, text, on, key) => {
    const sw = h('button', { class: 'switch' + (on ? ' on' : ''), role: 'switch', 'aria-checked': on, 'aria-label': title, onclick: () => api('/api/options', { [key]: !on }) });
    return h('div', { class: 'dev roomy' }, h('div', { class: 'meta' }, h('div', { class: 'n' }, title), h('div', { class: 's' }, text)), sw);
  };
  root.append(
    row('Start with Windows', 'Nordath Control starts in the tray when you log in, with the rights it needs, so that Smart cooling and your lights are in place without opening anything.', o.autostart, 'autostart'),
    row('Warnings', 'A Windows notification when the processor passes 90°C or the graphics card passes 88°C, or when a fan is asked to turn and does not, or when the processor or the card slows itself down from the heat. The tray icon always shows the temperatures when you rest the pointer on it.', o.alerts, 'alerts'),
  );
  root.append(h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Updates'),
      h('div', { class: 's' }, `You have version ${state.version}. Nordath Control looks at the releases only when you ask; nothing is downloaded or installed by itself.`)),
    h('button', { class: 'btn', onclick: () => api('/api/update/check') }, 'Check for updates')));
  // the case layout, the number of fans of each header and the benchmark, as a file to keep or to take to another PC
  const pick = h('input', { type: 'file', accept: '.json,application/json', hidden: true, onchange: async (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    if (!file) return;
    let said = 'That did not work.';
    try {
      const r = await fetch('/api/import', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: await file.text() });
      const v = await r.json().catch(() => ({}));
      said = r.ok ? v.said : v.error || said;
    } catch (err) { /* the message above stands */ }
    local = { title: 'Setup file', text: said, buttons: [{ label: 'OK' }] };
    renderOverlay();
  } });
  const save = async () => {
    const r = await fetch('/api/export');
    if (!r.ok) return showError('That did not work.');
    const a = h('a', { href: URL.createObjectURL(await r.blob()), download: 'nordath-control-setup.json' });
    document.body.append(a);
    a.click();
    a.remove();
  };
  root.append(h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Setup file'),
      h('div', { class: 's' }, 'Saves where your fans are in the case, how many fans each header has and the Smart benchmark in a file, to keep as a backup or to take to another PC. Loading a file takes only what fits this PC: its fan headers, and the benchmark only if it was made on a PC with the same headers.')),
    h('div', { class: 'actions' }, h('button', { class: 'btn', onclick: save }, 'Save to a file'), h('button', { class: 'btn', onclick: () => pick.click() }, 'Load a file'), pick)));
  root.append(remoteRow());
  root.append(h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Restart'),
      h('div', { class: 's' }, 'Stops Nordath Control completely and starts it again: the drivers, the lights, the sensors and the tray are opened anew, and the fans are back on their profile a few seconds later. Use it when a fan, a light or a sensor stops answering.')),
    h('button', { class: 'btn danger', onclick: askRestart }, 'Restart')));
  return () => {};
}

// the page for a phone on the same network: off until switched on, opened with a PIN, read only
function remoteRow() {
  const R = state.remote;
  const sw = h('button', { class: 'switch' + (R.on ? ' on' : ''), role: 'switch', 'aria-checked': R.on, 'aria-label': 'Remote view', onclick: () => api('/api/remote', { on: !R.on }) });
  const where = R.addresses.length ? `http://${R.addresses[0]}:${R.port}` : `http://<the address of this PC>:${R.port}`;
  return h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Remote view'),
      h('div', { class: 's' }, 'A page for a phone on your home network that shows the temperatures, the loads and the fans while you play. It only reads: it can change nothing. It is off until you switch it on, and it opens a port on your network only while it is on. The traffic is not encrypted, so use it only on a network you trust. Windows may ask to allow it through its firewall: allow it for private networks.'),
      R.on ? h('div', { class: 's' }, `Open ${where} on the phone and enter the PIN ${R.pin}. Five wrong PINs lock it for five minutes.`) : null),
    R.on ? h('button', { class: 'btn', onclick: () => api('/api/remote', { on: true, newPin: true }) }, 'New PIN') : null, sw);
}

// ---------- USB devices
function usbPage(root) {
  const usb = state.usb;
  const used = usb.categories.filter((c) => usb.devices.some((d) => d.category === c));
  if (!used.includes(usbTab)) usbTab = used[0] || usb.categories[0];
  const tabs = h('div', { class: 'seg fit', role: 'group' });
  for (const c of used) tabs.append(h('button', { class: c === usbTab ? 'on' : '', 'aria-pressed': String(c === usbTab), onclick: () => { usbTab = c; render(true); } }, c));
  const any = usb.devices.some((d) => d.blocked);
  root.append(h('div', { class: 'toolbar' }, tabs, h('button', { class: 'btn', disabled: !any, onclick: () => api('/api/usb/unblock-all') }, 'Unblock all')));
  if (!usb.loaded) root.append(emptyCard('Reading the devices...', ''));
  else if (!usb.devices.length) root.append(emptyCard('No USB devices', 'Nothing is plugged in.'));
  for (const d of usb.devices.filter((x) => x.category === usbTab)) {
    const sw = h('button', {
      class: 'switch' + (d.blocked ? '' : ' on'),
      role: 'switch',
      'aria-checked': !d.blocked,
      'aria-label': `${d.name} is ${d.blocked ? 'off' : 'on'}`,
      disabled: d.protected || d.working,
      title: d.protected ? 'A keyboard or a mouse is never turned off.' : d.blocked ? 'Off: click to turn back on' : 'On: click to turn off',
      onclick: () => toggle(d),
    });
    const sub = [d.manufacturer && !d.manufacturer.startsWith('(') ? d.manufacturer : null, d.protected ? 'Never turned off' : d.blocked && d.inputOnly ? 'Inputs off: it keeps its power and its lights' : d.blocked ? 'Off' : null].filter(Boolean).join('  ·  ');
    root.append(h('div', { class: 'dev' + (d.blocked ? ' blocked' : '') }, h('div', { class: 'meta' }, h('div', { class: 'n', title: d.name }, d.name), h('div', { class: 's' }, sub || ' ')), sw));
  }
  return () => {};
}

function toggle(d) {
  if (d.blocked || d.inputOnly) return void api('/api/usb', { id: d.id, blocked: !d.blocked });
  local = {
    title: `Turn off ${d.name}?`,
    text: "This device does not look like a controller. Turned off, it disappears for every application, power and all, until you turn it back on.",
    buttons: [{ label: 'Cancel' }, { label: 'Turn off', danger: true, run: () => api('/api/usb', { id: d.id, blocked: true }) }],
  };
  renderOverlay();
}

// ---------- the benchmark's pop-up: stays up for the whole run, with what is going on
function benchDialog() {
  const fmtTime = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  const stage = h('div', { class: 'bstage' });
  const bar = h('i');
  const barWrap = h('div', { class: 'progress' }, bar);
  const pct = h('div', { class: 'bpct' });
  const time = h('div', { class: 'btime' });
  const steps = h('ul', { class: 'bsteps' }, state.smart.steps.map((t) => h('li', null, t)));
  const stat = (label) => { const v = h('span', { class: 'v' }); return { el: h('div', { class: 'bstat' }, h('span', { class: 'l' }, label), v), v }; };
  const sTemp = stat('Processor'), sPower = stat('Power'), sLoad = stat('Load'), sFans = stat('Fans asked'), sBusy = stat('Test load');
  const gTemp = graph((v) => v.toFixed(0) + '°C'), gPower = graph((v) => v.toFixed(0) + ' W');
  const fansBox = h('div', { class: 'bfans' });
  const box = h('div', { class: 'dialog bench', role: 'dialog', 'aria-label': 'Smart cooling benchmark' },
    h('div', { class: 'phead' }, h('h3', null, 'Smart cooling benchmark'), h('button', { class: 'x', title: 'Hide this window (the benchmark goes on)', 'aria-label': 'Hide', onclick: () => { benchHidden = true; bench = null; renderOverlay(); } }, icon('close'))),
    stage, barWrap, h('div', { class: 'brow' }, pct, time),
    h('div', { class: 'bgrid' }, sTemp.el, sPower.el, sLoad.el, sFans.el, sBusy.el),
    h('div', { class: 'bgraphs' }, h('div', null, h('span', { class: 'l' }, 'Temperature'), gTemp.el), h('div', null, h('span', { class: 'l' }, 'Power'), gPower.el)),
    fansBox, steps,
    h('p', { class: 'bnote' }, 'The processor is fully loaded on purpose and the fans change speed. Please leave the PC alone; it takes a few minutes. The benchmark stops by itself if the processor gets too hot.'),
    h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/smart', { action: 'cancel' }) }, 'Stop the benchmark')));
  const val = (id) => state.sensors.find((s) => s.id === id);
  function update() {
    const r = state.smart.running;
    if (!r) return;
    stage.textContent = r.text;
    bar.style.setProperty('width', r.percent + '%');
    pct.textContent = r.percent + '%';
    const left = Math.max(0, state.smart.seconds - r.elapsed);
    time.textContent = `${fmtTime(r.elapsed)} elapsed · about ${Math.max(1, Math.round(left / 60))} min left`;
    [...steps.children].forEach((li, i) => { li.className = i < r.step ? 'done' : i === r.step ? 'now' : ''; li.dataset.p = i === r.step ? r.stepPercent + '%' : ''; });
    for (const [s, id] of [[sTemp, 'cpu-temp'], [sPower, 'cpu-power'], [sLoad, 'cpu-load']]) { const x = val(id); s.v.textContent = x ? x.text : '-'; }
    sFans.v.textContent = r.fans != null ? r.fans + '%' : '-';
    sBusy.v.textContent = r.load ? 'On' : 'Off';
    gTemp.draw(history.get('cpu-temp') || [], null);
    gPower.draw(history.get('cpu-power') || [], 'zero');
    fansBox.replaceChildren(...state.fans.filter((f) => f.controllable && f.zone !== 'gpu').map((f) => h('div', { class: 'bfan' }, h('span', { class: 'l' }, fanName(f)), h('span', { class: 'v' }, f.rpm != null ? f.rpm + ' rpm' : '-'))));
  }
  update();
  return { box, update };
}

// ---------- dialogs
// the general pop-up, in the middle of the screen: a fan's settings, a light's settings
function openPanel(id, title, content) {
  panel = {
    id,
    content,
    box: h('div', { class: 'dialog panel', role: 'dialog', 'aria-label': title }, h('div', { class: 'phead' }, h('h3', null, title), h('button', { class: 'x', 'aria-label': 'Close', onclick: closePanel }, icon('close'))), h('div', { class: 'pbody' }, content.el)),
  };
  renderOverlay();
}
function closePanel() {
  panel = null;
  renderOverlay();
}
let overlaySig = '';
let bench = null;
let benchHidden = false;
// a window over the page, as on the website: its title beside a cross (when it can be closed), its text, then its buttons
function dialog(title, close, ...body) {
  return h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
    h('div', { class: 'phead' }, h('h3', null, title), close && h('button', { class: 'x', 'aria-label': 'Close', onclick: close }, icon('close'))), ...body);
}
function renderOverlay() {
  const ov = $('#overlay');
  let box = null, sig = '';
  const m = state && state.usb.modal;
  if (gone) {
    box = dialog('Nordath Control has quit', null, h('p', null, 'You can close this window. Start Nordath Control again to bring it back.'));
    sig = 'gone';
  } else if (state && state.terms && !state.terms.accepted) {
    box = dialog('Before you start', null, ...state.terms.text.map((t) => h('p', null, t)),
      h('div', { class: 'buttons' }, h('button', { class: 'btn primary', onclick: () => api('/api/terms', { version: state.terms.version }) }, 'I understand and accept')));
    sig = 'terms';
  } else if (state && state.smart.running && !benchHidden) {
    if (!bench) bench = benchDialog();
    box = bench.box;
    sig = 'bench';
  } else if (m) {
    const u = state.usb.update || {};
    const tag = u.tag || '';
    const close = () => h('button', { class: 'btn', onclick: () => api('/api/update/dismiss') }, 'Close');
    if (m.stage === 'current') box = dialog('Nordath Control is up to date', () => api('/api/update/dismiss'), h('p', null, `You have the newest version, ${state.version}.`), h('div', { class: 'buttons' }, close()));
    else if (m.stage === 'unreachable') box = dialog("Can't check for updates", () => api('/api/update/dismiss'), h('p', null, 'GitHub could not be reached. Check your connection and try again.'), h('div', { class: 'buttons' }, close()));
    else if (m.stage === 'error') box = dialog('Update failed', () => api('/api/update/dismiss'), h('p', null, m.text), h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/page') }, 'Open the release page'), close()));
    else if (m.stage === 'busy') {
      const bar = h('i');
      bar.style.width = Math.round((m.progress || 0) * 100) + '%';
      box = dialog('Updating', null, h('p', null, m.text), h('div', { class: 'progress' }, bar), h('p', null, 'Please do not close Nordath Control.'), h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/cancel') }, 'Cancel')));
    } else
      box = dialog(`Nordath Control ${tag} is out`, () => api('/api/update/dismiss'), u.notes ? h('div', { class: 'notes' }, u.notes) : null, h('p', null, 'Nordath Control closes, puts the new version in its place and opens again. The devices you blocked stay blocked.'),
        h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/dismiss') }, 'Later'), h('button', { class: 'btn primary', disabled: !u.canInstall, onclick: () => api('/api/update/run') }, 'Update now')));
    sig = JSON.stringify(m);
  } else if (local) {
    box = dialog(local.title, () => { local = null; renderOverlay(); }, h('p', null, local.text),
      h('div', { class: 'buttons' }, local.buttons.map((b) => h('button', { class: 'btn' + (b.danger ? ' danger' : '') + (b.primary ? ' primary' : ''), onclick: () => { const run = b.run; local = null; renderOverlay(); if (run) run(); } }, b.label))));
    sig = 'local:' + local.title;
  } else if (panel) {
    box = panel.box;
    sig = 'panel:' + panel.id;
  }
  if (!(state && state.smart.running)) { bench = null; benchHidden = false; }
  if (sig === 'bench' && bench) bench.update();
  if (sig === overlaySig) return;
  overlaySig = sig;
  ov.replaceChildren(...(box ? [box] : []));
  ov.hidden = !box;
  if (box && !sig.startsWith('panel:')) { const first = box.querySelector('button:last-child'); if (first) first.focus(); }
}

// ---------- the loop
function signature() {
  const S = state;
  switch (page) {
    case 'fans': return (S.benchRuns || []).length + S.fans.map((f) => f.count).join('') + (fixedPercent(S.profiles.current) == null ? S.profiles.current : 'fixed') + S.profiles.own.join() + (S.smart.made || '') + !!S.smart.running + (S.smart.error || '') + (S.smart.blocked || '') + '|' + S.fans.map((f) => f.id + f.controllable + f.zone).join() + '|' + JSON.stringify(S.board) + S.gpuFans + (S.driver ? S.driver.state + (S.driver.error || '') : '') + JSON.stringify(S.layout.settings) + JSON.stringify(S.layout.advice) + layoutSelected;
    case 'dashboard': return S.sensors.map((s) => s.id).join() + '|' + (S.driver ? S.driver.state + (S.driver.error || '') : '');
    case 'processor': case 'graphics': case 'memory': case 'storage': case 'network': case 'board': return S.sensors.map((s) => s.id).join() + '|' + S.facts.map((f) => f.group + f.label).join();
    case 'lighting': return S.sameLight + '|' + S.lights.map((z) => z.id).join() + '|' + S.notes.join() + '|' + JSON.stringify(S.follow) + '|' + S.profiles.own.join() + S.sensors.filter((s) => s.kind === 'temp').length;
    case 'mcp': return S.mcp.enabled + S.mcp.key;
    case 'settings': return JSON.stringify(S.options) + JSON.stringify(S.remote);
    case 'check': return JSON.stringify(S.check);
    case 'updates': return JSON.stringify({ ...S.updates, job: S.updates.job && { ...S.updates.job, progress: 0 } }) + updatesAll;
    case 'maintenance': return JSON.stringify(S.upkeep) + JSON.stringify(S.power.drives);
    case 'power': return JSON.stringify(S.power) + S.usb.devices.length;
    case 'screens': return S.monitors.map((m) => m.id).join();
    default: return JSON.stringify(S.usb.devices) + usbTab + S.usb.loaded;
  }
}

function render(force) {
  if (!state) return;
  const p = PAGES.find((x) => x.id === page);
  $('#title').textContent = p.label;
  $('#sub').textContent = p.sub || '';
  $('#ver').textContent = 'Version ' + state.version;
  if (mounted.page !== page) {
    const crumb = $('#crumb');
    crumb.hidden = page === 'dashboard';
    crumb.replaceChildren(h('a', { href: '#dashboard' }, 'Dashboard'), icon('right'), h('span', { 'aria-current': 'page' }, p.label));
  }
  const err = state.error || state.usb.error;
  if (err) showError(err);
  const sig = page + '#' + signature();
  const root = $('#page');
  if (force || mounted.sig !== sig || mounted.page !== page) {
    const keep = $('main').scrollTop;
    root.replaceChildren();
    const box = h('div', { class: 'wrap' });
    root.append(box);
    const build = { dashboard, fans: fansPage, processor: processorPage, graphics: graphicsPage, memory: memoryPage, storage: storagePage, network: networkPage, board: boardPage, lighting: lightingPage, usb: usbPage, screens: screensPage, settings: settingsPage, updates: updatesPage, maintenance: maintenancePage, power: powerPage, check: checkPage, mcp: mcpPage }[page];
    mounted = { page, sig, update: build(box) };
    $('main').scrollTop = keep;
  }
  if (mounted.update) mounted.update();
  if (panel && panel.content.refresh) panel.content.refresh();
  renderOverlay();
}

async function poll() {
  let wait = document.hidden ? 5000 : 1500;
  try {
    // a request that hangs (the program ended under it) counts as no answer
    const ctl = new AbortController();
    const timer = setTimeout(() => ctl.abort(), 6000);
    const r = await fetch('/api/state', { signal: ctl.signal });
    clearTimeout(timer);
    if (r.status === 403 || r.status === 421) throw new Error('refused');
    state = await r.json();
    if (instance && state.instance !== instance) {
      // another run of the program: after an update this page is the old one, so it loads the new one
      if (updating) sessionStorage.setItem('nordath-updated', state.version);
      else if (restarting) sessionStorage.setItem('nordath-restarted', '1');
      location.reload();
      return;
    }
    instance = state.instance;
    if (state.usb.modal && state.usb.modal.stage === 'busy') updating = true;
    if (lost) {
      // Nordath Control is back (it was stopped and started again): the page goes on where it was
      lost = false;
      overlaySig = '';
      $('#overlay').hidden = true;
    }
    remember();
    if (!gone) render();
    if (sessionStorage.getItem('nordath-restarted')) {
      sessionStorage.removeItem('nordath-restarted');
      local = { title: 'Nordath Control restarted', text: 'The drivers, the lights, the sensors and the tray were opened anew.', buttons: [{ label: 'Close' }] };
      renderOverlay();
    }
    const updated = sessionStorage.getItem('nordath-updated');
    if (updated) {
      sessionStorage.removeItem('nordath-updated');
      local = { title: 'Nordath Control is updated', text: `You now have version ${updated}.`, buttons: [{ label: 'Close' }] };
      renderOverlay();
    }
  } catch (e) {
    if (!gone && !lost) {
      lost = true;
      overlaySig = '';
      $('#overlay').replaceChildren(restarting
        ? h('div', { class: 'dialog' }, h('h3', null, 'Nordath Control is restarting'), h('p', null, 'It starts again by itself and this page loads itself when it is back.'))
        : updating
        ? h('div', { class: 'dialog' }, h('h3', null, 'Nordath Control is updating'), h('p', null, 'It restarts by itself and opens a new window. If this one does not come back, you can close it.'))
        : h('div', { class: 'dialog' }, h('h3', null, 'Nordath Control is not running'), h('p', null, 'Start it again, or open the window from its tray icon.')));
      $('#overlay').hidden = false;
    }
    wait = 3000;
  }
  setTimeout(poll, wait);
}

document.addEventListener('keydown', (ev) => {
  if (ev.key === 'Escape') { if ($('#app').classList.contains('open')) { openMenu(false); $('#menu').focus(); } else if (local) { local = null; renderOverlay(); } else if (panel) closePanel(); }
  if (ev.ctrlKey && /^[0-9]$/.test(ev.key) && PAGES[(+ev.key + 9) % 10]) { ev.preventDefault(); go(PAGES[(+ev.key + 9) % 10].id); }
  if (ev.ctrlKey && ev.key.toLowerCase() === 'u') { ev.preventDefault(); api('/api/usb/unblock-all'); }
});
window.addEventListener('hashchange', () => { const id = location.hash.slice(1); if (PAGES.some((p) => p.id === id) && id !== page) go(id); });

$('#overlay').addEventListener('pointerdown', (ev) => { if (ev.target === $('#overlay') && panel && !local && !(state && state.usb.modal)) closePanel(); });
$('#menu').append(icon('menu'));
$('#menu').addEventListener('click', () => openMenu(true));
$('#shade').addEventListener('click', () => openMenu(false));
buildSide();
poll();
