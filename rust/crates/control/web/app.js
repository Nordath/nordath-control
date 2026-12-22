'use strict';
// Nordath Control's interface. It shows what /api/state says and sends the player's choices back; nothing here talks to the hardware.

const $ = (s) => document.querySelector(s);

function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k === 'class') el.className = v;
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
  "settings": "<path d=\"M10 5H3\" /><path d=\"M12 19H3\" /><path d=\"M14 3v4\" /><path d=\"M16 17v4\" /><path d=\"M21 12h-9\" /><path d=\"M21 19h-5\" /><path d=\"M21 5h-7\" /><path d=\"M8 10v4\" /><path d=\"M8 12H3\" />",
  "check": "<path d=\"M2 9.5a5.5 5.5 0 0 1 9.591-3.676.56.56 0 0 0 .818 0A5.49 5.49 0 0 1 22 9.5c0 2.29-1.5 4-3 5.5l-5.492 5.313a2 2 0 0 1-3 .019L5 15c-1.5-1.5-3-3.2-3-5.5\" /><path d=\"M3.22 13H9.5l.5-1 2 4.5 2-7 1.5 3.5h5.27\" />",
  "mcp": "<path d=\"M12 8V4H8\" /><rect width=\"16\" height=\"12\" x=\"4\" y=\"8\" rx=\"2\" /><path d=\"M2 14h2\" /><path d=\"M20 14h2\" /><path d=\"M15 13v2\" /><path d=\"M9 13v2\" />",
  "screens": "<rect width=\"20\" height=\"14\" x=\"2\" y=\"3\" rx=\"2\" /><line x1=\"8\" x2=\"16\" y1=\"21\" y2=\"21\" /><line x1=\"12\" x2=\"12\" y1=\"17\" y2=\"21\" />",
  "maintenance": "<path d=\"M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z\" />",
  "locate": "<circle cx=\"12\" cy=\"12\" r=\"10\" /><line x1=\"22\" x2=\"18\" y1=\"12\" y2=\"12\" /><line x1=\"6\" x2=\"2\" y1=\"12\" y2=\"12\" /><line x1=\"12\" x2=\"12\" y1=\"6\" y2=\"2\" /><line x1=\"12\" x2=\"12\" y1=\"22\" y2=\"18\" />",
  "northstar": "<path d=\"M12 2l1.7 7.3L20 12l-6.3 2.7L12 22l-1.7-7.3L4 12l6.3-2.7z\" />",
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
  { id: 'settings', label: 'Settings', group: 'App', sub: 'How Nordath Control starts, when it warns you, and which fan profile goes with which program.' },
  { id: 'maintenance', label: 'Maintenance', sub: 'Is a part hotter than it used to be at the same load?' },
  { id: 'check', label: 'Self-check', sub: 'What works on this PC, what does not, and what to do about it.' },
  { id: 'mcp', label: 'MCP', sub: 'Let an AI assistant read your sensors and drive your fans and lights.' },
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
      h('button', { class: 'item' + (p.id === page ? ' on' : ''), 'data-page': p.id, onclick: () => go(p.id) }, icon(p.id), p.label)
    );
  }
  side.append(
    h('div', { class: 'spacer' }),
    h(
      'div',
      { class: 'foot' },
      h('div', { class: 'ver', id: 'ver' }, 'Nordath Control')
    )
  );
}

function go(id) {
  page = id;
  location.hash = id;
  for (const b of document.querySelectorAll('#side .item')) b.classList.toggle('on', b.dataset.page === id);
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
  const row = h('div', { class: 'reading' }, h('span', { class: 'label', title: label }, label), actions, g ? g.el : h('span', { class: 'fill' }), val);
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
  } }, h('span', { class: 'chev' }), title);
  sec.append(h('h2', null, head), body);
  return sec;
}

// the buttons under a fan: its settings, and finding it (it runs at full speed for a few seconds). A pump has no finding: it is never raced.
function fanActions(f) {
  const can = f.controllable;
  const why = 'This fan can be read but not driven.';
  const box = h('div', { class: 'actions' }, h('button', { class: 'btn small', disabled: !can, title: can ? '' : why, onclick: () => openFan(f.id) }, icon('tune'), 'Settings'));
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
  const ig = h('button', { class: 'btn small ignorebtn', hidden: !(f.rpm === 0 || f.ignored), onclick: () => api('/api/fan/ignore', { id: f.id, ignore: !(state.fans.find((x) => x.id === f.id) || {}).ignored }) }, icon('ignore'), 'Ignore');
  box.append(ig);
  return box;
}

function openFan(id) {
  const f = state.fans.find((x) => x.id === id);
  if (f) openPanel('fan:' + id, fanName(f), fanCard(f));
}

// the fan profiles: one click sets every fan Nordath Control can drive
function profileBar() {
  if (!state.fans.some((f) => f.controllable)) return null;
  const p = state.profiles;
  const running = !!state.smart.running;
  const bar = h('div', { class: 'profiles' }, h('span', { class: 'plabel' }, 'Fan profile'));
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
  const star = () => icon('northstar', 'star');
  const chip = (key, name, own) => {
    const on = !running && p.current === key;
    if (key === 'smart') {
      const ready = !!state.smart.made;
      const b = h('button', { class: 'chip smartchip' + (on ? ' on' : ''), disabled: !ready, title: ready ? 'As quiet as the PC allows' : 'Run the benchmark first: Smart needs to learn this PC\'s cooling', onclick: () => choose(key) }, star(), name);
      return h('span', { class: 'smartwrap', title: ready ? '' : 'Run the benchmark first: Smart needs to learn this PC\'s cooling' }, b);
    }
    const b = h('button', { class: 'chip' + (on ? ' on' : ''), onclick: () => choose(key) }, name);
    if (!own) return b;
    const x = h('button', { class: 'chipx', title: 'Delete this profile', 'aria-label': 'Delete ' + name, onclick: (ev) => { ev.stopPropagation(); api('/api/profile', { action: 'delete', name: key }); } }, '×');
    return h('span', { class: 'chipwrap' + (on ? ' on' : '') }, b, x);
  };
  for (const b of p.builtin) bar.append(chip(b.key, b.name, false));
  for (const n of p.own) bar.append(chip(n, n, true));
  const name = h('input', { type: 'text', maxlength: 40, placeholder: 'Name', 'aria-label': 'Name of the profile' });
  const save = h('button', { class: 'btn', onclick: async () => { if (name.value.trim()) { await api('/api/profile', { action: 'save', name: name.value.trim() }); name.value = ''; } } }, 'Save these speeds');
  bar.append(h('span', { class: 'psave' }, name, save));
  const sc = smartCard();
  if (!sc) return { el: bar, update() {} };
  const box = h('div', { class: 'profilebox' }, bar, sc.el);
  return { el: box, update: sc.update };
}

// ---------- the Smart fan mode: a benchmark teaches Nordath Control this PC's cooling, then the fans follow what the processor is doing
function smartCard() {
  const S = state.smart;
  if (!state.fans.some((f) => f.controllable && f.zone !== 'gpu')) return null;
  const status = h('p', { class: 'smartline' });
  const actions = h('div', { class: 'field' });
  const card = h('div', { class: 'card smart' }, h('div', { class: 'name' }, 'Smart cooling'), status, actions);
  const mins = Math.round(S.seconds / 60);
  if (S.running) {
    actions.append(h('button', { class: 'btn', onclick: () => { benchHidden = false; renderOverlay(); } }, 'Show the details'), h('button', { class: 'btn', onclick: () => api('/api/smart', { action: 'cancel' }) }, 'Stop the benchmark'));
  } else {
    const run = h('button', { class: 'btn primary', disabled: !!S.blocked, onclick: () => { if (confirm(`The benchmark takes about ${mins} minutes. It loads the processor completely for most of that time and the fans change speed, so close other heavy programs and do not use the PC meanwhile. Start it?`)) api('/api/smart', { action: 'start' }); } }, S.made ? 'Run the benchmark again' : 'Run the benchmark');
    actions.append(run);
    if (S.made) actions.append(h('button', { class: 'btn', onclick: () => api('/api/smart', { action: 'forget' }) }, 'Forget it'));
  }
  const update = () => {
    const s = state.smart;
    if (s.running) {
      status.textContent = s.running.text + '...';
      return;
    }
    const lines = [];
    if (s.error) lines.push('The last benchmark failed: ' + s.error);
    if (s.blocked) lines.push(s.blocked);
    else if (!s.made) lines.push(`Smart mode keeps the PC as quiet as it can be while the processor stays under ${s.target}°C. It first needs a ${mins}-minute benchmark that measures how this PC's cooling behaves.`);
    else {
      lines.push(`Benchmark made on ${s.made}. The fans on Smart follow the processor's power, not its temperature, so a short burst of work does not make them howl, and they slow down only after the processor has been calm for a while.`);
      const named = (id) => (state.fans.find((f) => f.id === id) || { name: id }).name;
      if (s.weights.length) lines.push('The benchmark tried each fan header on its own. Share of the cooling: ' + s.weights.map((w) => `${named(w.id)} ${Math.round(w.share * 100)}%`).join(', ') + ". Smart keeps the headers that do little slower; say how many fans are on each in its settings, since that adds to the noise and cannot be read.");
      if (s.pumpFloor != null) lines.push(`The pump is asked ${s.pumpFloor}% at the least` + (s.pumpFloor < 65 ? ': a slower pump cost next to nothing in the benchmark.' : '.'));
      if (s.percent != null) lines.push(`Asking ${s.percent}% of the case and cooler fans now` + (Math.abs(s.trim) >= 0.5 ? ` (the model is correcting itself by ${s.trim.toFixed(1)}°C).` : '.'));
      if (state.fans.some((f) => f.zone === 'gpu' && f.setting.mode === 'smart')) lines.push(s.gpuPercent != null ? `The graphics card's fans: ${s.gpuPercent}%.` : "The graphics card's fans are left to the card while it is cool.");
    }
    status.textContent = lines.join(' ');
  };
  update();
  return { el: card, update };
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
        ig.hidden = !(f.rpm === 0 || f.ignored);
        if (ig.dataset.state !== String(!!f.ignored)) {
          ig.dataset.state = String(!!f.ignored);
          ig.replaceChildren(icon(f.ignored ? 'watch' : 'ignore'), f.ignored ? 'Watch' : 'Ignore');
        }
        ig.title = f.ignored ? 'Warn me about this fan again' : 'This fan reads 0 RPM. Do not warn me about it (an empty header, a fan that is out)';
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
  const usage = ['cpu-load', 'ram-load', 'disk-active'].map(L.by).concat(S.sensors.filter((s) => /^gpu\d+-load$/.test(s.id)));
  const rates = ['net-down', 'net-up'].map(L.by);
  const power = S.sensors.filter((s) => s.id === 'total-power' || /^(cpu-power|gpu\d+-power)$/.test(s.id));
  const fanItem = (f) => ({ ref: reading(fanName(f), fanFmt(f)), fan: f.id });
  const fans = S.fans.map(fanItem);
  L.live.push(...fans);
  const fanSection = fans.length ? section('Fans', fans.map((i) => i.ref)) : null;
  root.append(...[driverCard(), L.rows('Temperature', temps), L.rows('Usage', usage, (s) => (s.id === 'disk-active' ? 'Disk activity' : readingName(s))), L.rows('Power', power), L.rows('Network', rates), fanSection].filter(Boolean));
  return () => patchLive(L.live);
}

// ---------- the fans: the profiles, Smart cooling and every fan
// ---------- where the fans are in the case
const FACES = [['front', 'Front'], ['rear', 'Rear'], ['top', 'Top'], ['bottom', 'Bottom'], ['left', 'Left side'], ['right', 'Right side']];
const CASES = [['tower', 'Tower'], ['fishtank', 'Fishtank (panoramic glass)'], ['open', 'Open frame']];
const MOUNTS = [['horizontal', 'Flat on the board'], ['vertical', 'Vertical, on a riser'], ['none', 'No graphics card']];
const MAX_FANS_PER_HEADER = 8;

// the case seen from the side: front on the left, the rear on the right, and each fan with the way its air runs
function layoutDrawing(d, kind) {
  const W = 420, H = 250, X0 = 24, Y0 = 18, CW = 372, CH = 200;
  const px = (x) => X0 + x * CW;
  const py = (y) => Y0 + (1 - y) * CH;
  const out = svg('svg', { class: 'caseview', viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': 'The case seen from the side, with its fans and the way their air runs' });
  out.append(svg('rect', { class: 'shell' + (kind === 'open' ? ' open' : ''), x: X0, y: Y0, width: CW, height: CH }));
  if (kind === 'fishtank') out.append(svg('rect', { class: 'glass', x: X0 + 6, y: Y0 + 6, width: CW - 12, height: CH - 12 }));
  const label = (x, y, text, cls) => { const t = svg('text', { x, y, class: cls || 'lbl', 'text-anchor': 'middle' }); t.textContent = text; return t; };
  out.append(label(X0 + 18, H - 6, 'Front'), label(X0 + CW - 12, H - 6, 'Rear'));
  const cpu = d.cpu;
  out.append(svg('rect', { class: 'part', x: px(cpu[0]) - 14, y: py(cpu[1]) - 14, width: 28, height: 28 }), label(px(cpu[0]), py(cpu[1]) + 4, 'CPU', 'lbl on'));
  if (d.gpu) out.append(svg('rect', { class: 'part', x: px(d.gpu[0]) - 46, y: py(d.gpu[1]) - 9, width: 92, height: 18 }), label(px(d.gpu[0]), py(d.gpu[1]) + 4, 'GPU', 'lbl on'));
  const arrow = (x, y, dx, dy, cls) => {
    const L = 38;
    out.append(svg('line', { class: cls, x1: x - dx * L / 2, y1: y - dy * L / 2, x2: x + dx * L / 2, y2: y + dy * L / 2 }));
    const tip = [x + dx * L / 2, y + dy * L / 2];
    const side = [-dy, dx];
    out.append(svg('polygon', { class: cls + ' head', points: [tip, [tip[0] - dx * 11 + side[0] * 6, tip[1] - dy * 11 + side[1] * 6], [tip[0] - dx * 11 - side[0] * 6, tip[1] - dy * 11 - side[1] * 6]].map((p) => p.join(',')).join(' ') }));
  };
  const names = [...new Set(d.fans.map((f) => f.header))];
  for (const f of d.fans) {
    const x = px(f.face === 'left' || f.face === 'right' ? f.aim : f.x), y = py(f.face === 'left' || f.face === 'right' ? 0.45 : f.y);
    const sign = f.flow === 'intake' ? 1 : -1;
    const cls = 'air ' + f.flow;
    if (f.face === 'left' || f.face === 'right') {
      // a side fan: its stream crosses the view, shown as a ring with a dot (toward the viewer) or a cross (away)
      const toward = (f.face === 'left') !== (f.flow === 'intake');
      out.append(svg('circle', { class: cls + ' ring', cx: x, cy: y, r: 13 }), toward ? svg('circle', { class: cls + ' head', cx: x, cy: y, r: 3 }) : svg('path', { class: cls, d: `M${x - 4} ${y - 4}L${x + 4} ${y + 4}M${x + 4} ${y - 4}L${x - 4} ${y + 4}` }));
    } else {
      out.append(svg('circle', { class: 'fanbody', cx: x, cy: y, r: 9 }));
      arrow(x, y, f.dx * sign, -f.dy * sign, cls);
    }
    out.append(label(x, y - 14, String(names.indexOf(f.header) + 1)));
  }
  return out;
}

function layoutSection() {
  const S = state;
  const lay = S.layout.settings;
  const headers = S.fans.filter((f) => f.controllable && !f.pump && f.zone !== 'gpu');
  if (!headers.length) return null;
  const send = (next) => api('/api/layout', next);
  const edit = (change) => { const next = JSON.parse(JSON.stringify(lay)); change(next); send(next); };
  const pick = (options, value, onchange, label) => h('select', { 'aria-label': label, onchange: (e) => onchange(e.target.value) }, options.map(([v, t]) => h('option', { value: v, selected: v === value }, t)));
  const sec = h('section', { class: 'section layout' }, h('h2', null, 'Case layout'),
    h('p', { class: 'note' }, 'Say where each fan is and which way its air runs. Smart uses it to share the cooling between headers, to help a hot graphics card and to keep the air in and out balanced. A header can have fans in different places.'));
  sec.append(h('div', { class: 'field' }, h('label', null, 'Case'), pick(CASES, lay.caseType, (v) => edit((n) => { n.caseType = v; }), 'Case type'),
    h('label', { class: 'second' }, 'Graphics card'), pick(MOUNTS, lay.gpu, (v) => edit((n) => { n.gpu = v; }), 'Graphics card position')));
  sec.append(layoutDrawing(S.layout.drawing, lay.caseType));
  sec.append(h('p', { class: 'hint2' }, 'Seen from the side, the front on the left. An arrow is the way the air runs; orange takes air in, grey sends it out. The number is the header\'s. A ring is a fan on a side panel: a dot sends air toward you, a cross away from you.'));
  const names = Object.keys(lay.fans);
  headers.forEach((f) => {
    const list = lay.fans[f.id] || [];
    const card = h('div', { class: 'card hdr' }, h('div', { class: 'head' }, h('div', { class: 'name' }, `${names.includes(f.id) ? names.indexOf(f.id) + 1 : '-'}  ${f.name}`),
      h('button', { class: 'btn', disabled: list.length >= MAX_FANS_PER_HEADER, onclick: () => edit((n) => { (n.fans[f.id] = n.fans[f.id] || []).push({ face: 'front', flow: 'intake', angle: 0 }); }) }, list.length ? 'Add a fan' : 'Place its fans')));
    list.forEach((p, k) => {
      card.append(h('div', { class: 'field place' },
        h('span', { class: 'idx' }, 'Fan ' + (k + 1)),
        pick(FACES, p.face, (v) => edit((n) => { n.fans[f.id][k].face = v; }), 'Face of the case'),
        pick([['intake', 'Takes air in'], ['exhaust', 'Sends air out']], p.flow, (v) => edit((n) => { n.fans[f.id][k].flow = v; }), 'Direction'),
        h('label', { class: 'tilt' }, 'Tilt'),
        h('input', { type: 'number', min: -90, max: 90, step: 5, value: p.angle, 'aria-label': 'Tilt in degrees', onchange: (e) => edit((n) => { n.fans[f.id][k].angle = Math.max(-90, Math.min(90, Math.round(+e.target.value || 0))); }) }),
        h('span', { class: 'deg' }, '\u00b0'),
        h('button', { class: 'chipx', title: 'Remove this fan', 'aria-label': 'Remove this fan', onclick: () => edit((n) => { n.fans[f.id].splice(k, 1); if (!n.fans[f.id].length) delete n.fans[f.id]; }) }, '\u00d7')));
    });
    if (!list.length) card.append(h('p', null, 'Not placed: Smart does not know where its fans are.'));
    sec.append(card);
  });
  sec.append(h('p', { class: 'hint2' }, 'Tilt turns a fan from straight on: on the front or the rear, positive aims toward the top; on the top or the bottom, toward the rear; on a side panel, toward the rear of the case. Use it for an angled front, a fishtank\'s corner fans or a fan that leans toward the card.'));
  return sec;
}

function fansPage(root) {
  const L = livePage(root);
  const S = state;
  const fanItem = (f) => ({ ref: reading(fanName(f), fanFmt(f), fanActions(f)), fan: f.id });
  const board = S.fans.filter((f) => f.zone !== 'cooler').map(fanItem);
  const cooling = S.fans.filter((f) => f.zone === 'cooler').map(fanItem);
  L.live.push(...board, ...cooling);
  const pbar = profileBar();
  root.append(...[driverCard(), pbar && pbar.el, board.length ? section('Fan', board.map((i) => i.ref)) : null, cooling.length ? section('Cooling', cooling.map((i) => i.ref)) : null, !S.fans.length ? emptyCard('No fan', 'No fan Nordath Control can read was found.') : null, layoutSection()].filter(Boolean));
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
    !card ? emptyCard('No graphics card', 'No NVIDIA card was found through its driver.') : null,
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
    const tabs = h('div', { class: 'tabs' });
    for (const [key, label] of [['auto', 'Auto'], ['fixed', 'Fixed'], ['curve', 'Curve'], ['smart', 'Smart']].filter(([k]) => k !== 'smart' || (state.smart.made || setting.mode === 'smart')))
      tabs.append(h('button', { class: 'tab' + (setting.mode === key ? ' on' : ''), onclick: () => { setting.mode = key; save(true); build(); } }, label));
    body.append(tabs);
    if (setting.mode === 'auto') body.append(h('p', null, 'The device runs this fan on its own curve.'));
    if (setting.mode === 'smart') {
      body.append(h('p', null, state.smart.made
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

function lightTile(zone) {
  const l = JSON.parse(JSON.stringify(zone.light));
  const sw = h('div', { class: 'swatch' });
  const st = h('div', { class: 'lstate' });
  const refresh = () => {
    paintSwatch(sw, l);
    st.textContent = l.effect === 'off' ? 'Off' : `${EFFECTS.find((e) => e[0] === l.effect)[1]} · ${l.brightness}%`;
  };
  refresh();
  return h('button', { class: 'light', onclick: () => openPanel('light:' + zone.id, zone.name, lightPanel(zone, l, refresh)) }, sw, h('div', { class: 'ltext' }, h('div', { class: 'name' }, zone.name), st));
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
      tabs.append(h('button', { class: mode() === k ? 'on' : '', role: 'tab', 'aria-selected': mode() === k, onclick: () => setEffect(k === 'effect' ? (mode() === 'effect' ? l.effect : 'breathing') : k) }, label));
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
  }
  build();
  apply();
  return { el };
}

function lightingPage(root) {
  if (!state.lights.length) root.append(emptyCard('No lights', 'No light Nordath Control can drive was found.'));
  else {
    root.append(scenesSection());
    const first = state.lights[0];
    root.append(h('section', { class: 'section' }, h('h2', null, 'All lights'),
      h('p', { class: 'note' }, 'The same effect and colour on every light of the PC at once.'),
      h('div', { class: 'lights' }, lightTile({ id: '*', name: 'Every light', device: 'All', light: first.light }))));
  }
  const devices = [...new Set(state.lights.map((z) => z.device))];
  for (const d of devices)
    root.append(h('section', { class: 'section' }, h('h2', null, d), h('div', { class: 'lights' }, state.lights.filter((x) => x.device === d).map(lightTile))));
  if (state.lights.length && state.sensors.some((s) => s.kind === 'temp')) root.append(followSection());
  if (state.notes.length)
    root.append(h('section', { class: 'section' }, h('h2', null, 'Seen, but not driven'), h('ul', { class: 'bullets' }, state.notes.map((n) => h('li', null, n)))));
  return () => {};
}

// scenes: every light and a fan profile, kept under a name
function scenesSection() {
  const bar = h('div', { class: 'scenes' });
  for (const s of state.scenes) {
    const b = h('button', { class: 'chip', title: s.profile ? 'The lights and the ' + s.profile + ' fan profile' : 'The lights', onclick: () => api('/api/scene', { action: 'apply', name: s.name }) }, s.name);
    const x = h('button', { class: 'chipx', title: 'Delete this scene', 'aria-label': 'Delete ' + s.name, onclick: () => api('/api/scene', { action: 'delete', name: s.name }) }, '×');
    bar.append(h('span', { class: 'chipwrap' }, b, x));
  }
  const name = h('input', { type: 'text', maxlength: 40, placeholder: 'Name', 'aria-label': 'Name of the scene' });
  const save = h('button', { class: 'btn', onclick: async () => { if (name.value.trim() && (await api('/api/scene', { action: 'save', name: name.value.trim() }))) name.value = ''; } }, 'Save the lights as a scene');
  name.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') save.click(); });
  const note = state.scenes.length
    ? 'Click a scene to set every light, and the fan profile that went with it.'
    : 'Set your lights, then keep them (and the fan profile that is chosen) as a scene: Gaming, Night, Work...';
  return h('section', { class: 'section' }, h('h2', null, 'Scenes'), h('p', { class: 'note' }, note), bar, h('div', { class: 'field' }, name, save));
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
    h('p', { class: 'note' }, 'Every light takes its colour from a temperature: the cool colour at or under the first value, the hot colour at or over the second, a blend between. Choosing a scene or turning this off gives the lights back to you.'),
    h('div', { class: 'field' }, h('label', null, 'Temperature'), sensor),
    h('div', { class: 'field' }, h('label', null, 'Cool at'), low, h('span', { class: 'value' }, '°C'), cool),
    h('div', { class: 'field' }, h('label', null, 'Hot at'), high, h('span', { class: 'value' }, '°C'), hot));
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
  return h('section', { class: 'section' }, h('h2', null, 'Brightness'), h('p', { class: 'note' }, 'The brightness of the screens that accept it over their cable.'), rows);
}

// ---------- maintenance: is a part hotter than it used to be at the same load
function maintenancePage(root) {
  const mark = { ok: '✓', warn: '!', fail: '✕' };
  const word = { learning: 'Learning', steady: 'Steady', cooler: 'Cooler', hotter: 'Hotter', 'much-hotter': 'Much hotter' };
  const tone = { learning: 'ok', steady: 'ok', cooler: 'ok', hotter: 'warn', 'much-hotter': 'fail' };
  root.append(h('section', { class: 'section' }, h('h2', null, 'Maintenance'),
    h('p', { class: 'note' }, 'Is a part hotter than it used to be at the same load? Nordath Control keeps one small summary a day for a year and compares the last week with what is older than two weeks.')));
  for (const i of state.upkeep)
    root.append(h('div', { class: 'dev roomy check ' + tone[i.verdict] }, h('span', { class: 'cmark', 'aria-hidden': 'true' }, i.verdict === 'learning' ? '·' : mark[tone[i.verdict]]),
      h('div', { class: 'meta' }, h('div', { class: 'n' }, `${i.name}: ${word[i.verdict]}${i.delta != null ? ` (${i.delta > 0 ? '+' : ''}${i.delta}°C)` : ''}`), h('div', { class: 's' }, i.text))));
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
    row('Warnings', 'A Windows notification when the processor passes 90°C or the graphics card passes 88°C, or when a fan is asked to turn and does not. The tray icon always shows the temperatures when you rest the pointer on it.', o.alerts, 'alerts'),
  );
  root.append(h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Updates'),
      h('div', { class: 's' }, `You have version ${state.version}. Nordath Control looks at the releases only when you ask; nothing is downloaded or installed by itself.`)),
    h('button', { class: 'btn', onclick: () => api('/api/update/check') }, 'Check for updates')));
  root.append(h('div', { class: 'dev roomy' },
    h('div', { class: 'meta' }, h('div', { class: 'n' }, 'Restart'),
      h('div', { class: 's' }, 'Stops Nordath Control completely and starts it again: the drivers, the lights, the sensors and the tray are opened anew, and the fans are back on their profile a few seconds later. Use it when a fan, a light or a sensor stops answering.')),
    h('button', { class: 'btn danger', onclick: askRestart }, 'Restart')));
  const names = [...state.profiles.builtin.filter((b) => b.key !== 'smart' || state.smart.made).map((b) => [b.key, b.name]), ...state.profiles.own.map((n) => [n, n])];
  const nameOf = (k) => (names.find((n) => n[0] === k) || [k, k])[1];
  const list = state.rules.map((r) => h('div', { class: 'dev roomy' }, h('div', { class: 'meta' }, h('div', { class: 'n' }, r.process), h('div', { class: 's' }, 'Fan profile: ' + nameOf(r.profile))),
    h('button', { class: 'btn', onclick: () => api('/api/rules', { remove: r.process }) }, 'Remove')));
  const prog = h('input', { type: 'text', maxlength: 80, placeholder: 'game.exe', 'aria-label': 'Program' });
  const prof = h('select', { 'aria-label': 'Fan profile' }, names.map(([k, n]) => h('option', { value: k }, n)));
  const add = h('button', { class: 'btn', onclick: async () => { if (prog.value.trim() && (await api('/api/rules', { process: prog.value.trim(), profile: prof.value }))) prog.value = ''; } }, 'Add');
  prog.addEventListener('keydown', (ev) => { if (ev.key === 'Enter') add.click(); });
  root.append(h('section', { class: 'section' }, h('h2', null, 'Fan profile by program'),
    h('p', { class: 'note' }, 'While one of these programs runs, the fans use the profile next to it; when it ends, the profile you had comes back (unless you chose another meanwhile). Type the file name you see in the Task Manager.'),
    list, h('div', { class: 'field' }, prog, prof, add)));
  return () => {};
}

// ---------- USB devices
function usbPage(root) {
  const usb = state.usb;
  const used = usb.categories.filter((c) => usb.devices.some((d) => d.category === c));
  if (!used.includes(usbTab)) usbTab = used[0] || usb.categories[0];
  const tabs = h('div', { class: 'tabs' });
  for (const c of used) tabs.append(h('button', { class: 'tab' + (c === usbTab ? ' on' : ''), onclick: () => { usbTab = c; render(true); } }, c));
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
    h('div', { class: 'phead' }, h('h3', null, 'Smart cooling benchmark'), h('button', { class: 'x', title: 'Hide this window (the benchmark goes on)', 'aria-label': 'Hide', onclick: () => { benchHidden = true; bench = null; renderOverlay(); } }, '×')),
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
    box: h('div', { class: 'dialog panel', role: 'dialog', 'aria-label': title }, h('div', { class: 'phead' }, h('h3', null, title), h('button', { class: 'x', 'aria-label': 'Close', onclick: closePanel }, '×')), h('div', { class: 'pbody' }, content.el)),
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
function renderOverlay() {
  const ov = $('#overlay');
  let box = null, sig = '';
  const m = state && state.usb.modal;
  if (gone) {
    box = h('div', { class: 'dialog' }, h('h3', null, 'Nordath Control has quit'), h('p', null, 'You can close this window. Start Nordath Control again to bring it back.'));
    sig = 'gone';
  } else if (state && state.terms && !state.terms.accepted) {
    box = h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true' }, h('h3', null, 'Before you start'), ...state.terms.text.map((t) => h('p', null, t)),
      h('div', { class: 'buttons' }, h('button', { class: 'btn primary', onclick: () => api('/api/terms', { version: state.terms.version }) }, 'I understand and accept')));
    sig = 'terms';
  } else if (state && state.smart.running && !benchHidden) {
    if (!bench) bench = benchDialog();
    box = bench.box;
    sig = 'bench';
  } else if (m) {
    const u = state.usb.update || {};
    const tag = u.tag || '';
    const close = (label = 'Close') => h('button', { class: 'btn primary', onclick: () => api('/api/update/dismiss') }, label);
    if (m.stage === 'current') box = h('div', { class: 'dialog' }, h('h3', null, 'Nordath Control is up to date'), h('p', null, `You have the newest version, ${state.version}.`), h('div', { class: 'buttons' }, close()));
    else if (m.stage === 'unreachable') box = h('div', { class: 'dialog' }, h('h3', null, "Can't check for updates"), h('p', null, 'GitHub could not be reached. Check your connection and try again.'), h('div', { class: 'buttons' }, close()));
    else if (m.stage === 'error') box = h('div', { class: 'dialog' }, h('h3', null, 'Update failed'), h('p', null, m.text), h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/page') }, 'Open the release page'), close()));
    else if (m.stage === 'busy') {
      const bar = h('i');
      bar.style.width = Math.round((m.progress || 0) * 100) + '%';
      box = h('div', { class: 'dialog' }, h('h3', null, 'Updating'), h('p', null, m.text), h('div', { class: 'progress' }, bar), h('p', null, 'Please do not close Nordath Control.'), h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/cancel') }, 'Cancel')));
    } else
      box = h('div', { class: 'dialog' }, h('h3', null, `Nordath Control ${tag} is out`), u.notes ? h('div', { class: 'notes' }, u.notes) : null, h('p', null, 'Nordath Control closes, puts the new version in its place and opens again. The devices you blocked stay blocked.'),
        h('div', { class: 'buttons' }, h('button', { class: 'btn', onclick: () => api('/api/update/dismiss') }, 'Later'), h('button', { class: 'btn primary', disabled: !u.canInstall, onclick: () => api('/api/update/run') }, 'Update now')));
    sig = JSON.stringify(m);
  } else if (local) {
    box = h('div', { class: 'dialog', role: 'dialog' }, h('h3', null, local.title), h('p', null, local.text),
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
    case 'fans': return S.fans.map((f) => f.count).join('') + S.profiles.current + S.profiles.own.join() + (S.smart.made || '') + !!S.smart.running + (S.smart.error || '') + (S.smart.blocked || '') + '|' + S.fans.map((f) => f.id + f.controllable).join() + '|' + (S.driver ? S.driver.state + (S.driver.error || '') : '') + JSON.stringify(S.layout.settings);
    case 'dashboard': return S.sensors.map((s) => s.id).join() + '|' + S.fans.map((f) => f.id + f.count).join() + '|' + (S.driver ? S.driver.state + (S.driver.error || '') : '');
    case 'processor': case 'graphics': case 'memory': case 'storage': case 'network': case 'board': return S.sensors.map((s) => s.id).join() + '|' + S.facts.map((f) => f.group + f.label).join();
    case 'lighting': return S.lights.map((z) => z.id).join() + '|' + S.notes.join() + '|' + S.scenes.map((x) => x.name).join() + '|' + JSON.stringify(S.follow) + '|' + S.profiles.own.join() + S.sensors.filter((s) => s.kind === 'temp').length;
    case 'mcp': return S.mcp.enabled + S.mcp.key;
    case 'settings': return JSON.stringify(S.options) + JSON.stringify(S.rules) + S.profiles.own.join();
    case 'check': return JSON.stringify(S.check);
    case 'maintenance': return JSON.stringify(S.upkeep);
    case 'screens': return S.monitors.map((m) => m.id).join();
    default: return JSON.stringify(S.usb.devices) + usbTab + S.usb.loaded;
  }
}

function render(force) {
  if (!state) return;
  const p = PAGES.find((x) => x.id === page);
  $('#title').textContent = p.label;
  $('#sub').textContent = p.sub || '';
  $('#ver').textContent = 'Nordath Control v' + state.version;
  const err = state.error || state.usb.error;
  if (err) showError(err);
  const sig = page + '#' + signature();
  const root = $('#page');
  if (force || mounted.sig !== sig || mounted.page !== page) {
    const keep = $('main').scrollTop;
    root.replaceChildren();
    const box = h('div', { class: 'wrap' });
    root.append(box);
    const build = { dashboard, fans: fansPage, processor: processorPage, graphics: graphicsPage, memory: memoryPage, storage: storagePage, network: networkPage, board: boardPage, lighting: lightingPage, usb: usbPage, screens: screensPage, settings: settingsPage, maintenance: maintenancePage, check: checkPage, mcp: mcpPage }[page];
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
      local = { title: 'Nordath Control restarted', text: 'The drivers, the lights, the sensors and the tray were opened anew.', buttons: [{ label: 'Close', primary: true }] };
      renderOverlay();
    }
    const updated = sessionStorage.getItem('nordath-updated');
    if (updated) {
      sessionStorage.removeItem('nordath-updated');
      local = { title: 'Nordath Control is updated', text: `You now have version ${updated}.`, buttons: [{ label: 'Close', primary: true }] };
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
  if (ev.key === 'Escape') { if (local) { local = null; renderOverlay(); } else if (panel) closePanel(); }
  if (ev.ctrlKey && /^[0-9]$/.test(ev.key) && PAGES[(+ev.key + 9) % 10]) { ev.preventDefault(); go(PAGES[(+ev.key + 9) % 10].id); }
  if (ev.ctrlKey && ev.key.toLowerCase() === 'u') { ev.preventDefault(); api('/api/usb/unblock-all'); }
});
window.addEventListener('hashchange', () => { const id = location.hash.slice(1); if (PAGES.some((p) => p.id === id) && id !== page) go(id); });

$('#overlay').addEventListener('pointerdown', (ev) => { if (ev.target === $('#overlay') && panel && !local && !(state && state.usb.modal)) closePanel(); });
buildSide();
poll();
