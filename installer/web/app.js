// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
// The wizard: five steps, the same for every Nordath tool. The tool's own words come from window.PRODUCT.
"use strict";
const P = window.PRODUCT;
const STEPS = ["Welcome", "Licence", "Location", "Install", "Done"];
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const mb = (n) => (n / 1048576).toFixed(n >= 10485760 ? 0 : 1) + " MB";

const S = { step: 0, release: null, accepted: false, dir: "", shortcut: true, launch: true, state: null, timer: null };

async function api(path, body) {
  const r = await fetch(path, body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  return r.json();
}

function chrome() {
  $("who").textContent = P.name + " Setup";
  $("steps").innerHTML = STEPS.map((s, i) => `<li class="${i === S.step ? "on" : i < S.step ? "past" : ""}">${s}</li>`).join("");
  $("bar").style.width = (S.step / (STEPS.length - 1)) * 100 + "%";
}

function buttons(back, next, nextDisabled) {
  const b = $("back"), n = $("next");
  b.hidden = !back; b.textContent = back || "";
  n.hidden = !next; n.textContent = next || ""; n.disabled = !!nextDisabled;
}

function welcome() {
  const r = S.release;
  const pill = !r ? `<span class="pill wait"><i class="dot"></i>Looking for the latest version</span>`
    : r.error ? `<span class="pill bad"><i class="dot"></i>${esc(r.error)}</span>`
    : `<span class="pill"><i class="dot"></i>Latest version ${esc(r.version)}${r.size ? " &middot; " + mb(r.size) : ""}</span>`;
  $("page").innerHTML = `<div class="center"><img class="hero" src="/icon.png" alt="">
    <h1>Install ${esc(P.name)}</h1><p class="sub">${esc(P.tagline)}</p>${pill}
    <p class="fine">Requires ${esc(P.requires)}. This setup downloads the program and checks it before installing.</p></div>`;
  buttons("", "Next", !r || !!r.error);
}

function licence() {
  $("page").innerHTML = `<h1>Before you install</h1><p class="sub">Please read this.</p>
    <div class="box notice">${P.notice.map((t) => `<p>${esc(t)}</p>`).join("")}<p><a href="${esc(P.licenseUrl)}" target="_blank" rel="noopener">${esc(P.licenseName)}</a></p></div>
    <label class="check"><input type="checkbox" id="accept" ${S.accepted ? "checked" : ""}>I have read this and I accept it</label>`;
  $("accept").onchange = (e) => { S.accepted = e.target.checked; $("next").disabled = !S.accepted; };
  buttons("Back", "Next", !S.accepted);
}

function location_() {
  $("page").innerHTML = `<h1>Where to install</h1><p class="sub">It is installed for you alone: no administrator rights are needed to set it up.</p>
    <label class="field" for="dir">Folder</label><input type="text" id="dir" value="${esc(S.dir)}" spellcheck="false">
    <p class="hint">${S.release && S.release.size ? "About " + mb(S.release.size) + " of space. " : ""}An older install in this folder is replaced.</p>
    ${S.state.windows ? `<label class="check"><input type="checkbox" id="shortcut" ${S.shortcut ? "checked" : ""}>Add ${esc(P.name)} to the Start menu</label>
    <label class="check"><input type="checkbox" id="launch" ${S.launch ? "checked" : ""}>Start ${esc(P.name)} when the install is done</label>` : ""}`;
  $("dir").oninput = (e) => { S.dir = e.target.value; $("next").disabled = !S.dir.trim(); };
  if ($("shortcut")) { $("shortcut").onchange = (e) => (S.shortcut = e.target.checked); $("launch").onchange = (e) => (S.launch = e.target.checked); }
  buttons("Back", "Install", !S.dir.trim());
}

const TASKS = [["looking", "Looking up the latest version"], ["downloading", "Downloading"], ["verifying", "Checking the SHA-256"], ["installing", "Installing"]];

function installing() {
  const st = S.state, i = TASKS.findIndex((t) => t[0] === st.phase);
  if (st.phase === "failed") {
    $("page").innerHTML = `<h1>The install stopped</h1><p class="sub">Nothing was changed apart from what is listed here.</p><div class="error">${esc(st.error)}</div>`;
    buttons("Back", "Try again", false);
    return;
  }
  const pct = st.total ? Math.min(100, (st.done / st.total) * 100) : 0;
  $("page").innerHTML = `<h1>Installing ${esc(P.name)}${st.version ? " " + esc(st.version) : ""}</h1><p class="sub">This takes a moment. Keep this window open.</p>
    <ul class="tasks">${TASKS.map((t, k) => `<li class="${k < i ? "done" : k === i ? "on" : ""}"><span class="mark"></span>${t[1]}</li>`).join("")}</ul>
    <div class="progress"><i style="width:${st.phase === "downloading" ? pct : st.phase === "looking" ? 0 : 100}%"></i></div>
    <div class="meta"><span>${st.phase === "downloading" ? "Downloading" : ""}</span><span>${st.total ? mb(st.done) + " of " + mb(st.total) : ""}</span></div>`;
  buttons("", "", false);
}

function done() {
  $("page").innerHTML = `<div class="center"><div class="done-mark"></div><h1>${esc(P.name)} is installed</h1><p class="sub">Version ${esc(S.state.version)}</p>
    <div class="path">${esc(S.state.installed)}</div></div>`;
  buttons("", S.state.windows ? (S.launch ? "Start and close" : "Close") : "Close", false);
}

function render() {
  chrome();
  [welcome, licence, location_, installing, done][S.step]();
}

async function poll() {
  S.state = { ...(await api("/api/state")) };
  if (S.step === 3) {
    if (S.state.phase === "done") { S.step = 4; clearInterval(S.timer); render(); } else { render(); }
  }
}

async function startInstall() {
  S.step = 3;
  S.state = { ...S.state, phase: "looking", done: 0, total: 0, error: null };
  render();
  await api("/api/install", { dir: S.dir.trim(), shortcut: S.shortcut });
  clearInterval(S.timer);
  S.timer = setInterval(poll, 350);
}

async function closeAll() { await api("/api/close", {}); window.close(); }

$("back").onclick = () => { if (S.step > 0 && S.step < 3) { S.step--; render(); } else if (S.step === 3) { S.step = 2; render(); } };
$("next").onclick = async () => {
  if (S.step === 0 || S.step === 1) { S.step++; render(); }
  else if (S.step === 2 || (S.step === 3 && S.state.phase === "failed")) { await startInstall(); }
  else if (S.step === 4) { if (S.launch && S.state.windows) await api("/api/launch", {}); await closeAll(); }
};

(async () => {
  S.state = await api("/api/state");
  S.dir = S.state.defaultDir;
  render();
  setInterval(() => api("/api/ping", {}), 2000);
  api("/api/ping", {});
  S.release = await api("/api/release");
  if (S.step === 0) render();
})();
