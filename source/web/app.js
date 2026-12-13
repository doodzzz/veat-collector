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
/** Every data source: short name, product, what a list holds, chip colour. */
const SRC = {
  vcenter: { short: 'vCenter', product: 'vCenter Server', holds: 'vCenter Servers', chip: '' },
  vcd: { short: 'Cloud Director', product: 'VMware Cloud Director', holds: 'VMware Cloud Director sites', chip: 'label-blue' },
  vcfops: { short: 'VCF Operations', product: 'VCF Operations', holds: 'VCF Operations instances', chip: 'label-light-blue' },
  nsx: { short: 'NSX Manager', product: 'NSX Manager', holds: 'NSX Managers', chip: 'label-purple' },
  sddcm: { short: 'SDDC Manager', product: 'SDDC Manager', holds: 'SDDC Managers', chip: 'label-info' },
  vcfa: { short: 'VCF Automation', product: 'VCF Automation', holds: 'VCF Automation instances', chip: 'label-blue' },
  avi: { short: 'Avi Load Balancer', product: 'Avi Load Balancer', holds: 'Avi Controllers', chip: 'label-light-blue' },
  recovery: { short: 'Protection and Recovery', product: 'VCF Protection and Recovery', holds: 'VCF Protection and Recovery sites', chip: 'label-warning' },
  logs: { short: 'Operations for logs', product: 'VCF Operations for logs', holds: 'VCF Operations for logs instances', chip: 'label-purple' },
};
/** The account each JSON API source needs (New collection form). */
const SRC_HINTS = {
  nsx: 'The NSX Manager cluster VIP (or one manager). An account with the Auditor role (local, LDAP or VMware Identity Manager).',
  sddcm: 'SDDC Manager of a VCF instance. An SSO account with the VIEWER role (e.g. viewer@vsphere.local).',
  vcfa: 'VCF Automation 9. A provider account of the System organization (name@System) with read access.',
  avi: 'The Avi Controller cluster address. An account with a read-only role on all tenants.',
  recovery: 'The Protection and Recovery (Site Recovery Manager / vSphere Replication) appliance of a site. An SSO account of its vCenter; the same account opens the remote site.',
  logs: 'VCF Operations for logs (cluster VIP), port 443 or 9543. A local account, or PROVIDER\\user (ActiveDirectory, vIDM).',
};
/** The JSON API sources (NSX, SDDC Manager, VCF Automation, Avi, Protection and Recovery, logs). */
const isApi = (s) => ['nsx', 'sddcm', 'vcfa', 'avi', 'recovery', 'logs'].includes(s);
const SOURCES = Object.entries(SRC).map(([k, x]) => [k, x.product]);
/** Short name of what a source points at. */
const srcShort = (s) => (SRC[s] || SRC.vcenter).short;
/** What a list of this source holds, in words. */
const srcHolds = (s) => (SRC[s] || SRC.vcenter).holds;
const SRC_LISTS = Object.entries(SRC).map(([k, x]) => [k, x.holds]);
const srcChip = (s) => (s && s !== 'vcenter' && SRC[s] ? `<span class="label ${SRC[s].chip}">${esc(SRC[s].short)}</span>` : '');
const srcLabel = (s) => srcChip(s) || '<span class="label">vCenter</span>';
const srcCount = (n, s) => (s === 'vcfops' ? `${n} VCF Operations` : isApi(s) ? `${n} ${n === 1 ? srcShort(s) : srcHolds(s)}` : plural(n, srcShort(s)));
/** Counts shown for a collected folder on the Exports page. */
const folderCounts = (v) => (v.source === 'vcd' ? `${plural(v.orgs, 'organization')} · ${v.vms} VMs`
  : v.source === 'vcfops' ? `${plural(v.instances, 'instance')} · ${plural(v.domains, 'domain')}`
    : isApi(v.source) ? `${(v.items || []).slice(0, 2).join(' · ')}${v.findings ? ` · ${plural(v.findings, 'finding')}` : ''}` : `${v.vms} VMs · ${v.hosts} hosts`);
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
const plural = (n, w, pl) => `${n} ${n === 1 ? w : (pl || `${w}s`)}`;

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
  ['#/logs', 'details', 'Logs'],
  ['#/collect', 'play', 'New collection'],
  ['#/schedules', 'calendar', 'Schedules'],
  ['Configuration'],
  ['#/inputs', 'list', 'Data Sources'],
  ['#/certificates', 'certificate', 'Certificates'],
  ['#/anonymization', 'shield-check', 'Anonymization'],
  ['#/uploads', 'upload-cloud', 'Uploads'],
  ['Tools'],
  ['#/tools', 'two-way-arrows', 'Compare & layout'],
  ['Administration'],
  ['#/settings', 'cog', 'Settings'],
  ['#/about', 'info-circle', 'About'],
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
        <div class="nav-foot">Workbook: ${esc(m.sheets || '')} sheets${m.vcd_sheets ? `<br>Cloud Director: ${esc(m.vcd_sheets)} sheets` : ''}${m.vcfops_sheets ? `<br>VCF Operations: ${esc(m.vcfops_sheets)} sheets` : ''}${Object.keys(m.api_sheets || {}).length ? `<br>As-built sources: ${Object.keys(m.api_sheets).length} workbooks` : ''}<br>Data: ${esc(m.data_dir || '')}</div></div></nav>`}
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
    a.classList.toggle('active', h === href || (href === '#/runs' && h.startsWith('#/runs/')) || (href === '#/schedules' && h.startsWith('#/schedules/')));
  });
}

async function pollActive() {
  try {
    const runs = await api('GET', '/api/runs?active=1');
    const pill = $('#running-pill'); if (!pill) return;
    const r = runs.find((x) => x.kind === 'collect') || runs[0];
    pill.classList.toggle('hidden', !r);
    if (r) { pill.href = `#/runs/${r.id}`; $('span', pill).textContent = { collect: 'Collection running', check: 'Connection test running', upload: 'Upload running' }[r.kind] || 'Running'; }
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
  [/^#\/logs$/, pageLogs],
  [/^#\/runs\/([\w-]+)$/, pageRun],
  [/^#\/collect$/, pageCollect],
  [/^#\/schedules$/, pageSchedules],
  [/^#\/schedules\/(new|s-[0-9a-f]+)$/, pageScheduleEdit],
  [/^#\/uploads$/, pageUploads],
  [/^#\/inputs$/, pageInputs],
  [/^#\/certificates$/, pageCerts],
  [/^#\/anonymization$/, pageAnon],
  [/^#\/tools$/, pageTools],
  [/^#\/settings$/, pageSettings],
  [/^#\/about$/, pageAbout],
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
  const here = d.crumbs[d.crumbs.length - 1].name;
  const stamps = [...new Set(d.entries.filter((e) => e.stamp).map((e) => e.stamp))].sort();
  const canDelete = d.is_vcenter && d.path;
  const actions = [
    d.is_vcenter ? dl(latestUrl, 'Download latest export (ZIP)', 'btn btn-primary') : '',
    d.path ? dl(`/api/files/zip?path=${enc(d.path)}`, 'Download this folder (ZIP)', 'btn btn-outline') : '',
    d.is_vcenter ? `<button class="btn btn-outline" id="upload-here">${ic('upload-cloud')}Upload</button>` : '',
    canDelete && stamps.length > 1 ? `<button class="btn btn-outline" id="del-older">${ic('trash')}Delete older</button>` : '',
    canDelete ? `<button class="btn btn-danger-outline" id="del-vc">${ic('trash')}Delete vCenter</button>` : '',
    `<button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`,
  ].join('');
  const crumbs = `<nav class="crumbs" aria-label="Folder">${d.crumbs.map((c, i) => i === d.crumbs.length - 1 ? `<span class="here">${esc(c.name)}</span>` : `<a href="#/exports?path=${enc(c.path)}">${esc(c.name)}</a><span class="sep">/</span>`).join('')}</nav>`;
  let summary = '';
  let folderKind = 'vCenter';
  if (d.is_vcenter) {
    try {
      const v = await api('GET', `/api/files/view?path=${enc((d.path ? d.path + '/' : '') + 'collection-summary.json')}`);
      const s = JSON.parse(v.text);
      const isVcd = s.source === 'vcd';
      const isOps = s.source === 'vcfops';
      const isJson = isApi(s.source);
      folderKind = srcShort(s.source);
      const due = (n, m) => (n || m ? `<div class="muted small">${n ? `<span class="bad-text">${n} expired</span>` : ''}${n && m ? ' · ' : ''}${m ? `<span class="warn-text">${m} expiring</span>` : ''}</div>` : '');
      summary = `<div class="stat-row">
        <div class="stat"><div class="k">Last collection</div><div class="v sm">${statusHtml(s.status)}</div></div>
        ${isVcd ? `<div class="stat"><div class="k">Organizations / org VDCs</div><div class="v">${s.orgs ?? 0} / ${s.vdcs ?? 0}</div></div>` : ''}
        ${isJson ? `<div class="stat"><div class="k">Findings</div><div class="v">${s.findings ?? 0}</div></div>
        <div class="stat wide"><div class="k">Read</div><div class="v sm">${(s.items || []).map(esc).join(' · ')}</div></div>` : ''}
        ${isJson ? '' : isOps ? `<div class="stat"><div class="k">VCF instances / domains</div><div class="v">${s.instances ?? 0} / ${s.domains ?? 0}</div></div>
        <div class="stat"><div class="k">Certificates</div><div class="v">${s.certificates ?? 0}</div>${due(s.certificates_expired, s.certificates_expiring)}</div>
        <div class="stat"><div class="k">Password accounts</div><div class="v">${s.passwords ?? 0}</div>${due(s.passwords_expired, s.passwords_expiring)}</div>
        <div class="stat"><div class="k">ESX hosts</div><div class="v">${s.hosts ?? 0}</div></div>` : `<div class="stat"><div class="k">VMs</div><div class="v">${s.vms ?? ''}</div></div>
        <div class="stat"><div class="k">Hosts</div><div class="v">${s.hosts ?? ''}</div></div>`}
        ${s.gpus != null && !isVcd && !isOps && !isJson ? `<div class="stat"><div class="k">GPUs</div><div class="v">${s.gpus}</div></div>` : ''}
        ${isVcd || isOps || isJson ? '' : `<div class="stat"><div class="k">Clusters / datastores</div><div class="v">${s.clusters ?? ''} / ${s.datastores ?? ''}</div></div>`}
        <div class="stat"><div class="k">Duration</div><div class="v">${fmtDur(s.seconds)}</div></div>
        <div class="stat wide"><div class="k">${folderKind}</div><div class="v sm">${esc(s.vcenter_version || s.vcenter || '')}<div class="muted small">${esc(s.user || '')}${s.read_only === true ? ' · Read-only role' : ''}${s.anonymized ? ' · anonymized' : ''}</div></div></div>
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
        info = `${v.status ? statusHtml(v.status) : ''}${srcChip(v.source) ? ` ${srcChip(v.source)}` : ''}<div class="muted small">${plural(v.exports, 'export')}${v.latest ? `, latest ${esc(fmtStamp(v.latest))}` : ''}${v.anonymized ? ' · anonymized' : ''}</div>`;
        act = `${v.latest ? dl(`/api/files/latest?path=${p}`, 'Latest') : ''}${dl(`/api/files/zip?path=${p}`, 'All (ZIP)')}${v.latest ? `<button class="btn btn-sm btn-link" data-up="${esc(e.path)}">${ic('upload-cloud')}Upload</button>` : ''}<button class="btn btn-sm btn-link" data-delvc="${esc(e.path)}" data-n="${v.exports}" data-kind="${srcShort(v.source)}">${ic('trash')}Delete</button>`;
      } else {
        info = `<span class="muted">${e.kind === 'csvdir' ? 'CSV files' : 'Folder'}${e.items != null ? ` · ${plural(e.items, 'item')}` : ''}</span>`;
        act = `${dl(`/api/files/zip?path=${p}`, 'ZIP')}${canDelete && e.stamp ? `<button class="btn btn-sm btn-link" data-delst="${esc(e.stamp)}">${ic('trash')}Delete</button>` : ''}`;
      }
    } else {
      name = `<span class="nm">${esc(e.name)}</span>${e.name === latestStamp ? ' <span class="label label-info">Latest</span>' : ''}`;
      info = `<span class="muted">${{ xlsx: 'Export workbook', csv: 'CSV', log: 'Debug log', json: 'Collection summary' }[e.kind] || 'File'}</span>`;
      act = `${['log', 'json', 'csv'].includes(e.kind) ? `<button class="btn btn-sm btn-link" data-view="${esc(e.path)}">${ic('eye')}View</button>` : ''}${dl(`/api/files/download?path=${p}`, 'Download')}${canDelete && e.stamp ? `<button class="btn btn-sm btn-link" data-delst="${esc(e.stamp)}">${ic('trash')}Delete</button>` : ''}`;
    }
    return `<tr class="${e.name === latestStamp ? 'latest' : ''}"><td><div class="name-cell">${kindIcon(e)}${name}</div></td><td>${info}</td><td class="nowrap">${e.dir ? (e.vcenter ? folderCounts(e.vcenter) : '') : fmtSize(e.size)}</td><td class="nowrap">${fmtTime(e.modified)}</td><td class="act">${act}</td></tr>`;
  }).join('');
  el.innerHTML = `${head(d.is_vcenter ? d.crumbs[d.crumbs.length - 1].name : 'Exports', d.is_vcenter ? `Exports of this ${folderKind}. The newest workbook is marked Latest.` : 'Everything collected, one folder per vCenter, Cloud Director or VCF Operations. Download a single file or a folder as ZIP. The collector summary of each run is under <a href="#/logs">Logs</a>.', actions.replace('Delete vCenter', `Delete ${folderKind}`))}
    ${crumbs}${summary}
    ${d.entries.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Name</th><th>Status / type</th><th>Size</th><th>Modified</th><th class="right">Actions</th></tr></thead><tbody>${rows}</tbody></table></div>`
      : emptyBox('folder', d.path ? 'This folder is empty.' : 'Nothing collected yet.', d.path ? '' : '<p><a class="btn btn-primary" href="#/collect">Start a collection</a></p>')}`;
  $('#refresh', el).onclick = () => route();
  $$('[data-view]', el).forEach((b) => { b.onclick = () => viewFile(b.getAttribute('data-view')); });
  const uh = $('#upload-here', el);
  if (uh) uh.onclick = () => uploadDialog([d.path || '.'], `the newest collection of <b>${esc(d.crumbs[d.crumbs.length - 1].name)}</b>`);
  $$('[data-up]', el).forEach((b) => { b.onclick = () => uploadDialog([b.dataset.up], `the newest collection of <b>${esc(b.dataset.up.split('/').pop())}</b>`); });
  const parent = d.crumbs.length > 1 ? d.crumbs[d.crumbs.length - 2].path : '';
  const delVc = async (path, n, kind) => {
    const name = path.split('/').pop();
    if (await deleteExports({ path, what: 'vcenter' }, `Delete ${kind}`, `Delete the folder <b>${esc(name)}</b> with everything in it: ${plural(n, 'collection')} (workbooks and CSV files), the collection summary and the debug log?`)) {
      if (path === d.path) location.hash = `#/exports?path=${enc(parent)}`; else route();
    }
  };
  $$('[data-delvc]', el).forEach((b) => { b.onclick = () => delVc(b.dataset.delvc, Number(b.dataset.n), b.dataset.kind); });
  const dv = $('#del-vc', el); if (dv) dv.onclick = () => delVc(d.path, stamps.length, folderKind);
  const dold = $('#del-older', el);
  if (dold) dold.onclick = async () => {
    const old = stamps.slice(0, -1);
    if (await deleteExports({ path: d.path, what: 'older' }, 'Delete older collections', `Delete ${plural(old.length, 'older collection')} of <b>${esc(here)}</b> (${esc(fmtStamp(old[0]))}${old.length > 1 ? ` to ${esc(fmtStamp(old[old.length - 1]))}` : ''})? The newest, ${esc(fmtStamp(stamps[stamps.length - 1]))}, stays, with the summary and the debug log.`)) route();
  };
  $$('[data-delst]', el).forEach((b) => {
    b.onclick = async () => {
      const st = b.dataset.delst;
      const last = st === stamps[stamps.length - 1];
      if (await deleteExports({ path: d.path, what: 'collection', stamp: st }, 'Delete collection', `Delete the collection of <b>${esc(fmtStamp(st))}</b>: its ${[d.entries.some((e) => e.stamp === st && !e.dir) ? 'workbook' : '', d.entries.some((e) => e.stamp === st && e.dir) ? 'CSV files' : ''].filter(Boolean).join(' and ')}?${last ? (stamps.length > 1 ? ' It is the newest: the one before it becomes Latest.' : ' It is the only collection of this vCenter.') : ''}`)) route();
    };
  });
}

/** Confirms, then deletes exports on this server. True when deleted. */
// ---------------------------------------------------------------- Logs (collector summaries)
async function pageLogs(el) {
  const d = await api('GET', '/api/logs');
  const list = d.summaries;
  const names = (l) => (l.length > 3 ? `${l.slice(0, 3).map(esc).join(', ')} <span class="muted">+${l.length - 3} more</span>` : l.map(esc).join(', '));
  const rows = list.map((x) => `<tr><td class="nowrap"><div class="name-cell">${ic('table')}<span class="nm">${esc(x.stamp ? fmtStamp(x.stamp) : x.name)}</span></div><div class="muted small mono">${esc(x.name)}</div></td>
    <td>${x.folder ? `<a href="#/exports?path=${enc(x.folder)}">${esc(x.folder)}</a>` : '<a href="#/exports">Exports</a>'}</td>
    <td>${names(x.sources)}</td>
    <td class="nowrap">${x.ok ? `<span class="st ok">${ic('success-standard')}${x.ok} collected</span>` : ''}${x.failed ? ` <span class="st bad">${ic('error-standard')}${x.failed} failed</span>` : ''}${!x.ok && !x.failed ? '<span class="muted">empty</span>' : ''}</td>
    <td class="nowrap">${fmtSize(x.size)}</td>
    <td class="act"><button class="btn btn-sm btn-link" data-view="${esc(x.path)}">${ic('eye')}View</button>${dl(`/api/files/download?path=${enc(x.path)}`, 'Download')}<button class="btn btn-sm btn-link" data-dellog="${esc(x.path)}">${ic('trash')}Delete</button></td></tr>`).join('');
  el.innerHTML = `${head('Logs', 'Collector summaries: every collection writes one CSV file with a line per vCenter, Cloud Director or VCF Operations (status, counts, duration, the export and debug log it wrote, and the error if any). Deleting a summary does not touch the exports or their debug logs.',
    `${list.length ? `<button class="btn btn-danger-outline" id="del-all">${ic('trash')}Delete all summaries</button>` : ''}<button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`)}
    ${list.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Run</th><th>Output folder</th><th>Servers</th><th>Result</th><th>Size</th><th class="right">Actions</th></tr></thead><tbody>${rows}</tbody></table></div>
      <p class="muted small mt-10">${plural(list.length, 'summary', 'summaries')}, ${fmtSize(d.size)}.</p>`
      : emptyBox('details', 'No collector summaries yet.', '<p class="muted">Each collection writes one when it finishes.</p>')}`;
  $('#refresh', el).onclick = () => route();
  $$('[data-view]', el).forEach((b) => { b.onclick = () => viewFile(b.dataset.view); });
  $$('[data-dellog]', el).forEach((b) => { b.onclick = async () => {
    const path = b.dataset.dellog;
    const r = await modal({ title: 'Delete summary', ok: 'Delete', danger: true, body: `<p>Delete the collector summary <b>${esc(path.split('/').pop())}</b>? The exports and debug logs stay.</p>`,
      onOk: async () => api('POST', '/api/logs/delete', { path }) });
    if (r) { toast('Summary deleted'); route(); }
  }; });
  const da = $('#del-all', el);
  if (da) da.onclick = async () => {
    const r = await modal({ title: 'Delete all summaries', ok: 'Delete all', danger: true, body: `<p>Delete all ${plural(list.length, 'collector summary', 'collector summaries')} (${fmtSize(d.size)})? The exports and debug logs stay. This cannot be undone.</p>`,
      onOk: async () => api('POST', '/api/logs/delete', { all: true }) });
    if (r) { toast(`${plural(r.deleted.length, 'summary', 'summaries')} deleted`); route(); }
  };
}

async function deleteExports(req, title, html) {
  const r = await modal({
    title, ok: 'Delete', danger: true,
    body: `<p>${html}</p><p class="muted small">Only the files on this server are deleted: copies uploaded to Box or Google Drive stay where they are. This cannot be undone.</p>`,
    onOk: async () => api('POST', '/api/files/delete', req),
  });
  if (!r) return false;
  toast(r.folder_removed ? 'vCenter folder deleted' : `${plural((r.deleted || []).length, 'collection')} deleted`);
  return true;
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
const KIND = { collect: 'Collection', check: 'Connection test', upload: 'Upload' };

function runSummary(r) {
  if (r.kind === 'check') return `${r.ok} reachable, ${r.failed} failed`;
  if (r.kind === 'upload') {
    const parts = [`${r.uploaded || 0} uploaded`];
    if (r.upload_failed) parts.push(`${r.upload_failed} failed`);
    if (r.cancelled) parts.push(`${r.cancelled} stopped`);
    return parts.join(', ');
  }
  const parts = [`${r.ok} of ${r.vcenters.length} collected`];
  if (r.failed) parts.push(`${r.failed} failed`);
  if (r.cancelled) parts.push(`${r.cancelled} stopped`);
  if (r.uploaded || r.upload_failed) parts.push(`${r.uploaded || 0} uploaded${r.upload_failed ? `, ${r.upload_failed} upload(s) failed` : ''}`);
  if (r.pruned) parts.push(`${r.pruned} older deleted`);
  if (r.retention_failed) parts.push(`retention failed for ${plural(r.retention_failed, 'server')}`);
  return parts.join(', ');
}

/** What retention did for one vCenter of a run. */
function retentionHtml(x) {
  if (!x) return '';
  const remote = (x.remote || []).filter((t) => t.status === 'ok' && t.trashed + t.missing > 0).map((t) => `${esc(t.kind)} '${esc(t.dest)}': ${t.trashed} moved to the trash${t.missing ? ` (${t.missing} not found there)` : ''}`);
  if (x.status === 'nothing') return `<div class="ret muted small">${ic('history')}Retention: no collection older than the newest ${x.keep}</div>`;
  if (x.status === 'skipped') return `<div class="ret small warn-text">${ic('history')}Retention: ${esc(x.message)}</div>`;
  const done = x.deleted.length ? `deleted ${plural(x.deleted.length, 'older collection')}${remote.length ? `; ${remote.join('; ')}` : ''}` : '';
  if (x.status === 'failed') return `<div class="ret small bad-text">${ic('history')}Retention: ${done ? `${done}, then ` : ''}${esc(x.message)}</div>`;
  return `<div class="ret muted small" title="${esc(x.deleted.map(fmtStamp).join(', '))}">${ic('history')}Retention: ${done}</div>`;
}

/** Upload results as labels: a link to the uploaded file when it worked, the reason when not. */
function uploadChips(list) {
  return (list || []).map((u) => {
    const cls = { ok: 'label-success', failed: 'label-danger', uploading: 'label-info' }[u.status] || '';
    const icon = { ok: 'success-standard', failed: 'error-standard', uploading: 'sync', cancelled: 'ban' }[u.status] || 'info-standard';
    const tip = u.status === 'ok' ? `${u.folder}/${u.file} · ${fmtSize(u.bytes)}${u.replaced ? ' · replaced the earlier upload' : ''}` : (u.message || u.status);
    const inner = `${ic(icon, u.status === 'uploading' ? 'spin' : '')}<span>${esc(u.kind)} · ${esc(u.dest)}</span>`;
    return u.status === 'ok' && u.url ? `<a class="label lbl-ic ${cls}" href="${esc(u.url)}" target="_blank" rel="noopener" title="${esc(tip)}">${inner}</a>` : `<span class="label lbl-ic ${cls}" title="${esc(tip)}">${inner}</span>`;
  }).join(' ');
}
function uploadErrors(list) {
  return (list || []).filter((u) => u.status === 'failed').map((u) => `<div class="small bad-text">${esc(u.kind)} '${esc(u.dest)}': ${esc(u.message)}</div>`).join('');
}

/** Pick destinations and upload these export paths (vCenter folders or folders holding them). */
async function uploadDialog(paths, what) {
  let dests;
  try { dests = await api('GET', '/api/destinations'); } catch (e) { toast(e.message, 'error'); return; }
  if (!dests.length) {
    await modal({ title: 'Upload', body: `<p>No upload destination yet. Set up Box or Google Drive under <a href="#/uploads">Uploads</a> first.</p>`, ok: '', cancel: 'Close' });
    return;
  }
  const body = `<p>Uploads ${what}: one ZIP per vCenter (newest collection: workbook, CSV files, summary and debug log) into a folder named after the collection date. The anonymization map never leaves this server.</p>
    <div class="check-list" id="ud">${dests.map((d, i) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="ud-${i}" value="${esc(d.id)}" ${dests.length === 1 ? 'checked' : ''}><label for="ud-${i}">${esc(d.kind_label)} · <b>${esc(d.name)}</b>${d.last_test && !d.last_test.ok ? ' <span class="label label-danger">last test failed</span>' : ''}</label></div>`).join('')}</div>`;
  const id = await modal({
    title: 'Upload', body, ok: 'Upload', size: 'modal-lg',
    onOk: async (w) => {
      const chosen = $$('#ud input:checked', w).map((c) => c.value);
      if (!chosen.length) { toast('Choose at least one destination', 'warn'); return false; }
      const r = await api('POST', '/api/runs', { kind: 'upload', options: { destinations: chosen, paths } });
      return r.id;
    },
  });
  if (id && id !== true) location.hash = `#/runs/${id}`;
}

async function pageRuns(el) {
  const runs = await api('GET', '/api/runs');
  const rows = runs.map((r) => `<tr><td><a href="#/runs/${esc(r.id)}">${esc(fmtTime(r.created))}</a><div class="muted small mono">${esc(r.id)}</div></td>
    <td>${KIND[r.kind] || esc(r.kind)}${r.anonymized ? ' <span class="label label-purple">anonymized</span>' : ''}${r.schedule_name ? ` <a class="label lbl-ic" href="#/schedules" title="Started by this schedule">${ic('calendar')}<span>${esc(r.schedule_name)}</span></a>` : ''}</td>
    <td>${r.kind === 'upload' ? esc((r.options?.paths || []).map((x) => x === '.' ? 'all exports' : x).join(', ')) : `${esc(r.input)}${srcChip(r.options?.source) ? ` ${srcChip(r.options.source)}` : ''}`}</td><td>${statusHtml(r.status)}</td><td>${esc(runSummary(r))}</td><td class="nowrap">${r.finished ? fmtDur(r.seconds) : ''}</td>
    <td class="act">${['running', 'starting', 'stopping'].includes(r.status) ? `<button class="btn btn-sm btn-link" data-stop="${esc(r.id)}">${ic('stop')}Stop</button>` : `<button class="btn btn-sm btn-link" data-del="${esc(r.id)}">${ic('trash')}Remove</button>`}</td></tr>`).join('');
  el.innerHTML = `${head('Runs', 'Collections, connection tests and uploads started from this page or by a schedule. Removing a run here keeps its exported files.', `<a class="btn btn-primary" href="#/collect">${ic('play')}New collection</a><button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`)}
    ${runs.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Started</th><th>Type</th><th>List / folders</th><th>Status</th><th>Result</th><th>Duration</th><th class="right"></th></tr></thead><tbody>${rows}</tbody></table></div>` : emptyBox('history', 'No runs yet.', '<p><a class="btn btn-primary" href="#/collect">Start a collection</a></p>')}`;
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

function vcProgress(v, kind) {
  if (kind === 'upload') {
    if (['running', 'starting'].includes(v.status)) return `<div class="prog"><div class="bar ind"><i data-w="0"></i></div><span class="pct">Uploading</span></div>`;
    return statusHtml(v.status, { ok: 'Uploaded', failed: 'Upload failed' }[v.status]);
  }
  if ((v.uploads || []).some((u) => u.status === 'uploading')) return `<div class="prog"><div class="bar ind"><i data-w="0"></i></div><span class="pct">Uploading</span></div>`;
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
      r.schedule ? `<a class="btn btn-outline" href="#/schedules/${enc(r.schedule)}">${ic('calendar')}Schedule</a>` : '',
    ].join('');
    const o = r.options || {};
    const chips = r.kind === 'collect' ? [
      o.verify_tls === false ? '<span class="label label-warning">certificates not verified</span>' : '<span class="label">certificates verified</span>',
      o.anonymize ? '<span class="label label-purple">anonymized</span>' : '',
      o.csv ? '<span class="label">CSV files</span>' : '', o.xlsx === false ? '<span class="label">no workbook</span>' : '',
      o.get_file_info ? '<span class="label">vFileInfo</span>' : '', o.exclude_tags ? '<span class="label">no tags</span>' : '',
      o.exclude_custom_annotations ? '<span class="label">no custom attributes</span>' : '',
      `<span class="label">time zone: ${esc(r.timezone || 'local')}</span>`, `<span class="label">${esc(o.parallel)} at a time</span>`,
      (o.upload || []).length ? `<span class="label lbl-ic label-info">${ic('upload-cloud')}<span>upload to ${plural(o.upload.length, 'destination')}</span></span>` : '',
      o.keep > 0 ? `<span class="label lbl-ic">${ic('history')}<span>keeps the newest ${esc(o.keep)}</span></span>` : '',
      srcChip(o.source),
      o.source !== 'vcd' && Number(o.cert_warn_days ?? 30) !== 30 ? `<span class="label">certificates: ${esc(o.cert_warn_days)} days</span>` : '',
      (o.source === 'vcenter' || !o.source) && o.exclude_configuration ? '<span class="label">no configuration sheets</span>' : '',
      o.source === 'vcfops' && Number(o.password_warn_days ?? 14) !== 14 ? `<span class="label">passwords: ${esc(o.password_warn_days)} days</span>` : '',
    ].join('') : '';
    const col = r.kind === 'collect';
    const upl = r.kind === 'upload' || (o.upload || []).length > 0;
    const isUp = r.kind === 'upload';
    const rows = r.vcenters.map((v) => `<tr><td><div class="name-cell">${ic(isUp ? 'folder' : 'network-globe')}<span class="nm">${esc(v.vc)}</span></div>${v.version ? `<div class="muted small">${esc(v.version)}</div>` : ''}</td>
      <td>${vcProgress(v, r.kind)}</td>${col ? `<td class="nowrap">${o.source === 'vcfops' ? (v.instances || v.certificates ? `${plural(v.instances, 'instance')} · ${plural(v.certificates, 'certificate')}` : '') : isApi(o.source) ? `${(v.items || []).slice(0, 2).map(esc).join(' · ')}${v.findings ? `<div class="muted small">${plural(v.findings, 'finding')}</div>` : ''}` : (v.vms || v.hosts ? `${v.vms} VMs · ${v.hosts} hosts` : '')}</td><td class="nowrap">${v.seconds ? fmtDur(v.seconds) : ''}</td>` : ''}
      ${upl ? `<td>${uploadChips(v.uploads)}${uploadErrors(v.uploads)}</td>` : ''}
      ${isUp ? '' : `<td>${esc(v.message)}${v.warnings?.length ? `<div class="small warn-text">${plural(v.warnings.length, 'warning')}: ${esc(v.warnings[0])}${v.warnings.length > 1 ? ' …' : ''}</div>` : ''}${retentionHtml(v.retention)}</td>`}
      ${col || isUp ? `<td class="act">${v.export ? dl(`/api/files/download?path=${enc(v.export)}`, 'Workbook') : ''}${v.folder ? `<a class="btn btn-sm btn-link" href="#/exports?path=${enc(v.folder)}">${ic('folder-open')}Folder</a>` : ''}</td>` : ''}</tr>`).join('');
    const okN = r.vcenters.filter((v) => (col ? v.status.startsWith('ok') : v.status === 'ok')).length;
    const badN = r.vcenters.filter((v) => v.status === 'failed' || v.status === 'interrupted').length;
    const sub = isUp ? `Started ${esc(fmtTime(r.created))}${r.finished ? ` · ${fmtDur(r.seconds)}` : ''}`
      : `Started ${esc(fmtTime(r.created))} from <b>${esc(r.input)}</b>${r.schedule_name ? ` by schedule <b>${esc(r.schedule_name)}</b>` : ''}${r.finished ? ` · ${fmtDur(r.seconds)}` : ''}`;
    return `${head(KIND[r.kind] || r.kind, sub, actions)}
      <div class="stat-row"><div class="stat"><div class="k">Status</div><div class="v sm">${statusHtml(r.status)}</div></div>
        <div class="stat"><div class="k">${isUp ? 'Collections' : esc(srcHolds(o.source))}</div><div class="v">${r.vcenters.length}</div></div>
        <div class="stat"><div class="k">${isUp ? 'Uploaded' : col ? 'Collected' : 'Reachable'}</div><div class="v">${okN}</div></div>
        <div class="stat"><div class="k">Failed</div><div class="v">${badN}</div></div>
        ${col && isApi(o.source) ? `<div class="stat"><div class="k">Findings</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.findings || 0), 0)}</div></div>`
    : col && o.source === 'vcfops' ? `<div class="stat"><div class="k">Instances / certificates</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.instances || 0), 0)} / ${r.vcenters.reduce((a, v) => a + (v.certificates || 0), 0)}</div></div>`
      : col ? `<div class="stat"><div class="k">VMs / hosts</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.vms || 0), 0)} / ${r.vcenters.reduce((a, v) => a + (v.hosts || 0), 0)}</div></div>` : ''}
        ${upl && !isUp ? `<div class="stat"><div class="k">Uploads</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.uploads || []).filter((u) => u.status === 'ok').length, 0)}</div></div>` : ''}
        ${col && o.keep > 0 ? `<div class="stat"><div class="k">Older deleted</div><div class="v">${r.vcenters.reduce((a, v) => a + (v.retention?.deleted?.length || 0), 0)}</div></div>` : ''}</div>
      ${r.message ? alertBox(r.status === 'failed' || r.status === 'interrupted' ? 'error' : 'info', esc(r.message)) : ''}
      ${chips ? `<div class="chips mb-14">${chips}</div>` : ''}
      <div class="table-wrap"><table class="table table-compact"><thead><tr><th>${isUp ? 'Collection' : srcShort(o.source)}</th><th>Progress</th>${col ? '<th>Inventory</th><th>Time</th>' : ''}${upl ? '<th>Upload</th>' : ''}${isUp ? '' : '<th>Message</th>'}${col || isUp ? '<th class="right">Files</th>' : ''}</tr></thead><tbody>${rows || '<tr><td colspan="6" class="muted">Waiting for the collector to start…</td></tr>'}</tbody></table></div>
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
        if (was) toast(`${KIND[r.kind] || 'Run'} finished: ${runSummary(r)}`, r.status === 'completed' ? 'success' : 'warn');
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

function cliPreview(o, m, dests = []) {
  const a = ['veat-collector collect', `-i ${m.inputs_dir}/${o.input || '<list.csv>'}`, `-o ${m.exports_dir}${o.output ? `/${o.output}` : ''}`];
  if (o.source && o.source !== 'vcenter') a.push(`--source ${o.source}`);
  a.push(`--parallel ${o.parallel}`);
  if (o.verify_tls) o.ca.forEach((c) => a.push(`--ca-bundle ${m.data_dir}/ca/${c}`)); else a.push('--bypass-ssl-check');
  a.push(`--timeout ${o.timeout}`);
  if (o.use_env_proxy) a.push('--use-env-proxy');
  if (o.anonymize) { a.push('--anonymize'); if (o.anon_stable_key) a.push(`--anon-key-file ${m.data_dir}/keys/anon.key`); if (o.anon_map) a.push(`--anon-map ${m.data_dir}/maps/<run>.csv`); }
  if (o.csv) a.push('--csv'); if (!o.xlsx) a.push('--no-xlsx');
  const vc = o.source === 'vcenter' || !o.source;
  if (vc && o.exclude_tags) a.push('--exclude-tags'); if (vc && o.exclude_custom_annotations) a.push('--exclude-custom-annotations');
  if (vc && o.get_file_info) a.push('--get-file-info');
  if (vc && o.exclude_configuration) a.push('--exclude-configuration');
  if (o.timezone && o.timezone !== 'local') a.push(`--timezone ${o.timezone}`);
  (o.upload || []).forEach((id) => { const x = dests.find((y) => y.id === id); if (x) a.push(`--upload ${/^[\w.-]+$/.test(x.name) ? x.name : `'${x.name.replace(/'/g, "'\\''")}'`}`); });
  if (o.keep > 0) a.push(`--keep ${o.keep}`);
  const d = m.defaults;
  [['vm_batch', '--vm-batch'], ['vm_parallel', '--vm-parallel'], ['health_disk_free', '--health-disk-free'], ['health_datastore_free', '--health-datastore-free'], ['health_vcpu_per_core', '--health-vcpu-per-core'], ['health_vms_per_datastore', '--health-vms-per-datastore']]
    .forEach(([k, f]) => { if (vc && Number(o[k]) !== Number(d[k])) a.push(`${f} ${o[k]}`); });
  [['cert_warn_days', '--cert-warn-days', o.source !== 'vcd'], ['password_warn_days', '--password-warn-days', o.source === 'vcfops']]
    .forEach(([k, f, on]) => { if (on && Number(o[k]) !== Number(d[k])) a.push(`${f} ${o[k]}`); });
  return a.join(' ');
}

async function pageCollect(el) { return collectForm(el, null); }

const WEEKDAYS = [[1, 'Mon'], [2, 'Tue'], [3, 'Wed'], [4, 'Thu'], [5, 'Fri'], [6, 'Sat'], [7, 'Sun']];
function browserZone() { try { return Intl.DateTimeFormat().resolvedOptions().timeZone || ''; } catch (e) { return ''; } }

/** The collection form; with `sched` it edits a schedule (same options plus when to run). */
async function collectForm(el, sched) {
  const m = S.meta;
  const [inputs, cas, active, dests] = await Promise.all([api('GET', '/api/inputs'), api('GET', '/api/ca'), api('GET', '/api/runs?active=1'), api('GET', '/api/destinations')]);
  const want = qs().get('input');
  const d = sched ? { ...m.defaults, ...sched.options } : m.defaults;
  const usable = inputs.filter((i) => !i.error);
  // the list asked for (Collect on Data Sources) decides the source; otherwise the saved one
  const wanted = usable.find((i) => i.name === want);
  const src0 = wanted ? wanted.source : (d.source || 'vcenter');
  const listOpts = (src) => {
    const l = usable.filter((i) => i.source === src);
    return l.length ? l.map((i) => [i.name, `${i.name} (${srcCount(i.vcenters, src)})`]) : [['', `No ${srcShort(src)} list uploaded`]];
  };
  const list0 = want || (sched && d.input) || '';
  const running = sched ? null : active.find((r) => r.kind === 'collect');
  const sz = sched ? (sched.timezone || (m.timezones.includes(browserZone()) ? browserZone() : 'local')) : '';
  const schedSet = sched ? `<div class="fieldset"><h3>${ic('calendar')}Schedule</h3><p class="hint">The web service starts this collection at these times. One collection runs at a time: a schedule that comes due during another collection waits for it (up to an hour).</p>
        ${field('s-name', 'Name', `<input class="clr-input" id="s-name" maxlength="64" value="${esc(sched.name || '')}" placeholder="e.g. Weekly production">`)}
        ${toggle('s-enabled', 'Enabled', sched.enabled !== false, 'Off keeps the schedule without running it.')}
        ${field('s-freq', 'Repeat', select('s-freq', [['daily', 'Every day'], ['weekly', 'Weekly, on chosen days'], ['monthly', 'Monthly, on a day of the month']], sched.frequency || 'weekly'))}
        <div class="clr-form-control" data-f="s-days"><label class="clr-control-label">Days</label><div class="clr-control-container"><div class="day-row" id="s-days">${WEEKDAYS.map(([n, t]) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="sd-${n}" value="${n}" ${(sched.weekdays || [7]).includes(n) ? 'checked' : ''}><label for="sd-${n}">${t}</label></div>`).join('')}</div><span class="clr-subtext" data-help=""></span></div></div>
        ${field('s-mday', 'Day of the month', select('s-mday', [...Array.from({ length: 31 }, (_, i) => [i + 1, String(i + 1)]), [-1, 'Last day']], sched.monthday || 1), 'Day 29-31 runs on the last day in shorter months.')}
        ${field('s-time', 'Time', `<input class="clr-input" type="time" id="s-time" value="${esc(sched.time || '02:00')}">`, '24-hour clock')}
        ${field('s-tz', 'Time zone', select('s-tz', [['local', `Server local time (${m.server_zone}, UTC${m.server_offset})`], ['UTC', 'UTC'], ...m.timezones.map((z) => [z, z])], sz))}
        <div class="clr-form-control"><label class="clr-control-label">Next runs</label><div class="clr-control-container"><div id="s-next" class="next-runs muted">…</div></div></div>
      </div>` : '';
  const upSet = `<div class="fieldset"><h3>${ic('upload-cloud')}Upload</h3><p class="hint">After each server, its collection goes up as one ZIP (workbook, CSV files, summary and debug log) into a folder named after the collection date. The anonymization map never leaves this server.</p>
        <div class="clr-form-control" data-f="o-up"><label class="clr-control-label">Upload to</label><div class="clr-control-container">
          <div class="check-list" id="o-up">${dests.length ? dests.map((x) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="up-${esc(x.id)}" value="${esc(x.id)}" ${(d.upload || []).includes(x.id) ? 'checked' : ''}><label for="up-${esc(x.id)}">${esc(x.kind_label)} · <b>${esc(x.name)}</b>${x.last_test && !x.last_test.ok ? ' <span class="label label-danger">last test failed</span>' : ''}</label></div>`).join('') : '<span class="muted">No destination yet.</span>'}</div>
          <span class="clr-subtext">Set up Box or Google Drive under <a href="#/uploads">Uploads</a>.</span></div></div>
      </div>`;
  const keepSet = `<div class="fieldset"><h3>${ic('history')}Retention</h3><p class="hint">After each server is collected (and uploaded), its older collections are deleted: the workbooks and CSV files here, and their ZIPs in the destinations chosen under Upload, which go to the Box or Google Drive trash. The newest collections, the summary and the debug log always stay. When an upload fails, nothing is deleted for that server.</p>
        ${toggle('o-keepon', 'Keep only the newest collections', (d.keep || 0) > 0, 'Off keeps every collection.')}
        <div id="keep-opts">${field('o-keep', 'Collections to keep per server', `<input class="clr-input" type="number" id="o-keep" min="1" max="1000" value="${(d.keep || 0) > 0 ? d.keep : (sched ? 4 : 10)}">`, '1 to 1000, the newest included. To move older ZIPs to the trash, the service account needs the Editor role in Box and Content manager in Google Drive.')}</div>
      </div>`;
  el.innerHTML = `${sched ? head(sched.id ? `Schedule: ${sched.name}` : 'New schedule', 'When to run, and every option of <span class="mono">veat-collector collect</span> for each run.') : head('New collection', 'Every option of <span class="mono">veat-collector collect</span>. The defaults match the command line.')}
    ${running ? alertBox('warn', `Collection <a href="#/runs/${esc(running.id)}">${esc(running.id)}</a> is still running. One collection runs at a time.`) : ''}
    ${usable.length ? '' : alertBox('info', 'Upload a list of servers first: <a href="#/inputs">Data Sources</a>.')}
    <div class="form-grid"><form class="clr-form clr-form-horizontal v-form" id="cf" novalidate>
      ${schedSet}
      <div class="fieldset"><h3>${ic('list')}Source</h3><p class="hint">The list holds FQDN, IP, user name and password per server (up to 50 collected at the same time).</p>
        ${field('o-source', 'Collect from', select('o-source', SOURCES, src0), '<span id="src-hint"></span>')}
        ${field('o-input', 'List', select('o-input', listOpts(src0), list0), '<span id="list-hint"><a href="#/inputs">Upload or manage lists</a></span>')}
        ${field('o-parallel', 'Servers at the same time', `<input class="clr-input" type="number" id="o-parallel" min="1" max="50" value="${d.parallel}">`, '1 to 50')}
      </div>
      <div class="fieldset"><h3>${ic('lock')}Connection</h3>
        ${toggle('o-verify', 'Verify certificates', d.verify_tls, 'Off skips certificate checks (--bypass-ssl-check).')}
        <div class="clr-form-control" data-f="o-ca"><label class="clr-control-label">Trusted CA certificates</label><div class="clr-control-container">
          <div class="check-list" id="o-ca">${cas.length ? cas.map((c) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="ca-${esc(c.name)}" value="${esc(c.name)}" ${(d.ca || []).includes(c.name) ? 'checked' : ''}><label for="ca-${esc(c.name)}">${esc(c.name)} <span class="muted small">${esc(c.certs[0]?.subject || '')}</span></label></div>`).join('') : '<span class="muted">None uploaded: the system trust store is used.</span>'}</div>
          <span class="clr-subtext">Add your VMCA root certificates under <a href="#/certificates">Certificates</a>.</span></div></div>
        ${field('o-timeout', 'Request timeout (seconds)', `<input class="clr-input" type="number" id="o-timeout" min="30" max="3600" value="${d.timeout}">`, '30 to 3600')}
        ${toggle('o-proxy', 'Use the server proxy settings', d.use_env_proxy, 'Off connects to vCenter directly (HTTPS_PROXY is ignored).')}
      </div>
      <div class="fieldset"><h3>${ic('xls-file')}Output</h3>
        ${field('o-output', 'Output folder', `<input class="clr-input" id="o-output" placeholder="(Exports, the top folder)" value="${esc(d.output)}">`, 'Optional sub-folder of Exports, e.g. <span class="mono">2026-Q4</span>. Letters, digits, . - _')}
        ${toggle('o-xlsx', 'Workbook (.xlsx)', d.xlsx, '<span id="xlsx-hint"></span>')}
        ${toggle('o-csv', 'CSV files', d.csv, 'One CSV file per sheet, in a folder named after the workbook of the same run.')}
        ${field('o-tz', 'Time zone for timestamps', tzOptions(m, d.timezone), 'Timestamps and file names use this time zone; Photon OS servers usually run in UTC.')}
      </div>
      ${upSet}
      ${keepSet}
      <div class="fieldset vc-only"><h3>${ic('details')}Content</h3>
        ${toggle('o-tags', 'vSphere tags', !d.exclude_tags, 'Off = --exclude-tags.')}
        ${toggle('o-attrs', 'Custom attributes', !d.exclude_custom_annotations, 'Off = --exclude-custom-annotations.')}
        ${toggle('o-fileinfo', 'Datastore files (vFileInfo)', d.get_file_info, 'Browses every datastore (--get-file-info). Slow on large estates; needs Datastore.Browse.')}
        ${toggle('o-config', 'Configuration sheets', !d.exclude_configuration, 'Cluster, switch and host settings, vLCM images, vSAN, storage policies, roles and permissions, DNS lookups, for as-built reports. Off = --exclude-configuration.')}
      </div>
      <div class="fieldset"><h3>${ic('shield-check')}Anonymization</h3><p class="hint" id="anon-hint">Replaces VM names, VM IP addresses, ESX host names, ESX IP addresses and Supervisor addresses (API endpoints, control plane IPs) with pseudonyms in every file. Network CIDRs and IP ranges stay as they are.</p>
        ${toggle('o-anon', 'Anonymize', d.anonymize)}
        <div id="anon-opts">${toggle('o-stable', 'Same pseudonyms every run', d.anon_stable_key, 'Uses the key under Anonymization, so a VM keeps its pseudonym across runs and vCenters.')}
        ${toggle('o-map', 'Keep a private map', d.anon_map, 'Original ↔ pseudonym table, stored on the server only (never in Exports).')}</div>
      </div>
      <div class="fieldset vc-only"><h3>${ic('dashboard')}Performance</h3>
        ${field('o-batch', 'VMs per request', `<input class="clr-input" type="number" id="o-batch" min="1" max="1000" value="${d.vm_batch}">`, '1 to 1000 (default 100)')}
        ${field('o-vmpar', 'VM requests in flight per vCenter', `<input class="clr-input" type="number" id="o-vmpar" min="1" max="16" value="${d.vm_parallel}">`, '1 to 16 (default 4)')}
      </div>
      <div class="fieldset vc-only"><h3>${ic('warning-standard')}vHealth thresholds</h3>
        ${field('o-hdisk', 'Guest disk free below (%)', `<input class="clr-input" type="number" id="o-hdisk" min="0" max="100" value="${d.health_disk_free}">`)}
        ${field('o-hds', 'Datastore free below (%)', `<input class="clr-input" type="number" id="o-hds" min="0" max="100" value="${d.health_datastore_free}">`)}
        ${field('o-hcpu', 'Running vCPUs per core above', `<input class="clr-input" type="number" step="0.5" id="o-hcpu" min="0.5" max="64" value="${d.health_vcpu_per_core}">`)}
        ${field('o-hvms', 'VMs per datastore above', `<input class="clr-input" type="number" id="o-hvms" min="1" max="100000" value="${d.health_vms_per_datastore}">`)}
      </div>
      <div class="fieldset cert-only"><h3>${ic('warning-standard')}Expiry warnings</h3><p class="hint">Certificates (and VCF Operations passwords) that expire within these windows are marked Expiring on their sheets and listed on the health sheet; those already past are marked Expired.</p>
        ${field('o-certwarn', 'Certificates expiring within (days)', `<input class="clr-input" type="number" id="o-certwarn" min="1" max="3650" value="${d.cert_warn_days}">`, '1 to 3650 (default 30, --cert-warn-days)')}
        <div class="ops-only">${field('o-pwwarn', 'Passwords expiring within (days)', `<input class="clr-input" type="number" id="o-pwwarn" min="1" max="3650" value="${d.password_warn_days}">`, '1 to 3650 (default 14, --password-warn-days)')}</div>
      </div>
    </form>
    <div class="side-panel"><div class="card"><div class="card-header">${ic(sched ? 'calendar' : 'play')}${sched ? 'Save' : 'Start'}</div><div class="card-block">
      <p class="muted small mt-0">Files go to <span class="mono" id="dest"></span>, one folder per server, with a debug log each.</p>
      <div class="row-gap">${sched ? `<button class="btn btn-primary" id="save" ${usable.length ? '' : 'disabled'}>${ic('check')}Save schedule</button><a class="btn btn-outline" href="#/schedules">Cancel</a>`
        : `<button class="btn btn-primary" id="go" ${usable.length && !running ? '' : 'disabled'}>${ic('play')}Start collection</button>`}
        <button class="btn btn-outline" id="test" ${usable.length ? '' : 'disabled'}>${ic('network-globe')}Test connections</button></div>
      ${sched ? '' : `<button id="reset" class="btn btn-link btn-sm ml-0">${ic('refresh')}Reset to defaults</button><button id="as-sched" class="btn btn-link btn-sm ml-0">${ic('calendar')}Save as a schedule</button>`}
      <div class="section-title mt-14">Command line equivalent</div>
      <div class="cmd-wrap"><pre class="cmd" id="cli"></pre><button class="btn btn-sm btn-link copy" id="copy">${ic('copy')}</button></div>
    </div></div></div></div>`;
  bindToggles(el);
  const v = (id) => $(`#${id}`, el);
  const read = () => ({
    source: v('o-source').value, input: v('o-input').value, output: v('o-output').value.trim(), parallel: Number(v('o-parallel').value),
    verify_tls: v('o-verify').checked, ca: $$('#o-ca input:checked', el).map((c) => c.value), timeout: Number(v('o-timeout').value), use_env_proxy: v('o-proxy').checked,
    anonymize: v('o-anon').checked, anon_stable_key: v('o-stable').checked, anon_map: v('o-map').checked,
    csv: v('o-csv').checked, xlsx: v('o-xlsx').checked, exclude_tags: !v('o-tags').checked, exclude_custom_annotations: !v('o-attrs').checked,
    get_file_info: v('o-fileinfo').checked, exclude_configuration: !v('o-config').checked, timezone: v('o-tz').value,
    vm_batch: Number(v('o-batch').value), vm_parallel: Number(v('o-vmpar').value),
    health_disk_free: Number(v('o-hdisk').value), health_datastore_free: Number(v('o-hds').value), health_vcpu_per_core: Number(v('o-hcpu').value), health_vms_per_datastore: Number(v('o-hvms').value),
    cert_warn_days: Number(v('o-certwarn').value), password_warn_days: Number(v('o-pwwarn').value),
    upload: $$('#o-up input:checked', el).map((c) => c.value),
    keep: v('o-keepon').checked ? Number(v('o-keep').value) : 0,
  });
  const readSched = () => ({
    name: v('s-name').value.trim(), enabled: v('s-enabled').checked, frequency: v('s-freq').value, time: v('s-time').value,
    weekdays: $$('#s-days input:checked', el).map((c) => Number(c.value)), monthday: Number(v('s-mday').value), timezone: v('s-tz').value,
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
      ['o-certwarn', Number.isInteger(o.cert_warn_days) && o.cert_warn_days >= 1 && o.cert_warn_days <= 3650, 'Use a whole number from 1 to 3650'],
      ['o-pwwarn', Number.isInteger(o.password_warn_days) && o.password_warn_days >= 1 && o.password_warn_days <= 3650, 'Use a whole number from 1 to 3650'],
      ['o-csv', o.xlsx || o.csv, 'Choose the workbook, CSV files or both'],
      ['o-keep', !v('o-keepon').checked || (Number.isInteger(o.keep) && o.keep >= 1 && o.keep <= 1000), 'Use a whole number from 1 to 1000'],
    ];
    let ok = true;
    rules.forEach(([id, good, msg]) => { setErr(el, id, good ? '' : msg); if (!good) ok = false; });
    return ok;
  };
  const refresh = () => {
    const o = read();
    $('#anon-opts', el).classList.toggle('hidden', !o.anonymize);
    $('[data-f="o-ca"]', el).classList.toggle('hidden', !o.verify_tls);
    const vcd = o.source === 'vcd';
    const ops = o.source === 'vcfops';
    const jsn = isApi(o.source);
    $$('.vc-only', el).forEach((f) => f.classList.toggle('hidden', vcd || ops || jsn));
    $$('.ops-only', el).forEach((f) => f.classList.toggle('hidden', !ops));
    $$('.cert-only', el).forEach((f) => f.classList.toggle('hidden', vcd));
    $('#src-hint', el).innerHTML = vcd
      ? 'A provider account of the System organization (<span class="mono">name@System</span>; the bare name gets <span class="mono">@System</span>) reads the provider configuration and every tenant.'
      : ops ? 'VCF Operations 9.1 or later. A local account, or <span class="mono">SOURCE\\user</span> for an account of an authentication source, with read access to fleet management and the VCF integrations.'
        : jsn ? esc(SRC_HINTS[o.source] || '')
          : 'An account that sees the whole inventory (the Read-only role at the root is enough).';
    $('#xlsx-hint', el).innerHTML = vcd ? 'VEAT-Collector_vcd_export_&lt;Cloud Director&gt;_&lt;date&gt;.xlsx: provider and tenant sheets.'
      : ops ? `VEAT-Collector_vcfops_export_&lt;VCF Operations&gt;_&lt;date&gt;.xlsx, ${esc(m.vcfops_sheets || '')} sheets: fleet, instances, domains, management services, certificates and passwords.`
        : jsn ? `VEAT-Collector_${o.source}_export_&lt;${esc(srcShort(o.source))}&gt;_&lt;date&gt;.xlsx, ${esc((m.api_sheets || {})[o.source] || '')} sheets.`
          : `VEAT-Collector_export_all_&lt;vCenter&gt;_&lt;date&gt;.xlsx, ${esc(m.sheets || '')} sheets.`;
    $('#anon-hint', el).innerHTML = ops
      ? 'Replaces ESX host names and ESX IP addresses with pseudonyms in every file: in certificates, password accounts, policy components and the inventory. Appliance names (vCenter, NSX, SDDC Manager, VCF Operations) stay.'
      : jsn ? 'Replaces ESX host names and addresses (NSX host transport nodes, SDDC Manager hosts), VM names (protected and replicated VMs) and pool member addresses with pseudonyms. Appliance names and networks stay.'
        : 'Replaces VM names, VM IP addresses, ESX host names, ESX IP addresses and Supervisor addresses (API endpoints, control plane IPs) with pseudonyms in every file. Network CIDRs and IP ranges stay as they are.';
    $('#keep-opts', el).classList.toggle('hidden', !v('o-keepon').checked);
    $('#cli', el).textContent = cliPreview(o, m, dests);
    $('#dest', el).textContent = `${m.exports_dir}${o.output ? `/${o.output}` : ''}`;
    validate(o);
    return o;
  };
  const form = $('.form-grid', el);
  const fillLists = () => {
    const src = v('o-source').value; const cur = v('o-input').value;
    const opts = listOpts(src);
    v('o-input').innerHTML = opts.map(([val, t]) => `<option value="${esc(val)}">${esc(t)}</option>`).join('');
    if (opts.some(([val]) => val === cur)) v('o-input').value = cur;
    $('#list-hint', el).innerHTML = opts[0][0] ? '<a href="#/inputs">Upload or manage lists</a>'
      : `Upload a ${srcShort(src)} list under <a href="#/inputs">Data Sources</a> first.`;
  };
  v('o-source').addEventListener('change', fillLists);
  fillLists();
  form.addEventListener('input', refresh); form.addEventListener('change', refresh);
  refresh();
  $('#copy', el).onclick = () => copyText($('#cli', el).textContent);
  if (sched) {
    let pt = null; let seq = 0;
    const showWhen = () => {
      const f = v('s-freq').value;
      $('[data-f="s-days"]', el).classList.toggle('hidden', f !== 'weekly');
      $('[data-f="s-mday"]', el).classList.toggle('hidden', f !== 'monthly');
      clearTimeout(pt);
      pt = setTimeout(async () => {
        if (!$('#s-freq', el)) return; // the page has moved on
        const sc = readSched(); const my = ++seq;
        if (sc.frequency === 'weekly' && !sc.weekdays.length) { $('#s-next', el).textContent = 'Choose at least one day.'; return; }
        try {
          const p = await api('POST', '/api/schedules/preview', { frequency: sc.frequency, time: sc.time, weekdays: sc.weekdays, monthday: sc.monthday, timezone: sc.timezone }, { quiet: true });
          if (my === seq && $('#s-next', el)) $('#s-next', el).innerHTML = `<div class="small">${esc(p.describe)}</div>${p.next.map((x) => `<div class="mono small">${esc(x.label)}</div>`).join('')}`;
        } catch (e) { if ($('#s-next', el)) $('#s-next', el).textContent = e.message; }
      }, 250);
    };
    ['s-freq', 's-time', 's-tz', 's-mday'].forEach((i) => v(i).addEventListener('change', showWhen));
    v('s-time').addEventListener('input', showWhen);
    $$('#s-days input', el).forEach((c) => c.addEventListener('change', showWhen));
    showWhen();
    $('#save', el).onclick = async () => {
      const o = refresh(); const sc = readSched();
      setErr(el, 's-name', sc.name ? '' : 'Give the schedule a name');
      setErr(el, 's-days', sc.frequency === 'weekly' && !sc.weekdays.length ? 'Choose at least one day' : '');
      if (!sc.name || (sc.frequency === 'weekly' && !sc.weekdays.length)) { toast('Some values need attention (marked in red)', 'warn'); return; }
      if (!o.input) { toast('Choose a list', 'warn'); return; }
      if (!validate(o)) { toast('Some values need attention (marked in red)', 'warn'); return; }
      $('#save', el).disabled = true;
      try {
        if (sched.id) await api('PUT', `/api/schedules/${sched.id}`, { ...sc, options: o });
        else await api('POST', '/api/schedules', { ...sc, options: o });
        toast('Schedule saved'); location.hash = '#/schedules';
      } catch (e) { toast(e.message, 'error'); $('#save', el).disabled = false; }
    };
  } else {
    $('#reset', el).onclick = (e) => { e.preventDefault(); route(); };
    $('#as-sched', el).onclick = (e) => { e.preventDefault(); const o = refresh(); try { sessionStorage.setItem('veatc.schedDraft', JSON.stringify(o)); } catch (x) { /* private mode */ } location.hash = '#/schedules/new'; };
  }
  if (!sched) $('#go', el).onclick = async () => {
    const o = refresh();
    if (!o.input) { toast('Choose a list', 'warn'); return; }
    if (!validate(o)) { toast('Some values need attention (marked in red)', 'warn'); return; }
    $('#go', el).disabled = true;
    try { const r = await api('POST', '/api/runs', { kind: 'collect', options: o }); location.hash = `#/runs/${r.id}`; } catch (e) { toast(e.message, 'error'); $('#go', el).disabled = false; }
  };
  $('#test', el).onclick = async () => {
    const o = refresh();
    try {
      const r = await api('POST', '/api/runs', { kind: 'check', options: { source: o.source, input: o.input, parallel: o.parallel, verify_tls: o.verify_tls, ca: o.ca, timeout: o.timeout, use_env_proxy: o.use_env_proxy } });
      location.hash = `#/runs/${r.id}`;
    } catch (e) { toast(e.message, 'error'); }
  };
}

// ---------------------------------------------------------------- Data Sources (lists of vCenters, Cloud Directors or VCF Operations)
async function pageInputs(el) {
  const list = await api('GET', '/api/inputs');
  const rows = list.map((i) => `<tr><td><div class="name-cell">${ic('list')}<span class="nm">${esc(i.name)}</span></div></td>
    <td class="nowrap">${srcLabel(i.source)}</td>
    <td>${i.error ? `<span class="st bad">${ic('error-standard')}Not usable</span><div class="small">${esc(i.error)}</div>` : srcCount(i.vcenters, i.source)}${i.warnings.length ? `<div class="small warn-text">${i.warnings.map(esc).join('<br>')}</div>` : ''}</td>
    <td class="nowrap">${fmtTime(i.uploaded)}</td><td class="nowrap">${fmtSize(i.size)}</td>
    <td class="act">${i.error ? '' : `<button class="btn btn-sm btn-link" data-prev="${esc(i.name)}">${ic('eye')}View</button><button class="btn btn-sm btn-link" data-test="${esc(i.name)}">${ic('network-globe')}Test</button><a class="btn btn-sm btn-link" href="#/collect?input=${enc(i.name)}">${ic('play')}Collect</a>`}<button class="btn btn-sm btn-link" data-src="${esc(i.name)}" data-cur="${esc(i.source)}">${ic('pencil')}Change source</button><button class="btn btn-sm btn-link" data-del="${esc(i.name)}">${ic('trash')}Delete</button></td></tr>`).join('');
  const tplMenu = `<div class="dropdown" id="tpl-dd"><button class="btn btn-outline" id="tpl-btn" type="button">${ic('download')}Templates</button><div class="dropdown-menu" id="tpl-menu">${Object.entries(SRC).map(([k, x]) => `<a class="dropdown-item" href="/api/template${k === 'vcenter' ? '' : `?source=${k}`}" download>${esc(x.product)}</a>`).join('')}</div></div>`;
  el.innerHTML = `${head('Data Sources', 'CSV files with the servers to collect: <span class="mono">fqdn, ip, username, password</span> and an optional <span class="mono">port</span>. A list holds one kind (vCenter, Cloud Director, VCF Operations, NSX Manager, SDDC Manager, VCF Automation, Avi Load Balancer, VCF Protection and Recovery or VCF Operations for logs), chosen when you upload it; New collection and Schedules offer only the lists of the source you pick. Each template says which account its source needs. Passwords are stored on the server readable by the service only, and are never shown or downloadable.', tplMenu)}
    <div class="card"><div class="card-header">${ic('upload')}Upload a list</div><div class="card-block">
      <form class="clr-form clr-form-horizontal v-form" id="up" novalidate>
        ${field('u-source', 'The list holds', select('u-source', SRC_LISTS, 'vcenter'))}
        ${field('u-file', 'CSV file', '<input type="file" id="u-file" accept=".csv,text/csv">', 'Checked with the same rules as the command line; errors name the line.')}
        ${field('u-name', 'Save as', '<input class="clr-input" id="u-name" placeholder="(file name)">', 'Optional name, e.g. production.csv')}
        <div class="clr-form-control"><label class="clr-control-label"></label><div class="clr-control-container"><div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="u-replace"><label for="u-replace">Replace a list with the same name</label></div></div></div>
        <div class="row-gap mt-18"><button class="btn btn-primary" type="submit">${ic('upload')}Upload</button></div>
        <div id="u-err" class="mt-12"></div>
      </form></div></div>
    <div class="section-title">${ic('list')}Lists</div>
    ${list.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Name</th><th>Source</th><th>Servers</th><th>Uploaded</th><th>Size</th><th></th></tr></thead><tbody>${rows}</tbody></table></div>` : emptyBox('list', 'No lists uploaded yet.')}`;
  $('#tpl-btn', el).onclick = (e) => { e.stopPropagation(); $('#tpl-dd', el).classList.toggle('open'); };
  document.addEventListener('click', () => $('#tpl-dd', el)?.classList.remove('open'), { once: true });
  $('#up', el).onsubmit = async (e) => {
    e.preventDefault();
    const f = $('#u-file', el).files[0];
    if (!f) { toast('Choose a CSV file', 'warn'); return; }
    const fd = new FormData(); fd.append('file', f); fd.append('name', $('#u-name', el).value.trim()); fd.append('replace', $('#u-replace', el).checked ? '1' : '0'); fd.append('source', $('#u-source', el).value);
    try {
      const r = await api('POST', '/api/inputs', fd);
      toast(`${r.name}: ${srcCount(r.vcenters, r.source)}`);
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
  $$('[data-test]', el).forEach((b) => { b.onclick = () => testList(b.dataset.test, list.find((i) => i.name === b.dataset.test)?.source); });
  $$('[data-src]', el).forEach((b) => { b.onclick = async () => {
    const name = b.dataset.src;
    const r = await modal({ title: 'Change source', ok: 'Save',
      body: `<p>What does <b>${esc(name)}</b> hold?</p><div class="clr-form v-form">${field('c-source', 'The list holds', select('c-source', SRC_LISTS, b.dataset.cur))}</div>`,
      onOk: async (w) => api('POST', `/api/inputs/${enc(name)}/source`, { source: $('#c-source', w).value }) });
    if (r) { toast(`${name}: ${srcHolds(r.source)}`); route(); }
  }; });
}

async function testList(name, source = 'vcenter') {
  const cas = await api('GET', '/api/ca');
  const body = `<p class="muted">Signs in to every ${srcShort(source)} of <b>${esc(name)}</b> and checks what the account can read. Nothing is written.</p>
    <div class="clr-form v-form">${toggle('t-verify', 'Verify certificates', true)}
    <div id="t-ca" class="check-list ca-pick">${cas.map((c) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="tca-${esc(c.name)}" value="${esc(c.name)}" checked><label for="tca-${esc(c.name)}">${esc(c.name)}</label></div>`).join('') || '<span class="muted small">No CA certificates uploaded: the system trust store is used.</span>'}</div></div>`;
  await modal({ title: 'Test connections', body, ok: 'Start test', onOk: async (w) => {
    const r = await api('POST', '/api/runs', { kind: 'check', options: { input: name, source, verify_tls: $('#t-verify', w).checked, ca: $$('#t-ca input:checked', w).map((c) => c.value) } });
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
    const sheetList = (list) => list.map((s) => `<details class="sheet"><summary>${ic('angle')}<span>${esc(s.sheet)}</span><span class="muted small">${s.columns.length} columns</span></summary><div class="cols">${s.columns.map((c) => `<span class="label">${esc(c)}</span>`).join('')}</div></details>`).join('');
    const apiDesc = {
      nsx: 'the manager cluster and its settings, compute managers, transport zones, uplink and transport node profiles, host and edge transport nodes, edge clusters, tier-0 and tier-1 gateways with interfaces, BGP and static routes, segments, the VPC model (projects, VPCs, subnets, transit gateways, external connections, IP blocks, connectivity profiles), distributed and gateway firewall, groups, NAT, certificates, licenses, role bindings, identity sources and open alarms',
      sddcm: 'workload domains, clusters and their distributed switches and port groups, hosts, network pools, vCenters, NSX clusters, edge clusters, application virtual networks, DNS, NTP, proxy, depot, backup, certificate authorities, certificates, releases, cluster images and users',
      vcfa: 'organizations, regions, zones, Supervisors, region quotas and namespaces, storage policies and classes, VM classes, provider gateways, IP spaces, edge clusters, content libraries, vCenters, NSX Managers and identity providers',
      avi: 'the controller cluster and settings, clouds, Service Engine groups and engines, virtual services with VIPs, pools, networks, IPAM/DNS profiles, VRF contexts, certificates, authentication profiles and licenses',
      recovery: 'the Site Recovery server, pairings, protection groups and their VMs, recovery plans, inventory mappings, array managers and vSphere Replication replications',
      logs: 'version, cluster VIPs and nodes, NTP, authentication providers, vCenter integrations, the VCF Operations integration, log forwarders, licenses, content packs, agent groups and user groups',
    };
    const apiSections = Object.entries(l.api_sheets || {}).map(([k, list]) => `<h3>${esc(SRC[k]?.product || k)} workbook</h3><p class="muted">A ${esc(SRC[k]?.product || k)} collection writes VEAT-Collector_${esc(k)}_export_&lt;server&gt;_&lt;date&gt;.xlsx with ${list.length} sheets: ${esc(apiDesc[k] || '')}, then the health findings and the metadata. Every sheet ends with the server it comes from.</p>${sheetList(list)}`).join('');
    t.innerHTML = `<h3 class="mt-0">vCenter workbook</h3><p class="muted">The workbook has ${l.sheets.length} sheets in this order. Custom attributes and tag categories become extra columns at fixed places. The configuration sheets (vClusterConfig to vDNS) feed as-built reports; --exclude-configuration leaves them empty.</p>
      ${sheetList(l.sheets)}
      <h3>Cloud Director workbook</h3><p class="muted">A Cloud Director collection writes VEAT-Collector_vcd_export_&lt;Cloud Director&gt;_&lt;date&gt;.xlsx with ${(l.vcd_sheets || []).length} sheets: provider configuration first, then the tenants. Every sheet ends with the Cloud Director it comes from.</p>
      ${sheetList(l.vcd_sheets || [])}
      <h3>VCF Operations workbook</h3><p class="muted">A VCF Operations collection (9.1 or later) writes VEAT-Collector_vcfops_export_&lt;VCF Operations&gt;_&lt;date&gt;.xlsx with ${(l.vcfops_sheets || []).length} sheets: the fleet and its components, VCF instances and their management and workload domains, fleet-level and instance-level management services, certificates and passwords with their expiry state, then the health checks. Every sheet ends with the VCF Operations it comes from.</p>
      ${sheetList(l.vcfops_sheets || [])}
      ${apiSections}`;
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


// ---------------------------------------------------------------- schedules
async function pageSchedules(el) {
  const [d, dests] = await Promise.all([api('GET', '/api/schedules'), api('GET', '/api/destinations')]);
  const dn = (id) => dests.find((x) => x.id === id);
  const rows = d.schedules.map((s) => {
    const last = s.last;
    const lastHtml = last ? `${last.run ? `<a href="#/runs/${esc(last.run)}">${statusHtml(last.status === 'started' ? 'running' : last.status, { skipped: 'Skipped', error: 'Not started' }[last.status])}</a>` : statusHtml(last.status === 'skipped' ? 'cancelled' : 'failed', { skipped: 'Skipped', error: 'Not started' }[last.status])}
      <div class="muted small">${esc(fmtTime(last.at))}${last.message ? ` · ${esc(last.message)}` : ''}</div>` : '<span class="muted">Not run yet</span>';
    const ups = (s.options.upload || []).map((id) => { const x = dn(id); return x ? `<span class="label lbl-ic">${ic('upload-cloud')}<span>${esc(x.kind_label)} · ${esc(x.name)}</span></span>` : ''; }).join(' ');
    return `<tr class="${s.enabled ? '' : 'disabled-row'}"><td><a href="#/schedules/${esc(s.id)}" class="nm">${esc(s.name)}</a><div class="muted small">${esc(s.describe)}</div></td>
      <td>${s.enabled ? (s.waiting ? `${statusHtml('queued', 'Waiting for a running collection')}` : s.next.length ? `<div class="mono small">${esc(s.next[0].label)}</div>${s.next[1] ? `<div class="muted small mono">then ${esc(s.next[1].label)}</div>` : ''}` : '<span class="muted">—</span>') : '<span class="muted">Disabled</span>'}</td>
      <td>${esc(s.options.input)}${srcChip(s.options.source) ? ` ${srcChip(s.options.source)}` : ''}${s.options.anonymize ? ' <span class="label label-purple">anonymized</span>' : ''}</td>
      <td>${ups || '<span class="muted">No upload</span>'}<div class="ret muted small">${s.options.keep > 0 ? `${ic('history')}Keeps the newest ${plural(s.options.keep, 'collection')}${ups ? ', here and uploaded' : ''}` : 'Keeps every collection'}</div></td>
      <td>${lastHtml}</td>
      <td><div class="clr-toggle-wrapper"><input type="checkbox" class="clr-toggle" id="en-${esc(s.id)}" data-en="${esc(s.id)}" ${s.enabled ? 'checked' : ''}><label for="en-${esc(s.id)}">${s.enabled ? 'On' : 'Off'}</label></div></td>
      <td class="act"><button class="btn btn-sm btn-link" data-run="${esc(s.id)}">${ic('play')}Run now</button><a class="btn btn-sm btn-link" href="#/schedules/${esc(s.id)}">${ic('pencil')}Edit</a><button class="btn btn-sm btn-link" data-del="${esc(s.id)}" data-name="${esc(s.name)}">${ic('trash')}Delete</button></td></tr>`;
  }).join('');
  el.innerHTML = `${head('Schedules', `Collections that run by themselves, daily, weekly or monthly, with their own options and uploads. The web service starts them; times are shown in each schedule's time zone (this server: ${esc(d.server_zone)}).`, `<a class="btn btn-primary" href="#/schedules/new">${ic('plus')}New schedule</a><button class="btn btn-outline btn-icon" id="refresh" title="Refresh">${ic('refresh')}</button>`)}
    ${d.schedules.length ? `<div class="table-wrap"><table class="table table-compact"><thead><tr><th>Schedule</th><th>Next run</th><th>List</th><th>Upload / retention</th><th>Last run</th><th>Enabled</th><th class="right"></th></tr></thead><tbody>${rows}</tbody></table></div>
      <p class="muted small mt-10">Runs missed while the web service is stopped are not made up later. A schedule that comes due while another collection runs waits up to an hour, then is skipped.</p>`
      : emptyBox('calendar', 'No schedules yet.', '<p><a class="btn btn-primary" href="#/schedules/new">Create a schedule</a></p>')}`;
  $('#refresh', el).onclick = () => route();
  $$('[data-en]', el).forEach((t) => { t.onchange = async () => { try { await api('POST', `/api/schedules/${t.dataset.en}/enabled`, { enabled: t.checked }); toast(t.checked ? 'Schedule enabled' : 'Schedule disabled'); route(); } catch (e) { toast(e.message, 'error'); t.checked = !t.checked; } }; });
  $$('[data-run]', el).forEach((b) => { b.onclick = async () => { b.disabled = true; try { const r = await api('POST', `/api/schedules/${b.dataset.run}/run`, {}); location.hash = `#/runs/${r.id}`; } catch (e) { toast(e.message, 'error'); b.disabled = false; } }; });
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { if (await confirmBox('Delete schedule', `Delete the schedule <b>${esc(b.dataset.name)}</b>? Its earlier runs and exports stay.`)) { try { await api('DELETE', `/api/schedules/${b.dataset.del}`); toast('Schedule deleted'); route(); } catch (e) { toast(e.message, 'error'); } } }; });
  const t = setInterval(() => { if (!document.hidden && $('#refresh', el)) route(); }, 30000);
  return () => clearInterval(t);
}

async function pageScheduleEdit(el, id) {
  if (id === 'new') {
    let draft = null;
    try { draft = JSON.parse(sessionStorage.getItem('veatc.schedDraft') || 'null'); sessionStorage.removeItem('veatc.schedDraft'); } catch (e) { /* none */ }
    return collectForm(el, { id: '', name: '', enabled: true, frequency: 'weekly', time: '02:00', weekdays: [7], monthday: 1, timezone: '', options: draft || {} });
  }
  const d = await api('GET', '/api/schedules');
  const s = d.schedules.find((x) => x.id === id);
  if (!s) throw new Error('This schedule no longer exists.');
  return collectForm(el, s);
}

// ---------------------------------------------------------------- uploads (destinations)
function destForm(x, cas) {
  const box = !x || x.kind !== 'gdrive';
  const has = x && x.has_secret;
  return `<form class="clr-form clr-form-horizontal v-form" id="df" novalidate>
    ${field('d-kind', 'Service', select('d-kind', [['box', 'Box'], ['gdrive', 'Google Drive (Shared Drive)']], x ? x.kind : 'box'))}
    ${field('d-name', 'Name', `<input class="clr-input" id="d-name" maxlength="64" value="${esc(x?.name || '')}" placeholder="e.g. Customer archive">`)}
    ${field('d-folder', 'Folder', `<input class="clr-input wide" id="d-folder" value="${esc(x?.folder || '')}" placeholder="Folder link or ID">`, '<span class="kb">Paste the folder’s link or its ID.</span> <span class="kg">The folder must be in a Shared Drive.</span>')}
    <div class="kb ${box ? '' : 'hidden'}">
      ${field('d-cid', 'Client ID', `<input class="clr-input wide" id="d-cid" value="${esc(x?.box_client_id || '')}" autocomplete="off">`, 'Developer Console › your app › Configuration')}
      ${field('d-sec', 'Client secret', `<input class="clr-input wide" id="d-sec" type="password" autocomplete="new-password" placeholder="${has && x.kind === 'box' ? 'Stored: leave empty to keep it' : ''}">`)}
      ${field('d-stype', 'Uploads as', select('d-stype', [['enterprise', 'The app’s service account (enterprise ID)'], ['user', 'A managed user (user ID)']], x?.box_subject_type || 'enterprise'))}
      ${field('d-sid', 'Enterprise or user ID', `<input class="clr-input" id="d-sid" value="${esc(x?.box_subject_id || '')}" inputmode="numeric">`, 'Enterprise ID: Admin Console › Account & Billing. User ID: Admin Console › Users.')}
    </div>
    <div class="kg ${box ? 'hidden' : ''}">
      ${field('d-key', 'Service account key', '<input type="file" id="d-key" accept=".json,application/json">', has && x.kind === 'gdrive' ? `Stored key of <span class="mono">${esc(x.google_client_email)}</span>: choose a file only to replace it.` : 'The JSON key file of the service account (Google Cloud › IAM › Service accounts › Keys).')}
    </div>
    <details class="adv"><summary>${ic('angle')}Proxy and certificates</summary>
      ${field('d-proxy', 'HTTPS proxy', `<input class="clr-input wide" id="d-proxy" value="${esc(x?.proxy || '')}" placeholder="http://proxy.example.com:3128">`, 'When this server reaches the internet through a proxy.')}
      <div class="clr-form-control"><label class="clr-control-label">Extra trusted CAs</label><div class="clr-control-container"><div class="check-list" id="d-ca">${cas.length ? cas.map((c) => `<div class="clr-checkbox-wrapper"><input type="checkbox" class="clr-checkbox" id="dca-${esc(c.name)}" value="${esc(c.name)}" ${(x?.ca || []).includes(c.name) ? 'checked' : ''}><label for="dca-${esc(c.name)}">${esc(c.name)}</label></div>`).join('') : '<span class="muted">None uploaded.</span>'}</div>
        <span class="clr-subtext">Only behind a TLS-inspecting proxy: add its CA under <a href="#/certificates">Certificates</a>.</span></div></div>
    </details></form>`;
}

async function editDestination(x) {
  const cas = await api('GET', '/api/ca');
  const pending = modal({
    title: x ? `Edit ${x.name}` : 'Add an upload destination', body: destForm(x, cas), ok: x ? 'Save and test' : 'Add and test', size: 'modal-lg',
    onOk: async (w) => {
      const g = (id) => $(`#${id}`, w);
      const kind = g('d-kind').value;
      const body = { name: g('d-name').value, kind, folder: g('d-folder').value, proxy: g('d-proxy').value.trim(), ca: $$('#d-ca input:checked', w).map((c) => c.value) };
      if (kind === 'box') Object.assign(body, { box_client_id: g('d-cid').value.trim(), box_client_secret: g('d-sec').value, box_subject_type: g('d-stype').value, box_subject_id: g('d-sid').value.trim() });
      else {
        const f = g('d-key').files[0];
        if (f) { if (f.size > 64 * 1024) throw new Error('That file is too large for a service account key'); body.google_key = await f.text(); }
      }
      const r = x ? await api('PUT', `/api/destinations/${x.id}`, body) : await api('POST', '/api/destinations', body);
      return x ? x.id : r.id;
    },
  });
  // the dialog is in the page now: show the fields of the chosen service
  const form = $('#df');
  const kindSel = $('#d-kind', form);
  const sync = () => { const b = kindSel.value === 'box'; $$('.kb', form).forEach((n) => n.classList.toggle('hidden', !b)); $$('.kg', form).forEach((n) => n.classList.toggle('hidden', b)); };
  kindSel.onchange = sync; sync();
  const saved = await pending;
  if (!saved || saved === true) return;
  route();
  await testDestination(saved);
}

async function testDestination(id) {
  toast('Testing the destination…', 'info');
  try {
    const t = await api('POST', `/api/destinations/${id}/test`, {});
    toast(t.message, t.ok ? 'success' : 'error');
  } catch (e) { toast(e.message, 'error'); }
  if (location.hash.startsWith('#/uploads')) route();
}

async function pageUploads(el) {
  const list = await api('GET', '/api/destinations');
  const rows = list.map((x) => `<tr><td><div class="name-cell">${ic('upload-cloud')}<span class="nm">${esc(x.name)}</span></div></td>
    <td>${esc(x.kind_label)}</td><td class="mono small">${esc(x.folder)}</td>
    <td class="small">${x.kind === 'box' ? `client ${esc(x.box_client_id.slice(0, 8))}… · ${x.box_subject_type === 'user' ? `user ${esc(x.box_subject_id)}` : `enterprise ${esc(x.box_subject_id)}`}` : `<span class="mono">${esc(x.google_client_email)}</span>`}${x.proxy ? `<div class="muted">via ${esc(x.proxy)}</div>` : ''}</td>
    <td>${x.last_test ? `${statusHtml(x.last_test.ok ? 'ok' : 'failed', x.last_test.ok ? 'Works' : 'Failed')}<div class="muted small">${esc(fmtTime(x.last_test.at))}</div><div class="small clamp2 ${x.last_test.ok ? 'muted' : 'bad-text'}" title="${esc(x.last_test.message)}">${esc(x.last_test.message)}</div>` : '<span class="muted">Not tested</span>'}</td>
    <td>${x.schedules.length ? x.schedules.map((n) => `<span class="label lbl-ic">${ic('calendar')}<span>${esc(n)}</span></span>`).join(' ') : '<span class="muted">—</span>'}</td>
    <td class="act"><button class="btn btn-sm btn-link" data-test="${esc(x.id)}">${ic('check')}Test</button><button class="btn btn-sm btn-link" data-edit="${esc(x.id)}">${ic('pencil')}Edit</button><button class="btn btn-sm btn-link" data-del="${esc(x.id)}">${ic('trash')}Delete</button></td></tr>`).join('');
  el.innerHTML = `${head('Uploads', 'Box and Google Drive folders that collections are uploaded to: one ZIP per vCenter, in a folder named after the collection date. Choose them on a collection, a schedule, or with Upload on the Exports page. Secrets stay on this server, readable by the service only, and are never shown again.', `<button class="btn btn-primary" id="add">${ic('plus')}Add destination</button>`)}
    ${list.length ? `<div class="table-wrap"><table class="table table-compact dest-table"><thead><tr><th>Name</th><th>Service</th><th>Folder</th><th>Account</th><th>Last test</th><th>Schedules</th><th class="right"></th></tr></thead><tbody>${rows}</tbody></table></div>` : emptyBox('upload-cloud', 'No upload destination yet.')}
    <div class="cards mt-20"><div class="card"><div class="card-header">Box: set up once</div><div class="card-block"><ol class="steps">
      <li>In the Box Developer Console create a <b>Custom App</b> with <b>Server Authentication (Client Credentials Grant)</b>, application scope <i>Write all files and folders</i>.</li>
      <li>A Box admin authorizes it: Admin Console › Integrations › Platform Apps Manager › add the app's client ID.</li>
      <li>Here: client ID and secret (Configuration tab) and the enterprise ID. To upload as a managed user instead, the app needs <i>App + Enterprise Access</i> and <i>Generate user access tokens</i>.</li>
      <li>Share the Box folder with the app's service account as Editor (<b>Test</b> shows its address, AutomationUser_…@boxdevedition.com) and paste the folder's link.</li></ol></div></div>
    <div class="card"><div class="card-header">Google Drive: set up once</div><div class="card-block"><ol class="steps">
      <li>In a Google Cloud project, enable the <b>Google Drive API</b>.</li>
      <li>Create a <b>service account</b> (no project roles needed) and download a <b>JSON key</b>.</li>
      <li>Add the service account's e-mail to the <b>Shared Drive</b> as Content manager (Contributor is enough for uploads, but schedule retention needs Content manager to move older ZIPs to the trash). Service accounts have no storage of their own, so a folder in someone's My Drive does not work.</li>
      <li>Paste the link of the target folder in that Shared Drive.</li></ol></div></div></div>
    <p class="muted small mt-10">This server needs outbound HTTPS to api.box.com and upload.box.com, or oauth2.googleapis.com and www.googleapis.com, directly or through the destination's proxy.</p>`;
  $('#add', el).onclick = () => editDestination(null);
  $$('[data-test]', el).forEach((b) => { b.onclick = () => testDestination(b.dataset.test); });
  $$('[data-edit]', el).forEach((b) => { b.onclick = () => editDestination(list.find((x) => x.id === b.dataset.edit)); });
  $$('[data-del]', el).forEach((b) => { b.onclick = async () => { const x = list.find((y) => y.id === b.dataset.del); if (await confirmBox('Delete destination', `Delete <b>${esc(x.name)}</b>? Files already uploaded stay where they are.`)) { try { await api('DELETE', `/api/destinations/${x.id}`); toast('Destination deleted'); route(); } catch (e) { toast(e.message, 'error'); } } }; });
}

// ---------------------------------------------------------------- settings
// ---------------------------------------------------------------- about
async function pageAbout(el) {
  const m = S.meta || {};
  // The picture is shown at its own size (96 x 96), never scaled.
  el.innerHTML = `${head('About')}
    <div class="card narrow"><div class="card-block about">
      <img class="about-img" src="/assets/AA2.png" width="96" height="96" alt="(Abdullah)²">
      <div>
        <h2 class="about-title">VEAT Collector <span class="ver">${esc(m.version || '')}</span></h2>
        <p class="about-credit">VEAT Collector is Designed and Maintained by (Abdullah)<sup>2</sup></p>
        <p class="muted small">Collects vCenter inventory into workbooks for VEAT, the Virtual Estate Analysis Tool. <a href="/assets/vendor/LICENSES.txt" target="_blank" rel="noopener">Third-party licenses</a></p>
      </div>
    </div></div>`;
}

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
