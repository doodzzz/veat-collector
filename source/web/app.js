// VEAT Collector web UI. Plain ES module, no build step; Clarity CSS for the VCF Operations look.
import { ICONS } from './icons.js';

// ---------------------------------------------------------------- helpers
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = (v) => String(v ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const enc = encodeURIComponent;
function ic(name, cls = '') {
  const i = ICONS[name] || ICONS['info-standard'];
  return `<svg class="ic ${cls}" viewBox="0 0 36 36" aria-hidden="true" focusable="false">${(cls.includes('solid') && i.s) || i.o || i.s}</svg>`;
}
const S = { csrf: null, user: null, meta: null, cleanup: null, activeTimer: null, gen: 0 };

class ApiError extends Error {
  constructor(msg, status, data) { super(msg); this.status = status; this.data = data; }
}

async function api(method, url, body, opts = {}) {
  const headers = {};
  if (method !== 'GET') headers['x-csrf-token'] = S.csrf || '';
  let payload;
  if (body instanceof FormData) payload = body;
  else if (body !== undefined) { headers['content-type'] = 'application/json'; payload = JSON.stringify(body); }
  let r;
  try {
    r = await fetch(url, { method, headers, body: payload, credentials: 'same-origin', cache: 'no-store' });
  } catch (e) {
    throw new ApiError('The VEAT Collector service cannot be reached. Check that it is running and that this network can reach it.', 0);
  }
  let data = null;
  if ((r.headers.get('content-type') || '').includes('application/json')) data = await r.json().catch(() => null);
  if (r.status === 401 && !opts.quiet) { showLogin(data?.error); throw new ApiError(data?.error || 'sign in required', 401); }
  if (r.status === 403 && data?.must_change) { location.hash = '#/password'; throw new ApiError(data.error, 403, data); }
  if (!r.ok) throw new ApiError(data?.error || `request failed (HTTP ${r.status})`, r.status, data);
  return data;
}

function fmtTime(unix) {
  if (!unix) return '';
  const d = new Date(unix * 1000);
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
}
function fmtStamp(st) { return st ? st.replace('_', ' ').replace(/\./g, ':') : ''; }
function fmtSize(b) {
  if (b == null) return '';
  if (b < 1024) return `${b} B`;
  const u = ['KB', 'MB', 'GB', 'TB']; let i = -1; let v = b;
  do { v /= 1024; i++; } while (v >= 1024 && i < u.length - 1);
  return `${v.toFixed(v < 10 ? 1 : 0)} ${u[i]}`;
}
function fmtDur(s) {
  if (s == null) return '';
  s = Math.round(s);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60); const r = s % 60;
  if (m < 60) return `${m} min ${r} s`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}
const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;

function toast(msg, kind = 'success') {
  let box = $('.toasts');
  if (!box) { box = document.createElement('div'); box.className = 'toasts'; document.body.appendChild(box); }
  const cls = { success: 'alert-success', error: 'alert-danger', warn: 'alert-warning', info: 'alert-info' }[kind] || 'alert-info';
  const icon = { success: 'success-standard', error: 'error-standard', warn: 'warning-standard', info: 'info-standard' }[kind];
  const el = document.createElement('div');
  el.className = `alert ${cls}`;
  el.setAttribute('role', 'alert');
  el.innerHTML = `<div class="alert-items"><div class="alert-item static"><div class="alert-icon-wrapper">${ic(icon, 'alert-icon')}</div><span class="alert-text">${esc(msg)}</span></div></div><button type="button" class="close" aria-label="Close">${ic('times')}</button>`;
  $('.close', el).onclick = () => el.remove();
  box.appendChild(el);
  setTimeout(() => el.remove(), kind === 'error' ? 12000 : 6000);
}

function alertBox(kind, html) {
  const cls = { error: 'alert-danger', warn: 'alert-warning', info: 'alert-info', success: 'alert-success' }[kind];
  const icon = { error: 'error-standard', warn: 'warning-standard', info: 'info-standard', success: 'success-standard' }[kind];
  return `<div class="alert ${cls}" role="alert"><div class="alert-items"><div class="alert-item static"><div class="alert-icon-wrapper">${ic(icon, 'alert-icon')}</div><span class="alert-text">${html}</span></div></div></div>`;
}

function modal({ title, body, ok = 'OK', cancel = 'Cancel', danger = false, size = '', onOk }) {
  return new Promise((resolve) => {
    const wrap = document.createElement('div');
    wrap.innerHTML = `<div class="modal" role="dialog" aria-modal="true"><div class="modal-dialog ${size}"><div class="modal-content">
      <div class="modal-header"><button type="button" class="close" aria-label="Close">${ic('times')}</button><h3 class="modal-title">${esc(title)}</h3></div>
      <div class="modal-body">${body}</div>
      <div class="modal-footer">${cancel ? `<button type="button" class="btn btn-outline" data-x="cancel">${esc(cancel)}</button>` : ''}${ok ? `<button type="button" class="btn ${danger ? 'btn-danger' : 'btn-primary'}" data-x="ok">${esc(ok)}</button>` : ''}</div>
    </div></div></div><div class="modal-backdrop" aria-hidden="true"></div>`;
    document.body.appendChild(wrap);
    const close = (v) => { wrap.remove(); document.removeEventListener('keydown', onKey); resolve(v); };
    const onKey = (e) => { if (e.key === 'Escape') close(false); };
    document.addEventListener('keydown', onKey);
    $('.close', wrap).onclick = () => close(false);
    const c = $('[data-x=cancel]', wrap); if (c) c.onclick = () => close(false);
    const o = $('[data-x=ok]', wrap);
    if (o) o.onclick = async () => {
      if (!onOk) return close(true);
      o.disabled = true;
      try { const v = await onOk(wrap); if (v !== false) close(v === undefined ? true : v); } catch (e) { toast(e.message, 'error'); } finally { o.disabled = false; }
    };
    const first = $('input, select, textarea, [data-x=ok]', wrap); if (first) setTimeout(() => first.focus(), 30);
  });
}
const confirmBox = (title, html, ok = 'Delete', danger = true) => modal({ title, body: `<p>${html}</p>`, ok, danger });

function statusOf(s) {
  const map = {
    ok: ['ok', 'success-standard', 'Collected'], 'ok-with-warnings': ['warn', 'warning-standard', 'Collected with warnings'],
    failed: ['bad', 'error-standard', 'Failed'], cancelled: ['idle', 'ban', 'Stopped'], interrupted: ['bad', 'exclamation-circle', 'Interrupted'],
    running: ['run', 'sync', 'Running'], starting: ['run', 'sync', 'Starting'], stopping: ['warn', 'sync', 'Stopping'], queued: ['idle', 'clock', 'Queued'],
    completed: ['ok', 'success-standard', 'Completed'], 'completed-with-errors': ['warn', 'warning-standard', 'Completed with errors'],
  };
  return map[s] || ['idle', 'info-standard', s || 'Unknown'];
}
function statusHtml(s, label) {
  const [cls, icon, text] = statusOf(s);
  const spin = ['running', 'starting', 'stopping'].includes(s) ? ' spin' : '';
  return `<span class="st ${cls}">${ic(icon, spin)}${esc(label || text)}</span>`;
}
const loading = () => `<div class="row-gap pad-40"><span class="spinner spinner-inline">Loading</span><span class="muted">Loading…</span></div>`;
function emptyBox(icon, text, extra = '') { return `<div class="empty">${ic(icon)}<div>${text}</div>${extra}</div>`; }
function errorBox(e) { return alertBox('error', esc(e.message || String(e))); }
const qs = () => new URLSearchParams((location.hash.split('?')[1]) || '');

async function copyText(t) {
  try { await navigator.clipboard.writeText(t); toast('Copied to the clipboard', 'info'); } catch (e) { toast('Copy is not available here: select the text and copy it', 'warn'); }
}

function theme(set) {
  let t = set;
  if (!t) { try { t = localStorage.getItem('veatc-theme'); } catch (e) { /* storage off */ } }
  t = t === 'dark' ? 'dark' : 'light';
  document.body.setAttribute('cds-theme', t);
  if (set) { try { localStorage.setItem('veatc-theme', t); } catch (e) { /* storage off */ } }
  return t;
}

// ---------------------------------------------------------------- sign-in
function showLogin(reason) {
  if (S.activeTimer) { clearInterval(S.activeTimer); S.activeTimer = null; }
  if (S.cleanup) { S.cleanup(); S.cleanup = null; }
  S.csrf = null;
  $('#app').innerHTML = `<div class="login-page">
    <form class="panel" autocomplete="on" novalidate>
      <h1>Virtual Estate Analysis Tool</h1>
      <h2>VEAT Collector</h2>
      <p class="tag">vCenter inventory exports for VEAT</p>
      <div class="clr-form-control"><label class="clr-control-label" for="lu">User name</label>
        <div class="clr-control-container"><div class="clr-input-wrapper"><input class="clr-input" id="lu" name="username" value="admin" readonly autocomplete="username"></div></div></div>
      <div class="clr-form-control"><label class="clr-control-label" for="lp">Password</label>
        <div class="clr-control-container"><div class="clr-input-wrapper"><input class="clr-input" id="lp" name="password" type="password" autocomplete="current-password" required></div></div></div>
      <button class="btn btn-primary" type="submit">Sign in</button>
      <div class="err" role="alert">${reason && reason !== 'sign in required' ? `${ic('error-standard')}<span>${esc(reason)}</span>` : ''}</div>
    </form>
    <div class="art"><div class="big"><b>Collect once, analyse in VEAT.</b> Read-only collection from up to 50 vCenters at a time, exported as the workbook VEAT imports, Supervisors and VPCs included, with optional anonymization of VM, ESX and Supervisor names and addresses.</div></div>
  </div>`;
  const f = $('.login-page form');
  $('#lp').focus();
  f.onsubmit = async (e) => {
    e.preventDefault();
    const btn = $('button', f); const err = $('.err', f);
    btn.disabled = true; err.innerHTML = '';
    try {
      const r = await api('POST', '/api/login', { password: $('#lp').value }, { quiet: true });
      S.csrf = r.csrf; S.user = r.user;
      await start(r.must_change);
    } catch (ex) {
      err.innerHTML = `${ic('error-standard')}<span>${esc(ex.message)}</span>`;
      $('#lp').select();
    } finally { btn.disabled = false; }
  };
}

// ---------------------------------------------------------------- shell
const NAV = [
  ['Collections'],
  ['#/exports', 'folder-open', 'Exports'],
  ['#/runs', 'history', 'Runs'],
  ['#/collect', 'play', 'New collection'],
  ['Configuration'],
  ['#/inputs', 'list', 'vCenter lists'],
  ['#/certificates', 'certificate', 'Certificates'],
  ['#/anonymization', 'shield-check', 'Anonymization'],
  ['Tools'],
  ['#/tools', 'two-way-arrows', 'Compare & layout'],
  ['Administration'],
  ['#/settings', 'cog', 'Settings'],
];

function shell(locked) {
  const m = S.meta || {};
  $('#app').innerHTML = `<div class="main-container">
    <header class="header">
      <div class="branding"><a class="nav-link" href="#/exports"><img class="app-mark" src="/assets/favicon.svg" alt=""><span class="title">VEAT Collector</span><span class="ver">${esc(m.version || '')}</span></a></div>
      <div class="header-actions">
        <a class="running-pill hidden" id="running-pill" href="#/runs">${ic('sync', 'spin')}<span>Collection running</span></a>
        <button class="h-btn" id="theme-btn" type="button" title="Switch light / dark theme">${ic('moon')}</button>
        <div class="user-menu" id="user-menu"><button class="h-btn" type="button" aria-haspopup="true">${ic('user')}<span>${esc(S.user || 'admin')}</span>${ic('angle', 'down')}</button>
          <div class="menu" role="menu"><div class="who"><b>${esc(S.user || 'admin')}</b>Administrator on ${esc(m.hostname || '')}</div>
            <a class="mi" href="#/settings">${ic('lock')}Change password</a>
            <a class="mi" href="/assets/vendor/LICENSES.txt" target="_blank" rel="noopener">${ic('details')}Third-party licenses</a>
            <button class="mi" id="logout" type="button">${ic('logout')}Sign out</button></div></div>
      </div>
    </header>
    <div class="content-container">
      ${locked ? '' : `<nav class="clr-vertical-nav v-nav" aria-label="Main"><div class="nav-content">${NAV.map((n) => n.length === 1 ? `<div class="nav-section">${esc(n[0])}</div>` : `<a class="nav-link" href="${n[0]}">${ic(n[1])}<span class="nav-text">${esc(n[2])}</span></a>`).join('')}
        <div class="nav-foot">Workbook: ${esc(m.sheets || '')} sheets<br>Data: ${esc(m.data_dir || '')}</div></div></nav>`}
      <main class="content-area" id="page" tabindex="-1"></main>
    </div>
  </div>`;
  const um = $('#user-menu');
  $('button', um).onclick = (e) => { e.stopPropagation(); um.classList.toggle('open'); };
  document.addEventListener('click', () => um.classList.remove('open'));
  $('#logout').onclick = async () => { try { await api('POST', '/api/logout', {}); } catch (e) { /* already out */ } showLogin(); };
  const tb = $('#theme-btn');
  const setIcon = () => { tb.innerHTML = ic(document.body.getAttribute('cds-theme') === 'dark' ? 'sun' : 'moon'); };
  setIcon();
  tb.onclick = () => { theme(document.body.getAttribute('cds-theme') === 'dark' ? 'light' : 'dark'); setIcon(); };
}

function markNav() {
  const h = location.hash.split('?')[0];
  $$('.v-nav .nav-link').forEach((a) => {
    const href = a.getAttribute('href');
    a.classList.toggle('active', h === href || (href === '#/runs' && h.startsWith('#/runs/')));
  });
}

async function pollActive() {
  try {
    const runs = await api('GET', '/api/runs?active=1');
    const pill = $('#running-pill'); if (!pill) return;
    const r = runs.find((x) => x.kind === 'collect') || runs[0];
    pill.classList.toggle('hidden', !r);
    if (r) { pill.href = `#/runs/${r.id}`; $('span', pill).textContent = r.kind === 'collect' ? 'Collection running' : 'Connection test running'; }
  } catch (e) { /* ignore */ }
}

async function start(mustChange) {
  S.meta = await api('GET', '/api/meta');
  shell(mustChange);
  if (mustChange) { location.hash = '#/password'; }
  if (S.activeTimer) clearInterval(S.activeTimer);
  S.activeTimer = setInterval(pollActive, 8000);
  pollActive();
  window.onhashchange = route;
  route();
}

const ROUTES = [
  [/^#\/password$/, pagePassword],
  [/^#\/exports$/, pageExports],
  [/^#\/runs$/, pageRuns],
  [/^#\/runs\/([\w-]+)$/, pageRun],
  [/^#\/collect$/, pageCollect],
  [/^#\/inputs$/, pageInputs],
  [/^#\/certificates$/, pageCerts],
  [/^#\/anonymization$/, pageAnon],
  [/^#\/tools$/, pageTools],
  [/^#\/settings$/, pageSettings],
];

async function route() {
  if (S.cleanup) { S.cleanup(); S.cleanup = null; }
  let h = location.hash.split('?')[0];
  if (!h || h === '#' || h === '#/') { location.replace('#/exports'); return; }
  const page = $('#page');
  if (!page) return;
  markNav();
  const gen = ++S.gen;
  for (const [re, fn] of ROUTES) {
    const m = h.match(re);
    if (m) {
      page.innerHTML = loading();
      try {
        const cleanup = (await fn(page, ...m.slice(1))) || null;
        // the user may have moved on while this page was loading
        if (gen !== S.gen) { if (cleanup) cleanup(); return; }
        S.cleanup = cleanup;
      } catch (e) { if (gen === S.gen && e.status !== 401) page.innerHTML = errorBox(e); }
      if (gen === S.gen) page.focus({ preventScroll: true });
      return;
    }
  }
  page.innerHTML = errorBox(new Error('Page not found'));
}

function head(title, sub, actions = '') {
  return `<div class="page-head"><div><h1>${esc(title)}</h1>${sub ? `<p class="sub">${sub}</p>` : ''}</div><div class="actions">${actions}</div></div>`;
}

// ---------------------------------------------------------------- password
async function pagePassword(el) {
  const forced = !$('.v-nav');
  el.innerHTML = `${head('Change the administrator password', forced ? 'This is the first sign-in with a generated password: choose your own password to continue.' : '')}
    <div class="card narrow"><div class="card-block">${pwForm()}</div></div>`;
  bindPwForm(el, async () => { toast('Password changed'); if (forced) await start(false); location.hash = '#/exports'; });
}
function pwForm() {
  const min = S.meta?.min_password || 12;
  return `<form class="clr-form v-form" id="pw-form" novalidate>
    ${field('pw-cur', 'Current password', '<input class="clr-input" id="pw-cur" type="password" autocomplete="current-password">')}
    ${field('pw-new', 'New password', '<input class="clr-input" id="pw-new" type="password" autocomplete="new-password">', `At least ${min} characters. A passphrase of a few words works well.`)}
    ${field('pw-rep', 'Repeat the new password', '<input class="clr-input" id="pw-rep" type="password" autocomplete="new-password">')}
    <div class="row-gap mt-20"><button class="btn btn-primary" type="submit">Change password</button><span class="err muted"></span></div></form>`;
}
function bindPwForm(el, done) {
  const f = $('#pw-form', el);
  f.onsubmit = async (e) => {
    e.preventDefault();
    const min = S.meta?.min_password || 12;
    const cur = $('#pw-cur', f).value; const nw = $('#pw-new', f).value; const rep = $('#pw-rep', f).value;
    setErr(f, 'pw-new', nw.length < min ? `Use at least ${min} characters` : '');
    setErr(f, 'pw-rep', nw !== rep ? 'The passwords do not match' : '');
    if (nw.length < min || nw !== rep) return;
    const b = $('button', f); b.disabled = true;
    try { await api('POST', '/api/password', { current: cur, new: nw }); f.reset(); await done(); } catch (ex) { toast(ex.message, 'error'); } finally { b.disabled = false; }
  };
}

// ---------------------------------------------------------------- form helpers
function field(id, label, control, help = '') {
  return `<div class="clr-form-control" data-f="${id}"><label class="clr-control-label" for="${id}">${esc(label)}</label>
    <div class="clr-control-container"><div class="clr-input-wrapper">${control}</div><span class="clr-subtext" data-help="${esc(help)}">${help}</span></div></div>`;
}
function setErr(root, id, msg) {
  const c = $(`[data-f="${id}"] .clr-control-container`, root); if (!c) return;
  const sub = $('.clr-subtext', c);
  c.classList.toggle('clr-error', !!msg);
  sub.innerHTML = msg ? esc(msg) : sub.getAttribute('data-help');
}
function toggle(id, label, checked, help = '') {
  return `<div class="clr-form-control" data-f="${id}"><label class="clr-control-label">${esc(label)}</label><div class="clr-control-container">
    <div class="clr-toggle-wrapper"><input type="checkbox" id="${id}" class="clr-toggle" ${checked ? 'checked' : ''}><label for="${id}">${checked ? 'On' : 'Off'}</label></div>
    ${help ? `<span class="clr-subtext">${help}</span>` : ''}</div></div>`;
}
function bindToggles(root) {
  $$('.clr-toggle', root).forEach((t) => { t.addEventListener('change', () => { const l = t.nextElementSibling; if (l) l.textContent = t.checked ? 'On' : 'Off'; }); });
}
function select(id, opts, value, attrs = '') {
  return `<div class="clr-select-wrapper"><select class="clr-select" id="${id}" ${attrs}>${opts.map(([v, t]) => `<option value="${esc(v)}" ${String(v) === String(value) ? 'selected' : ''}>${esc(t)}</option>`).join('')}</select></div>`;
}

// ---------------------------------------------------------------- exports
function kindIcon(e) {
  if (e.vcenter) return ic('network-globe', 'info');
  return ic({ dir: 'folder', csvdir: 'file-group', xlsx: 'xls-file', csv: 'table', log: 'details', json: 'file', file: 'file' }[e.kind] || 'file');
}
function dl(url, label, cls = 'btn btn-sm btn-link', icon = 'download') { return `<a class="${cls}" href="${url}" download>${ic(icon)}${label}</a>`; }

async function pageExports(el) {
  const path = qs().get('path') || '';
  const d = await api('GET', `/api/files?path=${enc(path)}`);
  const latestStamp = d.is_vcenter ? d.latest_workbook : null;
  const latestUrl = `/api/files/latest?path=${enc(d.path)}`;
  const actions = [
    d.vcenters_below ? dl(latestUrl, d.is_vcenter ? 'Download latest export (ZIP)' : `Download latest export of ${plural(d.vcenters_below, 'vCenter')} (ZIP)`, 'btn btn-primary') : '',
    d.path ? dl(`/api/files/zip?path=${enc(d.path)}`, 'Download this folder (ZIP)', 'btn btn-outline') : '',
    `<button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`,
  ].join('');
  const crumbs = `<nav class="crumbs" aria-label="Folder">${d.crumbs.map((c, i) => i === d.crumbs.length - 1 ? `<span class="here">${esc(c.name)}</span>` : `<a href="#/exports?path=${enc(c.path)}">${esc(c.name)}</a><span class="sep">/</span>`).join('')}</nav>`;
  let summary = '';
  if (d.is_vcenter) {
    try {
      const v = await api('GET', `/api/files/view?path=${enc((d.path ? d.path + '/' : '') + 'collection-summary.json')}`);
      const s = JSON.parse(v.text);
      summary = `<div class="stat-row">
        <div class="stat"><div class="k">Last collection</div><div class="v sm">${statusHtml(s.status)}</div></div>
        <div class="stat"><div class="k">VMs</div><div class="v">${s.vms ?? ''}</div></div>
        <div class="stat"><div class="k">Hosts</div><div class="v">${s.hosts ?? ''}</div></div>
        <div class="stat"><div class="k">Clusters / datastores</div><div class="v">${s.clusters ?? ''} / ${s.datastores ?? ''}</div></div>
        <div class="stat"><div class="k">Duration</div><div class="v">${fmtDur(s.seconds)}</div></div>
        <div class="stat wide"><div class="k">vCenter</div><div class="v sm">${esc(s.vcenter_version || s.vcenter || '')}<div class="muted small">${esc(s.user || '')}${s.read_only === true ? ' · read-only' : s.read_only === false ? ' · NOT read-only' : ''}${s.anonymized ? ' · anonymized' : ''}</div></div></div>
      </div>${s.status === 'failed' ? alertBox('error', esc(s.message)) : ''}${(s.warnings || []).length ? alertBox('warn', `${plural(s.warnings.length, 'warning')}: ${s.warnings.map(esc).join('<br>')}`) : ''}`;
    } catch (e) { /* no summary */ }
  }
  const rows = d.entries.map((e) => {
    const p = enc(e.path);
    let name; let info = ''; let act = '';
    if (e.dir) {
      name = `<a href="#/exports?path=${p}">${esc(e.name)}</a>`;
      if (e.vcenter) {
        const v = e.vcenter;
        info = `${v.status ? statusHtml(v.status) : ''}<div class="muted small">${plural(v.exports, 'export')}${v.latest ? `, latest ${esc(fmtStamp(v.latest))}` : ''}${v.anonymized ? ' · anonymized' : ''}</div>`;
        act = `${v.latest ? dl(`/api/files/latest?path=${p}`, 'Latest') : ''}${dl(`/api/files/zip?path=${p}`, 'All (ZIP)')}`;
      } else {
        info = `<span class="muted">${e.kind === 'csvdir' ? 'CSV files' : 'Folder'}${e.items != null ? ` · ${plural(e.items, 'item')}` : ''}</span>`;
        act = dl(`/api/files/zip?path=${p}`, 'ZIP');
      }
    } else {
      name = `<span class="nm">${esc(e.name)}</span>${e.name === latestStamp ? ' <span class="label label-info">Latest</span>' : ''}`;
      info = `<span class="muted">${{ xlsx: 'Export workbook', csv: 'CSV', log: 'Debug log', json: 'Collection summary' }[e.kind] || 'File'}</span>`;
      act = `${['log', 'json', 'csv'].includes(e.kind) ? `<button class="btn btn-sm btn-link" data-view="${esc(e.path)}">${ic('eye')}View</button>` : ''}${dl(`/api/files/download?path=${p}`, 'Download')}`;
    }
    return `<tr class="${e.name === latestStamp ? 'latest' : ''}"><td><div class="name-cell">${kindIcon(e)}${name}</div></td><td>${info}</td><td class="nowrap">${e.dir ? (e.vcenter ? `${e.vcenter.vms} VMs · ${e.vcenter.hosts} hosts` : '') : fmtSize(e.size)}</td><td class="nowrap">${fmtTime(e.modified)}</td><td class="act">${act}</td></tr>`;
  }).join('');
  el.innerHTML = `${head(d.is_vcenter ? d.crumbs[d.crumbs.length - 1].name : 'Exports', d.is_vcenter ? 'Exports of this vCenter. The newest workbook is marked Latest.' : 'Everything collected, one folder per vCenter. Download a single file, a folder as ZIP, or the latest export of every vCenter in one ZIP.', actions)}
    ${crumbs}${summary}
    ${d.entries.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Name</th><th>Status / type</th><th>Size</th><th>Modified</th><th class="right">Download</th></tr></thead><tbody>${rows}</tbody></table></div>`
      : emptyBox('folder', d.path ? 'This folder is empty.' : 'Nothing collected yet.', d.path ? '' : '<p><a class="btn btn-primary" href="#/collect">Start a collection</a></p>')}
    ${d.summary && !d.is_vcenter ? `<p class="muted small mt-10">Latest run summary: ${dl(`/api/files/download?path=${enc(d.summary)}`, esc(d.summary.split('/').pop()), 'btn btn-sm btn-link')}</p>` : ''}`;
  $('#refresh', el).onclick = () => route();
  $$('[data-view]', el).forEach((b) => { b.onclick = () => viewFile(b.getAttribute('data-view')); });
}

async function viewFile(path) {
  try {
    const v = await api('GET', `/api/files/view?path=${enc(path)}`);
    let text = v.text;
    if (v.name.endsWith('.json')) { try { text = JSON.stringify(JSON.parse(text), null, 2); } catch (e) { /* as is */ } }
    const note = v.truncated ? `<p class="muted small">${v.tail ? 'Showing the last 2 MB of' : 'Showing the first 2 MB of'} ${fmtSize(v.size)}. Download the file for everything.</p>` : '';
    await modal({ title: v.name, body: `${note}<pre class="code viewer">${esc(text)}</pre>`, ok: '', cancel: 'Close', size: 'modal-xl' });
  } catch (e) { toast(e.message, 'error'); }
}

// ---------------------------------------------------------------- runs
function runSummary(r) {
  if (r.kind === 'check') return `${r.ok} reachable, ${r.failed} failed`;
  const parts = [`${r.ok} of ${r.vcenters.length} collected`];
  if (r.failed) parts.push(`${r.failed} failed`);
  if (r.cancelled) parts.push(`${r.cancelled} stopped`);
  return parts.join(', ');
}

async function pageRuns(el) {
  const runs = await api('GET', '/api/runs');
  const rows = runs.map((r) => `<tr><td><a href="#/runs/${esc(r.id)}">${esc(fmtTime(r.created))}</a><div class="muted small mono">${esc(r.id)}</div></td>
    <td>${r.kind === 'collect' ? 'Collection' : 'Connection test'}${r.anonymized ? ' <span class="label label-purple">anonymized</span>' : ''}</td>
    <td>${esc(r.input)}</td><td>${statusHtml(r.status)}</td><td>${esc(runSummary(r))}</td><td class="nowrap">${r.finished ? fmtDur(r.seconds) : ''}</td>
    <td class="act">${['running', 'starting', 'stopping'].includes(r.status) ? `<button class="btn btn-sm btn-link" data-stop="${esc(r.id)}">${ic('stop')}Stop</button>` : `<button class="btn btn-sm btn-link" data-del="${esc(r.id)}">${ic('trash')}Remove</button>`}</td></tr>`).join('');
  el.innerHTML = `${head('Runs', 'Collections and connection tests started from this page. Removing a run here keeps its exported files.', `<a class="btn btn-primary" href="#/collect">${ic('play')}New collection</a><button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`)}
    ${runs.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Started</th><th>Type</th><th>vCenter list</th><th>Status</th><th>Result</th><th>Duration</th><th class="right"></th></tr></thead><tbody>${rows}</tbody></table></div>` : emptyBox('history', 'No runs yet.', '<p><a class="btn btn-primary" href="#/collect">Start a collection</a></p>')}`;
  $('#refresh', el).onclick = () => route();
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Remove run', 'Remove this run from the list? Its exported files stay in Exports.', 'Remove')) { try { await api('DELETE', `/api/runs/${b.dataset.del}`); route(); } catch (e) { toast(e.message, 'error'); } } }; });
  $$('[data-stop]', el).forEach((b) => { b.onclick = () => stopRun(b.dataset.stop); });
  const active = runs.some((r) => ['running', 'starting', 'stopping'].includes(r.status));
  if (active) { const t = setInterval(() => { if (!document.hidden) route(); }, 4000); return () => clearInterval(t); }
}

async function stopRun(id) {
  if (!await confirmBox('Stop collection', 'Stop this run? Requests in flight finish, every vCenter session is logged out, and vCenters that did not finish are marked Stopped (no partial files are kept).', 'Stop')) return;
  try { await api('POST', `/api/runs/${id}/cancel`, {}); toast('Stopping…', 'info'); route(); } catch (e) { toast(e.message, 'error'); }
}

const PHASES = { starting: 'Starting', connecting: 'Connecting', login: 'Signing in', privileges: 'Checking privileges', inventory: 'Reading inventory', hosts: 'Reading hosts', vms: 'Reading VMs', tabs: 'Building tabs', fileinfo: 'Browsing datastores', writing: 'Writing files' };

function vcProgress(v) {
  if (['running', 'starting'].includes(v.status)) {
    const known = v.phase === 'vms' && v.total > 0;
    const pct = known ? Math.round((v.done / v.total) * 100) : 0;
    return `<div class="prog"><div class="bar ${known ? '' : 'ind'}"><i data-w="${pct}"></i></div><span class="pct">${esc(PHASES[v.phase] || 'Working')}${known ? ` ${v.done}/${v.total}` : ''}</span></div>`;
  }
  return statusHtml(v.status);
}

async function pageRun(el, id) {
  let after = 0; let follow = true; let timer = null; let filter = ''; let vcCount = -1;
  const isActive = (r) => ['running', 'starting', 'stopping'].includes(r.status);
  const top = (r) => {
    const active = isActive(r);
    const outPath = r.output || '';
    const actions = [
      active && r.status !== 'stopping' ? `<button class="btn btn-danger-outline" id="stop">${ic('stop')}Stop</button>` : '',
      r.kind === 'collect' && !active && r.ok ? dl(`/api/files/latest?path=${enc(outPath)}`, 'Download latest exports (ZIP)', 'btn btn-primary') : '',
      r.kind === 'collect' ? `<a class="btn btn-outline" href="#/exports?path=${enc(outPath)}">${ic('folder-open')}Open output folder</a>` : '',
      r.kind === 'check' && !active ? `<a class="btn btn-primary" href="#/collect?input=${enc(r.input)}">${ic('play')}Collect this list</a>` : '',
    ].join('');
    const o = r.options || {};
    const chips = r.kind === 'collect' ? [
      o.verify_tls === false ? '<span class="label label-warning">certificates not verified</span>' : '<span class="label">certificates verified</span>',
      o.anonymize ? '<span class="label label-purple">anonymized</span>' : '',
      o.csv ? '<span class="label">CSV files</span>' : '', o.xlsx === false ? '<span class="label">no workbook</span>' : '',
      o.get_file_info ? '<span class="label">vFileInfo</span>' : '', o.exclude_tags ? '<span class="label">no tags</span>' : '',
      o.exclude_custom_annotations ? '<span class="label">no custom attributes</span>' : '', o.allow_write_privileges ? '<span class="label label-danger">write privileges allowed</span>' : '',
      `<span class="label">time zone: ${esc(r.timezone || 'local')}</span>`, `<span class="label">${esc(o.parallel)} at a time</span>`,
    ].join('') : '';
    const col = r.kind === 'collect';
    const rows = r.vcenters.map((v) => `<tr><td><div class="name-cell">${ic('network-globe')}<span class="nm">${esc(v.vc)}</span></div>${v.version ? `<div class="muted small">${esc(v.version)}</div>` : ''}</td>
      <td>${vcProgress(v)}</td>${col ? `<td class="nowrap">${v.vms || v.hosts ? `${v.vms} VMs · ${v.hosts} hosts` : ''}</td><td class="nowrap">${v.seconds ? fmtDur(v.seconds) : ''}</td>` : ''}
      <td>${esc(v.message)}${v.warnings?.length ? `<div class="small warn-text">${plural(v.warnings.length, 'warning')}: ${esc(v.warnings[0])}${v.warnings.length > 1 ? ' …' : ''}</div>` : ''}</td>
      ${col ? `<td class="act">${v.export ? dl(`/api/files/download?path=${enc(v.export)}`, 'Workbook') : ''}${v.folder ? `<a class="btn btn-sm btn-link" href="#/exports?path=${enc(v.folder)}">${ic('folder-open')}Folder</a>` : ''}</td>` : ''}</tr>`).join('');
    const okN = r.vcenters.filter((v) => (col ? v.status.startsWith('ok') : v.status === 'ok')).length;
    const badN = r.vcenters.filter((v) => v.status === 'failed' || v.status === 'interrupted').length;
    return `${head(col ? 'Collection' : 'Connection test', `Started ${esc(fmtTime(r.created))} from <b>${esc(r.input)}</b>${r.finished ? ` · ${fmtDur(r.seconds)}` : ''}`, actions)}
      <div class="stat-row"><div class="stat"><div class="k">Status</div><div class="v sm">${statusHtml(r.status)}</div></div>
        <div class="stat"><div class="k">vCenters</div><div class="v">${r.vcenters.length}</div></div>
        <div class="stat"><div class="k">${col ? 'Collected' : 'Reachable'}</div><div class="v">${okN}</div></div>
        <div class="stat"><div class="k">Failed</div><div class="v">${badN}</div></div>
        ${col ? `<div class="stat"><div class="k">VMs / hosts</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.vms || 0), 0)} / ${r.vcenters.reduce((a, v) => a + (v.hosts || 0), 0)}</div></div>` : ''}</div>
      ${r.message ? alertBox(r.status === 'failed' || r.status === 'interrupted' ? 'error' : 'info', esc(r.message)) : ''}
      ${chips ? `<div class="chips mb-14">${chips}</div>` : ''}
      <div class="table-wrap"><table class="table table-compact"><thead><tr><th>vCenter</th><th>Progress</th>${col ? '<th>Inventory</th><th>Time</th>' : ''}<th>Message</th>${col ? '<th class="right">Files</th>' : ''}</tr></thead><tbody>${rows || '<tr><td colspan="6" class="muted">Waiting for the collector to start…</td></tr>'}</tbody></table></div>
      ${r.anon_map && !active ? `<p class="small mt-10">${ic('lock')} The anonymization map of this run is kept privately on the server: <a href="#/anonymization">Anonymization</a>.</p>` : ''}`;
  };
  let r = await api('GET', `/api/runs/${id}`);
  el.innerHTML = `<div id="run-top"></div>
    <div class="section-title">${ic('terminal')}Log<span class="spacer"></span><span id="log-pick"></span>
      <div class="clr-checkbox-wrapper"><input type="checkbox" id="follow" class="clr-checkbox" checked><label for="follow">Follow</label></div></div>
    <div class="log" id="log" aria-live="polite"></div>
    <div class="section-title">${ic('terminal')}Command line equivalent</div>
    <div class="cmd-wrap"><pre class="cmd" id="cmd"></pre><button class="btn btn-sm btn-link copy" id="copy-cmd">${ic('copy')}Copy</button></div>`;
  const box = $('#log', el);
  const applyFilter = () => { $$('.ln', box).forEach((n) => { n.classList.toggle('hidden', !!filter && n.dataset.vc !== filter && n.dataset.vc !== ''); }); };
  const addLines = (lines) => {
    if (!lines.length) return;
    box.insertAdjacentHTML('beforeend', lines.map((l) => `<div class="ln${filter && l.vc && l.vc !== filter ? ' hidden' : ''}" data-vc="${esc(l.vc)}"><span class="t">${esc(l.t)}</span><span class="lv ${esc(l.level)}">${esc(l.level)}</span><span class="vc" title="${esc(l.vc)}">${esc(l.vc)}</span><span class="m">${esc(l.msg)}</span></div>`).join(''));
    if (follow) box.scrollTop = box.scrollHeight;
  };
  const paint = () => {
    const holder = $('#run-top', el);
    if (!holder) { if (timer) { clearInterval(timer); timer = null; } return; }
    holder.innerHTML = top(r);
    $$('#run-top .bar i[data-w]', el).forEach((i) => { i.style.width = `${i.dataset.w}%`; });
    const s = $('#stop', el); if (s) s.onclick = () => stopRun(id);
    $('#cmd', el).textContent = r.command;
    if (r.vcenters.length !== vcCount) {
      vcCount = r.vcenters.length;
      $('#log-pick', el).innerHTML = select('log-vc', [['', 'All vCenters'], ...r.vcenters.map((v) => [v.vc, v.vc])], filter);
      $('#log-vc', el).onchange = (e) => { filter = e.target.value; applyFilter(); };
    }
  };
  $('#copy-cmd', el).onclick = () => copyText(r.command);
  $('#follow', el).onchange = (e) => { follow = e.target.checked; if (follow) box.scrollTop = box.scrollHeight; };
  paint();
  const first = await api('GET', `/api/runs/${id}/log?after=0&limit=10000`);
  addLines(first.lines); after = first.lines.length;
  const tick = async () => {
    if (document.hidden) return;
    if (!$('#run-top', el)) { clearInterval(timer); timer = null; return; }
    try {
      const was = isActive(r);
      const [nr, lg] = await Promise.all([api('GET', `/api/runs/${id}`), api('GET', `/api/runs/${id}/log?after=${after}`)]);
      r = nr; paint();
      addLines(lg.lines); after += lg.lines.length;
      if (!isActive(r)) {
        clearInterval(timer); timer = null;
        if (was) toast(r.kind === 'collect' ? `Collection finished: ${runSummary(r)}` : `Connection test finished: ${runSummary(r)}`, r.status === 'completed' ? 'success' : 'warn');
        pollActive();
      }
    } catch (e) { /* keep polling */ }
  };
  if (isActive(r)) timer = setInterval(tick, 1500);
  return () => { if (timer) clearInterval(timer); };
}

// ---------------------------------------------------------------- new collection
function tzOptions(m, value) {
  const opts = [['local', `Server local time (${m.server_zone}, UTC${m.server_offset})`], ['UTC', 'UTC']];
  m.timezones.forEach((z) => opts.push([z, z]));
  return select('o-tz', opts, value || 'local');
}

function cliPreview(o, m) {
  const a = ['veat-collector collect', `-i ${m.inputs_dir}/${o.input || '<list.csv>'}`, `-o ${m.exports_dir}${o.output ? `/${o.output}` : ''}`, `--parallel ${o.parallel}`];
  if (o.verify_tls) o.ca.forEach((c) => a.push(`--ca-bundle ${m.data_dir}/ca/${c}`)); else a.push('--bypass-ssl-check');
  a.push(`--timeout ${o.timeout}`);
  if (o.use_env_proxy) a.push('--use-env-proxy');
  if (o.anonymize) { a.push('--anonymize'); if (o.anon_stable_key) a.push(`--anon-key-file ${m.data_dir}/keys/anon.key`); if (o.anon_map) a.push(`--anon-map ${m.data_dir}/maps/<run>.csv`); }
  if (o.csv) a.push('--csv'); if (!o.xlsx) a.push('--no-xlsx');
  if (o.exclude_tags) a.push('--exclude-tags'); if (o.exclude_custom_annotations) a.push('--exclude-custom-annotations');
  if (o.get_file_info) a.push('--get-file-info'); if (o.allow_write_privileges) a.push('--allow-write-privileges');
  if (o.timezone && o.timezone !== 'local') a.push(`--timezone ${o.timezone}`);
  const d = m.defaults;
  [['vm_batch', '--vm-batch'], ['vm_parallel', '--vm-parallel'], ['health_disk_free', '--health-disk-free'], ['health_datastore_free', '--health-datastore-free'], ['health_vcpu_per_core', '--health-vcpu-per-core'], ['health_vms_per_datastore', '--health-vms-per-datastore']]
    .forEach(([k, f]) => { if (Number(o[k]) !== Number(d[k])) a.push(`${f} ${o[k]}`); });
  return a.join(' ');
}

async function pageCollect(el) {
  const m = S.meta;
  const [inputs, cas, active] = await Promise.all([api('GET', '/api/inputs'), api('GET', '/api/ca'), api('GET', '/api/runs?active=1')]);
  const want = qs().get('input');
  const d = m.defaults;
  const usable = inputs.filter((i) => !i.error);
  const running = active.find((r) => r.kind === 'collect');
  el.innerHTML = `${head('New collection', 'Every option of <span class="mono">veat-collector collect</span>. The defaults match the command line.')}
    ${running ? alertBox('warn', `Collection <a href="#/runs/${esc(running.id)}">${esc(running.id)}</a> is still running. One collection runs at a time.`) : ''}
    ${usable.length ? '' : alertBox('info', 'Upload a vCenter list first: <a href="#/inputs">vCenter lists</a>.')}
    <div class="form-grid"><form class="clr-form clr-form-horizontal v-form" id="cf" novalidate>
      <div class="fieldset"><h3>${ic('list')}vCenters</h3><p class="hint">The list holds FQDN, IP, user name and password per vCenter (up to 50 collected at the same time).</p>
        ${field('o-input', 'vCenter list', select('o-input', usable.length ? usable.map((i) => [i.name, `${i.name} (${plural(i.vcenters, 'vCenter')})`]) : [['', 'No vCenter list uploaded']], want || usable[0]?.name || ''), '<a href="#/inputs">Upload or manage lists</a>')}
        ${field('o-parallel', 'vCenters at the same time', `<input class="clr-input" type="number" id="o-parallel" min="1" max="50" value="${d.parallel}">`, '1 to 50')}
      </div>
      <div class="fieldset"><h3>${ic('lock')}Connection</h3>
        ${toggle('o-verify', 'Verify vCenter certificates', d.verify_tls, 'Off skips certificate checks (--bypass-ssl-check).')}
        <div class="clr-form-control" data-f="o-ca"><label class="clr-control-label">Trusted CA certificates</label><div class="clr-control-container">
          <div class="check-list" id="o-ca">${cas.length ? cas.map((c) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="ca-${esc(c.name)}" value="${esc(c.name)}"><label for="ca-${esc(c.name)}">${esc(c.name)} <span class="muted small">${esc(c.certs[0]?.subject || '')}</span></label></div>`).join('') : '<span class="muted">None uploaded: the system trust store is used.</span>'}</div>
          <span class="clr-subtext">Add your VMCA root certificates under <a href="#/certificates">Certificates</a>.</span></div></div>
        ${field('o-timeout', 'Request timeout (seconds)', `<input class="clr-input" type="number" id="o-timeout" min="30" max="3600" value="${d.timeout}">`, '30 to 3600')}
        ${toggle('o-proxy', 'Use the server proxy settings', d.use_env_proxy, 'Off connects to vCenter directly (HTTPS_PROXY is ignored).')}
      </div>
      <div class="fieldset"><h3>${ic('xls-file')}Output</h3>
        ${field('o-output', 'Output folder', `<input class="clr-input" id="o-output" placeholder="(Exports, the top folder)" value="${esc(d.output)}">`, 'Optional sub-folder of Exports, e.g. <span class="mono">2026-Q4</span>. Letters, digits, . - _')}
        ${toggle('o-xlsx', 'Workbook (.xlsx)', d.xlsx, `VEAT-Collector_export_all_&lt;date&gt;.xlsx, ${esc(m.sheets || '')} sheets.`)}
        ${toggle('o-csv', 'CSV files', d.csv, 'One CSV file per sheet, in a folder named after the workbook of the same run.')}
        ${field('o-tz', 'Time zone for timestamps', tzOptions(m, d.timezone), 'Timestamps and file names use this time zone; Photon OS servers usually run in UTC.')}
      </div>
      <div class="fieldset"><h3>${ic('details')}Content</h3>
        ${toggle('o-tags', 'vSphere tags', !d.exclude_tags, 'Off = --exclude-tags.')}
        ${toggle('o-attrs', 'Custom attributes', !d.exclude_custom_annotations, 'Off = --exclude-custom-annotations.')}
        ${toggle('o-fileinfo', 'Datastore files (vFileInfo)', d.get_file_info, 'Browses every datastore (--get-file-info). Slow on large estates; needs Datastore.Browse.')}
        ${toggle('o-write', 'Continue with write privileges', d.allow_write_privileges, '<b>Leave off.</b> On lets the collection run with an account that is not read-only.')}
      </div>
      <div class="fieldset"><h3>${ic('shield-check')}Anonymization</h3><p class="hint">Replaces VM names, VM IP addresses, ESX host names, ESX IP addresses and Supervisor addresses (API endpoints, control plane IPs) with pseudonyms in every file. Network CIDRs and IP ranges stay as they are.</p>
        ${toggle('o-anon', 'Anonymize', d.anonymize)}
        <div id="anon-opts">${toggle('o-stable', 'Same pseudonyms every run', d.anon_stable_key, 'Uses the key under Anonymization, so a VM keeps its pseudonym across runs and vCenters.')}
        ${toggle('o-map', 'Keep a private map', d.anon_map, 'Original ↔ pseudonym table, stored on the server only (never in Exports).')}</div>
      </div>
      <div class="fieldset"><h3>${ic('dashboard')}Performance</h3>
        ${field('o-batch', 'VMs per request', `<input class="clr-input" type="number" id="o-batch" min="1" max="1000" value="${d.vm_batch}">`, '1 to 1000 (default 100)')}
        ${field('o-vmpar', 'VM requests in flight per vCenter', `<input class="clr-input" type="number" id="o-vmpar" min="1" max="16" value="${d.vm_parallel}">`, '1 to 16 (default 4)')}
      </div>
      <div class="fieldset"><h3>${ic('warning-standard')}vHealth thresholds</h3>
        ${field('o-hdisk', 'Guest disk free below (%)', `<input class="clr-input" type="number" id="o-hdisk" min="0" max="100" value="${d.health_disk_free}">`)}
        ${field('o-hds', 'Datastore free below (%)', `<input class="clr-input" type="number" id="o-hds" min="0" max="100" value="${d.health_datastore_free}">`)}
        ${field('o-hcpu', 'Running vCPUs per core above', `<input class="clr-input" type="number" step="0.5" id="o-hcpu" min="0.5" max="64" value="${d.health_vcpu_per_core}">`)}
        ${field('o-hvms', 'VMs per datastore above', `<input class="clr-input" type="number" id="o-hvms" min="1" max="100000" value="${d.health_vms_per_datastore}">`)}
      </div>
    </form>
    <div class="side-panel"><div class="card"><div class="card-header">${ic('play')}Start</div><div class="card-block">
      <p class="muted small mt-0">Files go to <span class="mono" id="dest"></span>, one folder per vCenter, with a debug log each.</p>
      <div class="row-gap"><button class="btn btn-primary" id="go" ${usable.length && !running ? '' : 'disabled'}>${ic('play')}Start collection</button>
        <button class="btn btn-outline" id="test" ${usable.length ? '' : 'disabled'}>${ic('network-globe')}Test connections</button></div>
      <button id="reset" class="btn btn-link btn-sm ml-0">${ic('refresh')}Reset to defaults</button>
      <div class="section-title mt-14">Command line equivalent</div>
      <div class="cmd-wrap"><pre class="cmd" id="cli"></pre><button class="btn btn-sm btn-link copy" id="copy">${ic('copy')}</button></div>
    </div></div></div></div>`;
  bindToggles(el);
  const v = (id) => $(`#${id}`, el);
  const read = () => ({
    input: v('o-input').value, output: v('o-output').value.trim(), parallel: Number(v('o-parallel').value),
    verify_tls: v('o-verify').checked, ca: $$('#o-ca input:checked', el).map((c) => c.value), timeout: Number(v('o-timeout').value), use_env_proxy: v('o-proxy').checked,
    anonymize: v('o-anon').checked, anon_stable_key: v('o-stable').checked, anon_map: v('o-map').checked,
    csv: v('o-csv').checked, xlsx: v('o-xlsx').checked, exclude_tags: !v('o-tags').checked, exclude_custom_annotations: !v('o-attrs').checked,
    get_file_info: v('o-fileinfo').checked, allow_write_privileges: v('o-write').checked, timezone: v('o-tz').value,
    vm_batch: Number(v('o-batch').value), vm_parallel: Number(v('o-vmpar').value),
    health_disk_free: Number(v('o-hdisk').value), health_datastore_free: Number(v('o-hds').value), health_vcpu_per_core: Number(v('o-hcpu').value), health_vms_per_datastore: Number(v('o-hvms').value),
  });
  const validate = (o) => {
    const rules = [
      ['o-parallel', Number.isInteger(o.parallel) && o.parallel >= 1 && o.parallel <= 50, 'Use a whole number from 1 to 50'],
      ['o-timeout', Number.isInteger(o.timeout) && o.timeout >= 30 && o.timeout <= 3600, 'Use a whole number from 30 to 3600'],
      ['o-output', !o.output || /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(o.output), 'Letters, digits, . - _ (starting with a letter or digit, 64 at most)'],
      ['o-batch', Number.isInteger(o.vm_batch) && o.vm_batch >= 1 && o.vm_batch <= 1000, 'Use a whole number from 1 to 1000'],
      ['o-vmpar', Number.isInteger(o.vm_parallel) && o.vm_parallel >= 1 && o.vm_parallel <= 16, 'Use a whole number from 1 to 16'],
      ['o-hdisk', Number.isInteger(o.health_disk_free) && o.health_disk_free >= 0 && o.health_disk_free <= 100, '0 to 100'],
      ['o-hds', Number.isInteger(o.health_datastore_free) && o.health_datastore_free >= 0 && o.health_datastore_free <= 100, '0 to 100'],
      ['o-hcpu', o.health_vcpu_per_core >= 0.5 && o.health_vcpu_per_core <= 64, '0.5 to 64'],
      ['o-hvms', Number.isInteger(o.health_vms_per_datastore) && o.health_vms_per_datastore >= 1, 'A whole number of 1 or more'],
      ['o-csv', o.xlsx || o.csv, 'Choose the workbook, CSV files or both'],
    ];
    let ok = true;
    rules.forEach(([id, good, msg]) => { setErr(el, id, good ? '' : msg); if (!good) ok = false; });
    return ok;
  };
  const refresh = () => {
    const o = read();
    $('#anon-opts', el).classList.toggle('hidden', !o.anonymize);
    $('[data-f="o-ca"]', el).classList.toggle('hidden', !o.verify_tls);
    $('#cli', el).textContent = cliPreview(o, m);
    $('#dest', el).textContent = `${m.exports_dir}${o.output ? `/${o.output}` : ''}`;
    validate(o);
    return o;
  };
  const form = $('.form-grid', el);
  form.addEventListener('input', refresh); form.addEventListener('change', refresh);
  refresh();
  $('#copy', el).onclick = () => copyText($('#cli', el).textContent);
  $('#reset', el).onclick = (e) => { e.preventDefault(); route(); };
  $('#go', el).onclick = async () => {
    const o = refresh();
    if (!o.input) { toast('Choose a vCenter list', 'warn'); return; }
    if (!validate(o)) { toast('Some values need attention (marked in red)', 'warn'); return; }
    if (o.allow_write_privileges && !await confirmBox('Allow write privileges?', 'The collection will continue even if the account can change the vCenter. The collector itself only reads, but a read-only account is the safe choice.', 'Start anyway')) return;
    $('#go', el).disabled = true;
    try { const r = await api('POST', '/api/runs', { kind: 'collect', options: o }); location.hash = `#/runs/${r.id}`; } catch (e) { toast(e.message, 'error'); $('#go', el).disabled = false; }
  };
  $('#test', el).onclick = async () => {
    const o = refresh();
    try {
      const r = await api('POST', '/api/runs', { kind: 'check', options: { input: o.input, parallel: o.parallel, verify_tls: o.verify_tls, ca: o.ca, timeout: o.timeout, use_env_proxy: o.use_env_proxy } });
      location.hash = `#/runs/${r.id}`;
    } catch (e) { toast(e.message, 'error'); }
  };
}

// ---------------------------------------------------------------- vCenter lists
async function pageInputs(el) {
  const list = await api('GET', '/api/inputs');
  const rows = list.map((i) => `<tr><td><div class="name-cell">${ic('list')}<span class="nm">${esc(i.name)}</span></div></td>
    <td>${i.error ? `<span class="st bad">${ic('error-standard')}Not usable</span><div class="small">${esc(i.error)}</div>` : plural(i.vcenters, 'vCenter')}${i.warnings.length ? `<div class="small warn-text">${i.warnings.map(esc).join('<br>')}</div>` : ''}</td>
    <td class="nowrap">${fmtTime(i.uploaded)}</td><td class="nowrap">${fmtSize(i.size)}</td>
    <td class="act">${i.error ? '' : `<button class="btn btn-sm btn-link" data-prev="${esc(i.name)}">${ic('eye')}View</button><button class="btn btn-sm btn-link" data-test="${esc(i.name)}">${ic('network-globe')}Test</button><a class="btn btn-sm btn-link" href="#/collect?input=${enc(i.name)}">${ic('play')}Collect</a>`}<button class="btn btn-sm btn-link" data-del="${esc(i.name)}">${ic('trash')}Delete</button></td></tr>`).join('');
  el.innerHTML = `${head('vCenter lists', 'CSV files with the vCenters to collect: <span class="mono">fqdn, ip, username, password</span> and an optional <span class="mono">port</span>. Passwords are stored on the server readable by the service only, and are never shown or downloadable.', dl('/api/template', 'CSV template', 'btn btn-outline'))}
    <div class="card"><div class="card-header">${ic('upload')}Upload a list</div><div class="card-block">
      <form class="clr-form clr-form-horizontal v-form" id="up" novalidate>
        ${field('u-file', 'CSV file', '<input type="file" id="u-file" accept=".csv,text/csv">', 'Checked with the same rules as the command line; errors name the line.')}
        ${field('u-name', 'Save as', '<input class="clr-input" id="u-name" placeholder="(file name)">', 'Optional name, e.g. production.csv')}
        <div class="clr-form-control"><label class="clr-control-label"></label><div class="clr-control-container"><div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="u-replace"><label for="u-replace">Replace a list with the same name</label></div></div></div>
        <div class="row-gap mt-18"><button class="btn btn-primary" type="submit">${ic('upload')}Upload</button></div>
        <div id="u-err" class="mt-12"></div>
      </form></div></div>
    <div class="section-title">${ic('list')}Lists</div>
    ${list.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Name</th><th>vCenters</th><th>Uploaded</th><th>Size</th><th></th></tr></thead><tbody>${rows}</tbody></table></div>` : emptyBox('list', 'No lists uploaded yet.')}`;
  $('#up', el).onsubmit = async (e) => {
    e.preventDefault();
    const f = $('#u-file', el).files[0];
    if (!f) { toast('Choose a CSV file', 'warn'); return; }
    const fd = new FormData(); fd.append('file', f); fd.append('name', $('#u-name', el).value.trim()); fd.append('replace', $('#u-replace', el).checked ? '1' : '0');
    try {
      const r = await api('POST', '/api/inputs', fd);
      toast(`${r.name}: ${plural(r.vcenters, 'vCenter')}`);
      route();
    } catch (ex) { $('#u-err', el).innerHTML = alertBox('error', esc(ex.message)); }
  };
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Delete list', `Delete <b>${esc(b.dataset.del)}</b> and the passwords it holds? Exports made with it stay.`)) { try { await api('DELETE', `/api/inputs/${enc(b.dataset.del)}`); route(); } catch (ex) { toast(ex.message, 'error'); } } }; });
  $$('[data-prev]', el).forEach((b) => { b.onclick = async () => {
    try {
      const p = await api('GET', `/api/inputs/${enc(b.dataset.prev)}`);
      await modal({ title: p.name, ok: '', cancel: 'Close', size: 'modal-lg', body: `${p.warnings.length ? alertBox('warn', p.warnings.map(esc).join('<br>')) : ''}<table class="table table-compact"><thead><tr><th>#</th><th>FQDN</th><th>IP</th><th>Port</th><th>User name</th><th>Password</th></tr></thead><tbody>${p.rows.map((r, i) => `<tr><td>${i + 1}</td><td>${esc(r.fqdn)}</td><td>${esc(r.ip)}</td><td>${r.port}</td><td>${esc(r.username)}</td><td>${esc(r.password)}</td></tr>`).join('')}</tbody></table>` });
    } catch (ex) { toast(ex.message, 'error'); }
  }; });
  $$('[data-test]', el).forEach((b) => { b.onclick = () => testList(b.dataset.test); });
}

async function testList(name) {
  const cas = await api('GET', '/api/ca');
  const body = `<p class="muted">Signs in to every vCenter of <b>${esc(name)}</b> and checks that the account is read-only. Nothing is written.</p>
    <div class="clr-form v-form">${toggle('t-verify', 'Verify certificates', true)}
    <div id="t-ca" class="check-list ca-pick">${cas.map((c) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="tca-${esc(c.name)}" value="${esc(c.name)}" checked><label for="tca-${esc(c.name)}">${esc(c.name)}</label></div>`).join('') || '<span class="muted small">No CA certificates uploaded: the system trust store is used.</span>'}</div></div>`;
  await modal({ title: 'Test connections', body, ok: 'Start test', onOk: async (w) => {
    const r = await api('POST', '/api/runs', { kind: 'check', options: { input: name, verify_tls: $('#t-verify', w).checked, ca: $$('#t-ca input:checked', w).map((c) => c.value) } });
    location.hash = `#/runs/${r.id}`;
  } });
}

// ---------------------------------------------------------------- certificates
function certRows(certs) {
  return certs.map((c) => `<div class="kv small kv-gap"><div class="k">Subject</div><div class="v">${esc(c.subject)}</div><div class="k">Issuer</div><div class="v">${esc(c.issuer)}</div>
    <div class="k">Valid until</div><div class="v">${esc(c.not_after)} ${c.days_left < 0 ? '<span class="label label-danger">expired</span>' : c.days_left < 30 ? `<span class="label label-warning">${c.days_left} days</span>` : `<span class="muted">(${c.days_left} days)</span>`}</div>
    ${c.names?.length ? `<div class="k">Names</div><div class="v">${c.names.map(esc).join(', ')}</div>` : ''}<div class="k">SHA-256</div><div class="v mono">${esc(c.sha256)}</div></div>`).join('');
}

async function pageCerts(el) {
  const [cas, st] = await Promise.all([api('GET', '/api/ca'), api('GET', '/api/settings')]);
  el.innerHTML = `${head('Certificates', 'CA certificates the collector trusts when it connects to vCenter, and the certificate of this web page.')}
    <div class="cards">
    <div class="card"><div class="card-header">${ic('certificate')}vCenter CA certificates</div><div class="card-block">
      <p class="muted mt-0">Upload the VMCA root of each vCenter (vSphere Client → Download trusted root CA certificates, or <span class="mono">/etc/vmware-vpx/ssl/</span>). PEM format; a file may hold several certificates.</p>
      <form id="ca-up" class="inline-file"><input type="file" id="ca-file" accept=".pem,.crt,.cer"><button class="btn btn-primary btn-sm" type="submit">${ic('upload')}Upload</button></form>
      <div id="ca-err"></div>
      ${cas.length ? cas.map((c) => `<div class="ca-item"><div class="row-gap"><b>${esc(c.name)}</b><span class="muted small">${plural(c.certs.length, 'certificate')}, uploaded ${fmtTime(c.uploaded)}</span><span class="spacer"></span><button class="btn btn-sm btn-link" data-del="${esc(c.name)}">${ic('trash')}Delete</button></div>${certRows(c.certs)}</div>`).join('') : `<p class="muted">None yet. Without one, use “Verify vCenter certificates: Off” or a publicly trusted vCenter certificate.</p>`}
    </div></div>
    <div class="card"><div class="card-header">${ic('lock')}Web service certificate</div><div class="card-block">
      ${st.cert ? `${st.cert.self_signed ? '<span class="label label-info">self-signed</span>' : '<span class="label label-success">CA-signed</span>'}${certRows([st.cert])}` : alertBox('error', 'The certificate cannot be read.')}
      <div class="section-title mt-6">Use your own certificate</div>
      <form id="tls-up" class="clr-form v-form"><div class="row-gap small"><label>Certificate (PEM, with chain) <input type="file" id="tls-cert" accept=".pem,.crt,.cer"></label></div>
        <div class="row-gap small mt-6"><label>Private key (PEM, unencrypted) <input type="file" id="tls-key" accept=".pem,.key"></label></div>
        <button type="submit" class="btn btn-primary btn-sm mt-10">${ic('upload')}Install certificate</button></form>
      <div class="section-title">New self-signed certificate</div>
      <form id="tls-ss" class="row-gap"><input id="ss-names" placeholder="extra names, e.g. collector.example.local" class="clr-input w-300"><button class="btn btn-outline btn-sm" type="submit">${ic('refresh')}Create</button></form>
      <p class="muted small">The new certificate is used at once; reload the page and accept it in the browser.</p>
    </div></div></div>`;
  $('#ca-up', el).onsubmit = async (e) => {
    e.preventDefault();
    const f = $('#ca-file', el).files[0]; if (!f) { toast('Choose a PEM file', 'warn'); return; }
    const fd = new FormData(); fd.append('file', f);
    try { const r = await api('POST', '/api/ca', fd); toast(`${r.name} added`); route(); } catch (ex) { $('#ca-err', el).innerHTML = alertBox('error', esc(ex.message)); }
  };
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Delete CA certificate', `Delete <b>${esc(b.dataset.del)}</b>? Collections that use it will no longer trust that vCenter.`)) { try { await api('DELETE', `/api/ca/${enc(b.dataset.del)}`); route(); } catch (ex) { toast(ex.message, 'error'); } } }; });
  $('#tls-up', el).onsubmit = async (e) => {
    e.preventDefault();
    const c = $('#tls-cert', el).files[0]; const k = $('#tls-key', el).files[0];
    if (!c || !k) { toast('Choose the certificate and the key', 'warn'); return; }
    const fd = new FormData(); fd.append('cert', c); fd.append('key', k);
    try { await api('POST', '/api/settings/tls', fd); toast('Certificate installed. Reload the page.'); route(); } catch (ex) { toast(ex.message, 'error'); }
  };
  $('#tls-ss', el).onsubmit = async (e) => {
    e.preventDefault();
    if (!await confirmBox('New self-signed certificate', 'Replace the current web certificate with a new self-signed one? Browsers will ask you to accept it again.', 'Replace', false)) return;
    const names = $('#ss-names', el).value.split(/[\s,]+/).filter(Boolean);
    try { await api('POST', '/api/settings/tls/self-signed', { names }); toast('New certificate created. Reload the page.'); route(); } catch (ex) { toast(ex.message, 'error'); }
  };
}

// ---------------------------------------------------------------- anonymization
async function pageAnon(el) {
  const a = await api('GET', '/api/anon');
  el.innerHTML = `${head('Anonymization', 'VM names, VM IP addresses, ESX host names, ESX IP addresses and Supervisor addresses can be replaced with pseudonyms (vm-…, esx-…, sv-…, prefix-preserving IP addresses).')}
    <div class="cards"><div class="card"><div class="card-header">${ic('key')}Pseudonym key</div><div class="card-block">
      ${a.key.exists ? `<div class="kv"><div class="k">Status</div><div class="v">${statusHtml('ok', 'In use')}</div><div class="k">Created</div><div class="v">${fmtTime(a.key.created)}</div><div class="k">Fingerprint</div><div class="v mono">${esc(a.key.fingerprint)}</div></div>`
        : '<p class="muted">No key yet. It is created at the first anonymized collection that keeps the same pseudonyms.</p>'}
      <p class="muted small">With this key a VM or host gets the same pseudonym in every run and every vCenter, so exports can be compared over time. A new key gives new pseudonyms; the old key is kept on the server as a backup file.</p>
      <div class="row-gap"><button class="btn btn-outline btn-sm" id="newkey">${ic('refresh')}${a.key.exists ? 'Create a new key' : 'Create the key'}</button></div>
      <form id="key-up" class="inline-file mt-14"><span class="small muted">Or use the key file of your command-line runs (<span class="mono">--anon-key-file</span>):</span><input type="file" id="key-file"><button class="btn btn-outline btn-sm" type="submit">${ic('upload')}Upload key</button></form>
    </div></div>
    <div class="card"><div class="card-header">${ic('lock')}About the maps</div><div class="card-block"><p class="muted mt-0">A map links every pseudonym to the real name or address. It is stored only here, never in Exports, and never in a ZIP. Share the exports, never the map.</p></div></div></div>
    <div class="section-title">${ic('table')}Anonymization maps</div>
    ${a.maps.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Run</th><th>Entries</th><th>Created</th><th>Size</th><th></th></tr></thead><tbody>${a.maps.map((m) => `<tr><td><a href="#/runs/${esc(m.name.replace(/\.csv$/, ''))}" class="mono">${esc(m.name.replace(/\.csv$/, ''))}</a></td><td>${m.entries}</td><td>${fmtTime(m.created)}</td><td>${fmtSize(m.size)}</td>
      <td class="act"><button class="btn btn-sm btn-link" data-get="${esc(m.name)}">${ic('download')}Download</button><button class="btn btn-sm btn-link" data-del="${esc(m.name)}">${ic('trash')}Delete</button></td></tr>`).join('')}</tbody></table></div>` : emptyBox('shield-check', 'No maps yet.')}`;
  $('#newkey', el).onclick = async () => {
    if (a.key.exists && !await confirmBox('Create a new key', 'Collections from now on get new pseudonyms that do not match earlier exports. Continue?', 'Create new key', false)) return;
    try { await api('POST', '/api/anon/key', {}); toast('New key created'); route(); } catch (e) { toast(e.message, 'error'); }
  };
  $('#key-up', el).onsubmit = async (e) => {
    e.preventDefault();
    const f = $('#key-file', el).files[0]; if (!f) { toast('Choose the key file', 'warn'); return; }
    if (a.key.exists && !await confirmBox('Replace the key', 'Collections from now on use the uploaded key; the current key is kept on the server as a backup file.', 'Replace key', false)) return;
    const fd = new FormData(); fd.append('file', f);
    try { await api('POST', '/api/anon/key/upload', fd); toast('Key installed'); route(); } catch (ex) { toast(ex.message, 'error'); }
  };
  $$('[data-get]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Download the map', 'This file reveals the real VM and host names and addresses. Keep it private and do not send it with the exports.', 'Download', false)) { const x = document.createElement('a'); x.href = `/api/anon/maps/${enc(b.dataset.get)}`; x.download = ''; document.body.appendChild(x); x.click(); x.remove(); } }; });
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Delete map', 'Delete this map? Pseudonyms of that run can no longer be traced back here.')) { try { await api('DELETE', `/api/anon/maps/${enc(b.dataset.del)}`); route(); } catch (e) { toast(e.message, 'error'); } } }; });
}

// ---------------------------------------------------------------- tools
async function pageTools(el) {
  const tab = qs().get('tab') || 'compare';
  el.innerHTML = `${head('Compare & layout', 'Check an export against a reference export of the same vCenter, and see every sheet and column the collector writes.')}
    <div class="tabs-bar"><button data-t="compare" class="${tab === 'compare' ? 'active' : ''}">Compare with a reference export</button><button data-t="layout" class="${tab === 'layout' ? 'active' : ''}">Workbook layout</button></div><div id="tab"></div>`;
  $$('.tabs-bar button', el).forEach((b) => { b.onclick = () => { location.hash = `#/tools?tab=${b.dataset.t}`; }; });
  const t = $('#tab', el);
  if (tab === 'layout') {
    const l = await api('GET', '/api/layout');
    t.innerHTML = `<p class="muted">The workbook has ${l.sheets.length} sheets in this order. Custom attributes and tag categories become extra columns at fixed places.</p>
      ${l.sheets.map((s) => `<details class="sheet"><summary>${ic('angle')}<span>${esc(s.sheet)}</span><span class="muted small">${s.columns.length} columns</span></summary><div class="cols">${s.columns.map((c) => `<span class="label">${esc(c)}</span>`).join('')}</div></details>`).join('')}`;
    return;
  }
  const ex = await api('GET', '/api/files/exports');
  t.innerHTML = `<div class="card"><div class="card-block">
    <p class="muted mt-0">Export the same vCenter with your existing inventory tool, upload that export here and pick the collector export to compare. The report lists missing, extra or misplaced columns per sheet and, with values, every column whose content differs (live counters are ignored).</p>
    <form class="clr-form clr-form-horizontal v-form" id="cmp" novalidate>
      ${field('c-file', 'Reference export (.xlsx)', '<input type="file" id="c-file" accept=".xlsx">')}
      ${field('c-col', 'Collector export', ex.length ? select('c-col', ex.map((x) => [x.path, `${x.folder} · ${fmtStamp(x.stamp)} (${fmtSize(x.size)})`]), ex[0].path) : '<span class="muted">No collector exports yet.</span>')}
      ${toggle('c-values', 'Compare cell values too', true, 'Rows are matched by key columns (VM, host, datastore …).')}
      <div class="row-gap mt-18"><button class="btn btn-primary" type="submit" ${ex.length ? '' : 'disabled'}>${ic('two-way-arrows')}Compare</button><span id="c-busy"></span></div>
    </form></div></div><div id="c-out"></div>`;
  bindToggles(t);
  $('#cmp', t).onsubmit = async (e) => {
    e.preventDefault();
    const f = $('#c-file', t).files[0]; if (!f) { toast('Choose the reference export', 'warn'); return; }
    const fd = new FormData(); fd.append('collector', $('#c-col', t).value); fd.append('values', $('#c-values', t).checked ? '1' : '0'); fd.append('reference', f);
    const b = $('button[type=submit]', t); b.disabled = true; $('#c-busy', t).innerHTML = '<span class="spinner spinner-inline"></span> <span class="muted">Comparing…</span>';
    try {
      const r = await api('POST', '/api/compare', fd);
      $('#c-out', t).innerHTML = `<div class="section-title">${r.identical ? ic('success-standard', 'ok') : ic('warning-standard', 'warn')}${r.identical ? 'No differences found' : 'Differences found'}<span class="spacer"></span><button class="btn btn-sm btn-link" id="c-copy">${ic('copy')}Copy report</button></div>
        <p class="muted small">${esc(r.reference)} ↔ ${esc(r.collector)}</p><pre class="code viewer">${esc(r.report)}</pre>`;
      $('#c-copy', t).onclick = () => copyText(r.report);
    } catch (ex2) { $('#c-out', t).innerHTML = alertBox('error', esc(ex2.message)); } finally { b.disabled = false; $('#c-busy', t).innerHTML = ''; }
  };
}

// ---------------------------------------------------------------- settings
async function pageSettings(el) {
  const s = await api('GET', '/api/settings');
  const disk = s.disk ? `${fmtSize(s.disk.free)} free of ${fmtSize(s.disk.total)}` : '';
  el.innerHTML = `${head('Settings', 'Administrator password and service information. Service options live in <span class="mono">/etc/veat-collector/web.toml</span>.')}
    <div class="cards"><div class="card"><div class="card-header">${ic('lock')}Administrator password</div><div class="card-block">${pwForm()}
      <p class="muted small">Last changed ${esc(s.password_changed ? s.password_changed.replace('T', ' ').replace('Z', ' UTC') : '')}. Changing it signs out every other session. Forgot it? On the server run <span class="mono">sudo veat-collector web-password</span>.</p></div></div>
    <div class="card"><div class="card-header">${ic('host')}Service</div><div class="card-block"><div class="kv">
      <div class="k">Version</div><div class="v">VEAT Collector ${esc(s.version)}</div>
      <div class="k">Addresses</div><div class="v">${s.urls.map((u) => `<div class="mono">${esc(u)}</div>`).join('')}</div>
      <div class="k">Listening on</div><div class="v mono">${esc(s.listen)}</div>
      <div class="k">Data folder</div><div class="v mono">${esc(s.data_dir)}</div>
      <div class="k">Free space</div><div class="v">${esc(disk)}</div>
      <div class="k">Configuration</div><div class="v mono">${esc(s.config_file || '(defaults)')}</div>
      <div class="k">Sign-in sessions</div><div class="v">${s.sessions} open · end after ${s.idle_minutes} min idle or ${s.max_hours} h</div>
      <div class="k">Running since</div><div class="v">${esc(new Date(s.started).toLocaleString())}</div>
      <div class="k">Program</div><div class="v mono">${esc(s.binary)}</div>
    </div><p class="muted small mb-0"><a href="/assets/vendor/LICENSES.txt" target="_blank" rel="noopener">Third-party licenses</a> (Clarity Design System, Clarity City font)</p></div></div></div>`;
  bindPwForm(el, async () => { toast('Password changed'); route(); });
}

// ---------------------------------------------------------------- boot
(async function boot() {
  theme();
  try {
    const s = await api('GET', '/api/session', undefined, { quiet: true });
    if (!s.signed_in) { showLogin(); return; }
    S.csrf = s.csrf; S.user = s.user;
    await start(s.must_change);
  } catch (e) {
    showLogin(e.status === 401 ? '' : e.message);
  }
})();
