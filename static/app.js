'use strict';

/* =========================================================================
 * 演示模式（仅用于展示/演示，正式上线请把 DEMO_PASSWORD 置空！）
 *  - DEMO_USERNAME / DEMO_PASSWORD：登录框默认填入的账号（需与后端用户一致）
 *  - DEMO_AUTO_LOGIN：打开页面时自动登录（true 会跳过"只读演示"）
 *  - DEMO_SHOW_HINT：登录框显示"演示账号已预填"提示
 * ========================================================================= */
const DEMO_USERNAME = 'admin';
const DEMO_PASSWORD = 'Wk@2026#D3m0!xQ';
const DEMO_AUTO_LOGIN = false;
const DEMO_SHOW_HINT = true;

/* ---------------- 基础工具 ---------------- */
function $(sel) { return document.querySelector(sel); }
function esc(s) {
  return String(s == null ? '' : s).replace(/[&<>"']/g, function (c) {
    return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c];
  });
}
function pad2(n) { return String(n).padStart(2, '0'); }
function today() {
  const d = new Date();
  return d.getFullYear() + '-' + pad2(d.getMonth() + 1) + '-' + pad2(d.getDate());
}
function currentMonth() {
  const d = new Date();
  return d.getFullYear() + '-' + pad2(d.getMonth() + 1);
}

async function dl(url, fallbackName) {
  const attempt = async (retried) => {
    const r = await fetch(url, { headers: authHeaders() });
    if (r.status === 401 && !retried) {
      const ok = await openLogin('下载需要管理员登录');
      if (ok) return attempt(true);
    }
    if (!r.ok) {
      let msg = '下载失败 HTTP ' + r.status;
      try { const d = await r.json(); if (d && d.error) msg = d.error; } catch (e) { /* ignore */ }
      throw new Error(msg);
    }
    const blob = await r.blob();
    let name = fallbackName || 'download';
    const cd = r.headers.get('Content-Disposition') || '';
    const m = cd.match(/filename="?([^";]+)"?/);
    if (m) { try { name = decodeURIComponent(m[1]); } catch (e) { name = m[1]; } }
    const a = document.createElement('a');
    const u = URL.createObjectURL(blob);
    a.href = u; a.download = name;
    document.body.appendChild(a); a.click(); a.remove();
    setTimeout(function () { URL.revokeObjectURL(u); }, 2000);
  };
  try { await attempt(false); } catch (e) { toast(e.message, true); }
}
function dlBackup(name) { dl('/api/backups/' + encodeURIComponent(name), name); }
function downloadCurrentBackup() { dl('/api/backup/download', 'data.db'); }

let loginPromise = null;
function roleLabel(r) {
  return ({ admin: '管理员', scheduler: '排班员', viewer: '只读' })[r] || r || '只读';
}
function currentRole() {
  return (state.me && state.me.role) || state.auth || 'viewer';
}
function requireEditable(retry) {
  const role = currentRole();
  if (role === 'admin' || role === 'scheduler') return true;
  if (state.me && state.me.mode === 'user') {
    toast('当前账号为只读，不能修改', true);
    return false;
  }
  openLogin('修改内容需要登录').then(function (ok) {
    if (ok && typeof retry === 'function') retry();
  });
  return false;
}
function requireAdmin(retry) {
  const role = currentRole();
  if (role === 'admin') return true;
  if (role === 'scheduler') { toast('该操作需要管理员权限', true); return false; }
  openLogin('该操作需要管理员登录').then(function (ok) {
    if (ok && typeof retry === 'function') retry();
  });
  return false;
}
function setAuth(a) {
  state.auth = a;
  updateAuthUI();
}
function updateAuthUI() {
  const bar = $('#auth-bar');
  if (!bar) return;
  const me = state.me || {};
  if (me.mode === 'open') {
    bar.style.display = 'flex';
    bar.className = 'auth-bar viewer';
    bar.innerHTML = '<span>⚠ 尚未设置管理员账号：任何人均可修改</span><span class="spacer"></span>' +
      '<button class="btn small primary" onclick="openSetup()">创建管理员</button>';
    document.body.classList.remove('readonly');
    return;
  }
  if (me.mode === 'user') {
    bar.style.display = 'flex';
    bar.className = 'auth-bar ' + (me.role === 'admin' ? 'admin' : 'viewer');
    bar.innerHTML = '<span>' + (me.role === 'admin' ? '✅ ' : '') + roleLabel(me.role) + ' · ' + esc(me.username) +
      '</span><span class="spacer"></span><button class="btn small" onclick="logout()">退出登录</button>';
    document.body.classList.toggle('readonly', me.role === 'viewer');
    return;
  }
  bar.style.display = 'flex';
  bar.className = 'auth-bar viewer';
  bar.innerHTML = '<span>🔒 只读模式：可查看全部内容，修改需登录</span><span class="spacer"></span>' +
    '<button class="btn small primary" onclick="openLogin()">登录</button>' +
    (me.mode === 'open' ? '<button class="btn small" onclick="openSetup()">创建管理员</button>' : '');
  document.body.classList.add('readonly');
}
function openLogin(reason) {
  if (loginPromise) return loginPromise;
  if (state.me && state.me.mode === 'open') {
    openSetup(reason);
    return Promise.resolve(false);
  }
  loginPromise = new Promise(function (resolve) {
    openModal('登录',
      '<div class="muted">' + esc(reason || '修改内容需要登录') + '</div>' +
      '<div class="form-row" style="margin-top:12px"><label style="min-width:70px">用户名</label>' +
      '<input id="login-user" value="' + esc(DEMO_USERNAME) + '" style="min-width:220px" autocomplete="username"></div>' +
      '<div class="form-row"><label style="min-width:70px">密码</label>' +
      '<input type="password" id="login-pass" value="' + esc(DEMO_PASSWORD) + '" style="min-width:220px" autocomplete="current-password" ' +
      'onkeydown="if(event.key===\'Enter\')submitLogin()"></div>' +
      (DEMO_PASSWORD && DEMO_SHOW_HINT ? '<div class="muted">演示账号已预填，可直接登录</div>' : '') +
      '<div class="m-foot"><button class="btn" onclick="cancelLogin()">取消</button>' +
      '<button class="btn primary" onclick="submitLogin()">登录</button></div>');
    setTimeout(function () { const el = $('#login-user'); if (el) el.focus(); }, 50);
    state._loginResolve = resolve;
  });
  return loginPromise;
}
function openSetup(reason) {
  if (loginPromise) return loginPromise;
  loginPromise = new Promise(function (resolve) {
    openModal('创建管理员账号',
      '<div class="muted">' + esc(reason || '首次使用：创建管理员账号后即可修改内容') + '</div>' +
      '<div class="form-row" style="margin-top:12px"><label style="min-width:70px">用户名</label>' +
      '<input id="setup-user" value="admin" style="min-width:220px" autocomplete="username"></div>' +
      '<div class="form-row"><label style="min-width:70px">密码</label>' +
      '<input type="password" id="setup-pass" value="' + esc(DEMO_PASSWORD) + '" style="min-width:220px" autocomplete="new-password"></div>' +
      '<div class="muted">密码至少 6 位；创建后该账号为管理员。</div>' +
      '<div class="m-foot"><button class="btn" onclick="cancelLogin()">取消</button>' +
      '<button class="btn primary" onclick="submitSetup()">创建并登录</button></div>');
    setTimeout(function () { const el = $('#setup-user'); if (el) el.focus(); }, 50);
    state._loginResolve = resolve;
  });
  return loginPromise;
}
function finishLogin(data) {
  saveSession(data.token);
  state.me = {
    mode: 'user', username: data.username, role: data.role,
    users: (state.me && state.me.users) || 1, configured: true,
  };
  setAuth(data.role);
  closeModal();
  if (state._loginResolve) { const f = state._loginResolve; state._loginResolve = null; f(true); }
  loginPromise = null;
  toast('已登录：' + data.username + '（' + roleLabel(data.role) + '）');
  renderTab(currentTab);
}
async function submitLogin() {
  const u = (($('#login-user') || {}).value || '').trim();
  const p = (($('#login-pass') || {}).value || '');
  if (!u || !p) { toast('请输入用户名和密码', true); return; }
  try {
    const r = await fetch('/api/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: u, password: p }),
    });
    const data = await r.json().catch(function () { return {}; });
    if (!r.ok) { toast(data.error || '用户名或密码不正确', true); return; }
    finishLogin(data);
  } catch (e) { toast(e.message, true); }
}
async function submitSetup() {
  const u = (($('#setup-user') || {}).value || '').trim();
  const p = (($('#setup-pass') || {}).value || '');
  if (!u || p.length < 6) { toast('用户名必填，密码至少 6 位', true); return; }
  try {
    const r = await fetch('/api/setup', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: u, password: p }),
    });
    const data = await r.json().catch(function () { return {}; });
    if (!r.ok) { toast(data.error || '创建失败', true); return; }
    finishLogin(data);
  } catch (e) { toast(e.message, true); }
}
function cancelLogin() {
  closeModal();
  if (state._loginResolve) { const f = state._loginResolve; state._loginResolve = null; f(false); }
  loginPromise = null;
}
async function logout() {
  try {
    await fetch('/api/logout', { method: 'POST', headers: authHeaders({ 'Content-Type': 'application/json' }) });
  } catch (e) { /* ignore */ }
  saveSession('');
  saveAdminToken('');
  state.me = { mode: 'anonymous', username: '', role: 'viewer', users: 1, configured: true };
  setAuth('viewer');
  toast('已退出登录');
  renderTab(currentTab);
}
async function initAuth() {
  try {
    // 旧版的共享访问口令不再用于页面登录（仍保留给脚本/兼容）
    saveAdminToken('');
    const me = await get('/api/me');
    state.me = me;
    if (me.mode === 'user') { setAuth(me.role); return; }
    if (me.mode === 'open') {
      setAuth('admin');
      if (DEMO_AUTO_LOGIN && DEMO_USERNAME && DEMO_PASSWORD) { await demoLogin(); }
      return;
    }
    setAuth('viewer');
    if (DEMO_AUTO_LOGIN && DEMO_USERNAME && DEMO_PASSWORD) { await demoLogin(); }
  } catch (e) {
    state.me = { mode: 'anonymous', role: 'viewer', users: 0, configured: false };
    setAuth('viewer');
  }
}
async function demoLogin() {
  try {
    const r = await fetch('/api/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: DEMO_USERNAME, password: DEMO_PASSWORD }),
    });
    if (!r.ok) return;
    const data = await r.json();
    saveSession(data.token);
    state.me = { mode: 'user', username: data.username, role: data.role, users: 1, configured: true };
    setAuth(data.role);
  } catch (e) { /* ignore */ }
}

function sessionToken() {
  try { return localStorage.getItem('workday_session') || ''; } catch (e) { return ''; }
}
function saveSession(t) {
  try {
    if (t) localStorage.setItem('workday_session', t);
    else localStorage.removeItem('workday_session');
  } catch (e) { /* ignore */ }
}
function adminToken() {
  try { return localStorage.getItem('workday_admin_token') || ''; } catch (e) { return ''; }
}
function saveAdminToken(t) {
  try {
    if (t) localStorage.setItem('workday_admin_token', t);
    else localStorage.removeItem('workday_admin_token');
  } catch (e) { /* ignore */ }
}
function authHeaders(extra) {
  const h = extra || {};
  const st = sessionToken();
  if (st) h['X-Session-Token'] = st;
  const tk = adminToken();
  if (tk) h['X-Admin-Token'] = tk;
  return h;
}
async function api(method, url, body, _retried) {
  const opt = { method: method, headers: authHeaders({ 'Content-Type': 'application/json' }) };
  if (body !== undefined) opt.body = JSON.stringify(body);
  const r = await fetch(url, opt);
  let data = {};
  try { data = await r.json(); } catch (e) { /* ignore */ }
  if (r.status === 401) {
    if (!_retried) {
      const ok = await openLogin('该操作需要管理员登录');
      if (ok) return api(method, url, body, true);
    }
    throw new Error(data.error || '未登录，无法修改');
  }
  if (!r.ok || data.error) throw new Error(data.error || ('请求失败 HTTP ' + r.status));
  return data;
}
const get = function (u) { return api('GET', u); };
const post = function (u, b) { return api('POST', u, b); };
const put = function (u, b) { return api('PUT', u, b); };
const del = function (u) { return api('DELETE', u); };

let toastTimer = null;
function toast(msg, isErr) {
  const t = $('#toast');
  t.textContent = msg;
  t.className = isErr ? 'show err' : 'show';
  clearTimeout(toastTimer);
  toastTimer = setTimeout(function () { t.className = ''; }, 2800);
}

function openModal(title, inner, opts) {
  opts = opts || {};
  const root = $('#modal-root');
  root.innerHTML =
    '<div class="overlay" onclick="if(event.target===this)closeModal()">' +
    '<div class="modal' + (opts.wide ? ' wide' : '') + '">' +
    '<div class="m-head"><h3>' + esc(title) + '</h3>' +
    '<button class="m-close" onclick="closeModal()">×</button></div>' +
    '<div class="m-body"></div></div></div>';
  const body = root.querySelector('.m-body');
  if (typeof inner === 'string') body.innerHTML = inner;
  else body.appendChild(inner);
  if (opts.onMount) opts.onMount(body);
}
function closeModal() { $('#modal-root').innerHTML = ''; }

/* ---------------- 状态 ---------------- */
const state = {
  meta: { permissions: [], categories: [] },
  rosters: [],
  tasks: [],
  persons: [],
  showDisabled: false,
  activeRosterId: null,
  scheduleTaskId: null,
  scheduleData: null,
  scheduleMsg: null,
  editTask: null,
  month: currentMonth(),
  attendanceDate: today(),
  statsYear: new Date().getFullYear(),
  statsMonth: new Date().getMonth() + 1,
  attClosed: {},
  statsClosed: {},
  statsGroups: null,
  statsKinds: null,
  statsLabelCols: 0,
  statsRendered: {},
  statsPage: {},
  personQuery: '',
  personPage: 0,
  schedView: '',
};

async function loadMeta() {
  state.meta = await get('/api/meta');
  const s = (state.meta && state.meta.settings) || {};
  state.showDisabled = (s.show_disabled || '0').toString().toLowerCase() === '1';
}

function attKindList() { return (state.meta && state.meta.att_kinds) || []; }
function kindMeta(kind) {
  const list = attKindList();
  return list.find(function (x) { return x.kind === kind; }) || { kind: kind, label: kind, weight: 0, unavailable: true };
}
function kindLabel(kind) { return kindMeta(kind).label; }
function kindWeight(kind) { return kindMeta(kind).weight; }
function fmtNum(n) { return String(Number(n)); }
function weightHint() {
  const base = attKindList().map(function (x) { return x.label + '×' + fmtNum(x.weight); }).join(' + ');
  const st = (state.meta.settings || {});
  if ((st.weight_by_daytype || '0') === '1') {
    return base + '；日期系数 工作日×1 / 周末×' + fmtNum(Number(st.weekend_weight || 1.5)) +
      ' / 节假日×' + fmtNum(Number(st.holiday_weight || 2)) +
      '；夜班×' + fmtNum(Number(st.night_weight || 1));
  }
  return base;
}
function absentLabels() {
  return attKindList().filter(function (x) { return x.unavailable; }).map(function (x) { return x.label; }).join('/');
}
function isAbsentKind(kind) {
  const m = attKindList().find(function (x) { return x.kind === kind; });
  return !!(m && m.unavailable);
}
function kindTagClass(kind) { return kindWeight(kind) === 0 ? 'red' : 'orange'; }
async function loadRosters() {
  state.rosters = await get('/api/rosters');
  if (!state.activeRosterId || !state.rosters.some(function (r) { return r.id === state.activeRosterId; })) {
    state.activeRosterId = state.rosters.length ? state.rosters[0].id : null;
  }
}
async function loadTasks() { state.tasks = await get('/api/tasks'); }
async function loadScenarios() {
  try { state.scenarios = await get('/api/scenarios'); } catch (e) { state.scenarios = []; }
}

function permName(id) {
  if (id == null) return '';
  const p = state.meta.permissions.find(function (x) { return x.id === id; });
  return p ? p.name : '';
}
function catName(id) {
  if (id == null) return '';
  const c = state.meta.categories.find(function (x) { return x.id === id; });
  return c ? c.name : '';
}
function personHay(p) {
  return [p.name, p.code, p.phone, p.remark, catName(p.category_id),
    (p.perm_ids || []).map(permName).join(' '), permName(p.preferred_perm_id)].join(' ');
}
function fuzzyHit(hay, q) {
  const h = String(hay == null ? '' : hay).toLowerCase();
  const n = String(q == null ? '' : q).toLowerCase();
  if (!n) return 0;
  const at = h.indexOf(n);
  return at >= 0 ? at : null;
}
function parseQuery(q) {
  return String(q || '').trim().toLowerCase().split(/\s+/).filter(Boolean);
}
function searchPersons(persons, query) {
  const terms = parseQuery(query);
  const out = [];
  (persons || []).forEach(function (p, i) {
    if (!terms.length) { out.push({ p: p, score: i }); return; }
    let s = 0;
    for (let k = 0; k < terms.length; k++) {
      const hit = fuzzyHit(personHay(p), terms[k]);
      if (hit === null) return;
      s += hit;
    }
    out.push({ p: p, score: s * 1000 + i });
  });
  out.sort(function (a, b) { return a.score - b.score; });
  return out;
}
function hl(text, query) {
  const s = String(text == null ? '' : text);
  const terms = parseQuery(query);
  if (!terms.length) return esc(s);
  const low = s.toLowerCase();
  let out = '', at = 0;
  while (at < s.length) {
    let bi = -1, bl = 0;
    for (let k = 0; k < terms.length; k++) {
      const j = low.indexOf(terms[k], at);
      if (j >= 0 && (bi < 0 || j < bi)) { bi = j; bl = terms[k].length; }
    }
    if (bi < 0) { out += esc(s.slice(at)); break; }
    out += esc(s.slice(at, bi)) + '<mark>' + esc(s.slice(bi, bi + bl)) + '</mark>';
    at = bi + bl;
  }
  return out;
}

/* ---------------- 导航 ---------------- */
let currentTab = 'tasks';
function renderTab(name) {
  currentTab = name;
  document.querySelectorAll('#nav button').forEach(function (b) {
    b.classList.toggle('active', b.dataset.tab === name);
  });
  document.querySelectorAll('.tab').forEach(function (t) {
    t.classList.toggle('active', t.id === 'tab-' + name);
  });
  if (name === 'tasks') renderTasks();
  else if (name === 'roster') renderRoster();
  else if (name === 'perms') renderPerms();
  else if (name === 'attendance') renderAttendance();
  else if (name === 'requests') renderRequests();
  else if (name === 'calendar') renderCalendarTab();
  else if (name === 'stats') renderStats();
  else if (name === 'settings') renderSettings();
}

/* ================= 排班任务 ================= */
function renderTasks() {
  if (state.editTask) { renderTaskEditor(); return; }
  if (state.scheduleTaskId) { renderSchedule(); return; }
  const el = $('#tab-tasks');
  let h = '<div class="toolbar"><h3>排班任务</h3><span class="muted">每个排班表 = 一个名单 + 若干班次</span>' +
    '<span class="spacer"></span>' +
    '<button class="btn primary" onclick="startWizard()">快速开始</button>' +
    '<button class="btn" onclick="newTask()">+ 新建任务</button></div>';
  try {
    if (!localStorage.getItem('workday_wizard_done')) {
      h += '<div class="card" style="display:flex;align-items:center;gap:12px;padding:12px 16px">' +
        '<div style="flex:1"><b>第一次使用？</b> 点「快速开始」，3 步完成：选值守方式 → 选名单 → 生成排班。</div>' +
        '<button class="btn primary" onclick="startWizard()">立即开始</button>' +
        '<button class="btn small" onclick="dismissWizardHint()">不再提示</button></div>';
    }
  } catch (e) { /* ignore */ }
  if (!state.tasks.length) {
    h += '<div class="card muted">还没有排班任务。点击「新建任务」创建：选择名单、配置12个时段和各时段岗位，然后生成排班。</div>';
  }
  state.tasks.forEach(function (t) {
    h += '<div class="task-card"><div style="flex:1">' +
      '<div class="tname">' + esc(t.name) + '</div>' +
      '<div class="tmeta">名单：' + esc(t.roster_name) + '（' + t.person_count + '人） · 每天 ' + t.slot_count + ' 个班次' +
      ' · <span class="tag gray">' + esc(staffingLabel(t.staffing_mode)) + '</span>' +
      (t.weight_mode === 'custom' ? ' <span class="tag">独立权重</span>' : '') + '</div>' +
      '</div>' +
      '<button class="btn primary" onclick="openSchedule(' + t.id + ')">排班表</button>' +
      '<button class="btn" onclick="showOnDutyHook(' + t.id + ')">Webhook</button>' +
      '<button class="btn" onclick="editTask(' + t.id + ')">编辑</button>' +
      '<button class="btn danger" onclick="deleteTask(' + t.id + ')">删除</button></div>';
  });
  el.innerHTML = h;
}

function onDutyUrl(taskId) {
  return location.origin + '/webhook/tasks/' + taskId + '/on-duty';
}

async function showOnDutyHook(taskId) {
  const t = (state.tasks || []).find(function (x) { return x.id === taskId; });
  const name = t ? t.name : ('#' + taskId);
  const url = onDutyUrl(taskId);
  openModal('Webhook：' + name, '<div class="muted">加载中…</div>');
  let preview = '';
  try {
    const d = await get('/webhook/tasks/' + taskId + '/on-duty');
    const names = (d.on_duty || []).filter(function (p) { return p.name; })
      .map(function (p) {
        return p.position_name + '：' + p.name + (p.code ? '（' + p.code + '）' : '') +
          (p.is_cover ? ' 代' + p.covered_for + (p.covered_for_code ? '（' + p.covered_for_code + '）' : '') : '');
      });
    preview = '<div class="card" style="margin:10px 0 0;padding:10px 12px;background:var(--surface-2)">' +
      '<div><b>当前时刻</b> ' + esc(d.now) + '</div>' +
      '<div><b>班次</b> ' + esc(d.slot ? (d.slot.start + '-' + d.slot.end) : '无班次覆盖') + '</div>' +
      '<div><b>在岗</b> ' + (names.length ? esc(names.join('；')) : '<span class="muted">无</span>') + '</div>' +
      '</div>';
  } catch (e) {
    preview = '<div class="error-text" style="margin-top:10px">预览失败：' + esc(e.message) + '</div>';
  }
  const h = '<div class="muted">把它粘贴到其他系统的「Webhook / HTTP 回调」里即可，返回 JSON。</div>' +
    '<div class="form-row" style="margin-top:12px"><label style="min-width:auto">地址</label>' +
    '<input type="text" id="hook-url" value="' + esc(url) + '" readonly style="flex:1;min-width:320px" onclick="this.select()">' +
    '<button class="btn primary small" onclick="copyHookUrl()">复制</button></div>' +
    '<div class="form-row"><label style="min-width:auto">指定时间</label>' +
    '<input type="text" id="hook-at" placeholder="2026-10-19T02:00（留空=当前时间）" style="flex:1;min-width:320px">' +
    '<button class="btn small" onclick="previewHookAt(' + taskId + ')">预览</button></div>' +
    '<div id="hook-preview">' + preview + '</div>' +
    '<div class="muted" style="margin-top:10px">说明：`?at=YYYY-MM-DDTHH:MM` 可查询指定时刻；返回各岗位实际在岗人员（含顶班），`on_duty_count` 只统计真正在岗者。</div>';
  openModal('Webhook：' + name, h, { wide: true });
}

function copyHookUrl() {
  const el = $('#hook-url');
  if (!el) return;
  el.select();
  const done = function () { toast('地址已复制'); };
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(el.value).then(done).catch(function () { document.execCommand('copy'); done(); });
  } else {
    document.execCommand('copy');
    done();
  }
}

async function previewHookAt(taskId) {
  const at = ($('#hook-at') && $('#hook-at').value || '').trim();
  const box = $('#hook-preview');
  if (!box) return;
  box.innerHTML = '<div class="muted">加载中…</div>';
  try {
    const d = await get('/webhook/tasks/' + taskId + '/on-duty' + (at ? ('?at=' + encodeURIComponent(at)) : ''));
    const rows = (d.on_duty || []).map(function (p) {
      return '<div class="stats-detail-row"><span class="d">' + esc(p.slot) + '</span>' +
        '<span class="flex1">' + esc(p.position_name) + '</span>' +
        '<span class="tag ' + (p.vacant ? 'gray' : (p.absent ? 'red' : 'green')) + '">' +
        (p.vacant ? '空岗' : (p.absent ? esc(p.kind_label)
          : esc(p.name) + (p.code ? '（' + esc(p.code) + '）' : ''))) + '</span>' +
        (p.is_cover ? '<span class="tag orange">代' + esc(p.covered_for || '') +
          (p.covered_for_code ? '（' + esc(p.covered_for_code) + '）' : '') + '</span>' : '') + '</div>';
    }).join('');
    box.innerHTML = '<div class="card" style="margin:10px 0 0;padding:10px 12px;background:var(--surface-2)">' +
      '<div><b>时刻</b> ' + esc(d.now) + ' · <b>在岗</b> ' + d.on_duty_count + ' 人</div>' +
      (rows || '<div class="muted">该时刻没有班次</div>') + '</div>';
  } catch (e) {
    box.innerHTML = '<div class="error-text" style="margin-top:10px">' + esc(e.message) + '</div>';
  }
}

function defaultSlots() {
  const a = [];
  for (let i = 0; i < 12; i++) {
    a.push({ start: pad2(i * 2) + ':00', end: pad2(i * 2 + 2) + ':00', positions: [{ name: '岗位1', perm_id: null, perm_ids: [] }] });
  }
  return a;
}

const WIZ_CHOICES = {
  admin: {
    label: '行政班（周末 + 节假日休息）', desc: '适合办公室/行政岗：工作日上班，周末与法定节假日停排',
    scenario: 'admin_double', staffing: 'workdays', rotation: 'none', name: '行政班排班',
    slots: [{ start: '08:00', end: '17:00', positions: [{ name: '值班员', perm_id: null, perm_ids: [] }] }],
  },
  three: {
    label: '24 小时值守（三班倒）', desc: '每天 24 小时有人，四班三运转自动轮班',
    scenario: 'always_3shift', staffing: 'all_days', rotation: 'shift_cycle', work: 2, rest: 2, groups: 4,
    name: '24小时值守排班',
    slots: [
      { start: '00:00', end: '08:00', positions: [{ name: '值班员', perm_id: null, perm_ids: [] }] },
      { start: '08:00', end: '16:00', positions: [{ name: '值班员', perm_id: null, perm_ids: [] }] },
      { start: '16:00', end: '24:00', positions: [{ name: '值班员', perm_id: null, perm_ids: [] }] },
    ],
  },
  always: {
    label: '全年无休（每天有人值班）', desc: '每天都要排班，不做休息轮转',
    scenario: 'project_temp', staffing: 'all_days', rotation: 'none', name: '全年值守排班',
    slots: [{ start: '08:00', end: '17:00', positions: [{ name: '值班员', perm_id: null, perm_ids: [] }] }],
  },
  rest12: {
    label: '上一休二（消防/值守）', desc: '上 1 天休 2 天，人员错峰轮转',
    scenario: 'rotate_1_2', staffing: 'all_days', rotation: 'cycle', work: 1, rest: 2, groups: 4,
    name: '值守排班',
    slots: [{ start: '00:00', end: '24:00', positions: [{ name: '值守员', perm_id: null, perm_ids: [] }] }],
  },
};
function dismissWizardHint() {
  try { localStorage.setItem('workday_wizard_done', '1'); } catch (e) { /* ignore */ }
  renderTasks();
}
function startWizard() {
  state.wizard = {
    step: 1,
    choice: 'admin',
    roster_id: (state.rosters[0] || {}).id || null,
    name: '',
    month: currentMonth(),
  };
  renderWizard();
}
function renderWizard() {
  const w = state.wizard;
  if (!w) return;
  let body = '';
  if (w.step === 1) body = wizStep1();
  else if (w.step === 2) body = wizStep2();
  else body = wizStep3();
  openModal('快速开始（' + w.step + ' / 3）', body, { wide: true });
}
function wizStep1() {
  const cards = Object.keys(WIZ_CHOICES).map(function (k) {
    const c = WIZ_CHOICES[k];
    return '<button class="scenario-card" style="text-align:left" onclick="wizardChoose(\'' + k + '\')">' +
      '<b>' + esc(c.label) + '</b><span class="muted">' + esc(c.desc) + '</span></button>';
  }).join('');
  return '<div class="muted">第 1 步：你们平时怎么上班？选最接近的一种，后面都能再改。</div>' +
    '<div class="scenario-grid" style="margin-top:12px">' + cards + '</div>';
}
function wizardChoose(k) {
  state.wizard.choice = k;
  state.wizard.name = WIZ_CHOICES[k].name;
  state.wizard.step = 2;
  renderWizard();
}
function wizStep2() {
  const w = state.wizard;
  if (!state.rosters.length) {
    return '<div class="warn-box">还没有人员名单。请先到「人员名单」新建名单并录入人员，再回来使用快速开始。</div>' +
      '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
      '<button class="btn primary" onclick="closeModal();renderTab(\'roster\')">去创建名单</button></div>';
  }
  const ropts = state.rosters.map(function (r) {
    return '<option value="' + r.id + '"' + (r.id === w.roster_id ? ' selected' : '') + '>' + esc(r.name) + '（' + r.count + ' 人）</option>';
  }).join('');
  const c = WIZ_CHOICES[w.choice];
  const slots = c.slots.map(function (s) {
    return '<div class="muted">· ' + esc(s.start) + ' – ' + esc(s.end) + '：' + s.positions.map(function (p) { return esc(p.name); }).join('、') + '</div>';
  }).join('');
  return '<div class="muted">第 2 步：起个名字，选择用哪个名单。</div>' +
    '<div class="form-row" style="margin-top:12px"><label style="min-width:90px">排班表名称</label>' +
    '<input id="wiz-name" value="' + esc(w.name) + '" style="min-width:260px" oninput="state.wizard.name=this.value"></div>' +
    '<div class="form-row"><label style="min-width:90px">使用名单</label><select id="wiz-roster" onchange="state.wizard.roster_id=Number(this.value)">' + ropts + '</select></div>' +
    '<div style="margin-top:10px"><b>班次安排</b>' + slots + '</div>' +
    '<div class="m-foot"><button class="btn" onclick="state.wizard.step=1;renderWizard()">上一步</button>' +
    '<button class="btn primary" onclick="state.wizard.step=3;renderWizard()">下一步</button></div>';
}
function wizStep3() {
  const w = state.wizard;
  const c = WIZ_CHOICES[w.choice];
  const roster = (state.rosters || []).find(function (r) { return r.id === w.roster_id; });
  const parts = currentMonth().split('-').map(Number);
  let mopts = '';
  for (let i = 0; i < 3; i++) {
    let y = parts[0], m = parts[1] + i;
    if (m > 12) { m -= 12; y += 1; }
    const v = y + '-' + pad2(m);
    mopts += '<option value="' + v + '"' + (v === w.month ? ' selected' : '') + '>' + y + ' 年 ' + m + ' 月</option>';
  }
  const existing = (state.tasks || []).length;
  return '<div class="muted">第 3 步：确认后自动创建排班表并生成第一个月排班。</div>' +
    '<div class="card" style="margin-top:10px">' +
    '<div><b>值守方式：</b>' + esc(c.label) + '</div>' +
    '<div><b>排班表：</b>' + esc(w.name || c.name) + '</div>' +
    '<div><b>名单：</b>' + esc(roster ? roster.name : '未选择') + '（' + (roster ? roster.count : 0) + ' 人）</div>' +
    '<div><b>生成月份：</b> <select id="wiz-month" onchange="state.wizard.month=this.value">' + mopts + '</select></div></div>' +
    (existing ? '<div class="warn-box" style="margin-top:10px">注意：该方案会同时把现有 ' + existing + ' 个排班表的停排/轮转设为一致（可稍后逐个调整）。</div>' : '') +
    '<div class="m-foot"><button class="btn" onclick="state.wizard.step=2;renderWizard()">上一步</button>' +
    '<button class="btn primary" id="wiz-finish" onclick="wizardFinish()">创建并生成排班</button></div>';
}
async function wizardFinish() {
  const w = state.wizard;
  const c = WIZ_CHOICES[w.choice];
  if (!w.roster_id) { toast('请选择名单', true); return; }
  const btn = $('#wiz-finish');
  if (btn) { btn.disabled = true; btn.textContent = '正在创建…'; }
  try {
    await post('/api/scenario', { scenario: c.scenario });
    const body = {
      name: (w.name || c.name).trim(),
      roster_id: w.roster_id,
      slots: c.slots,
      staffing_mode: c.staffing,
      weight_mode: 'inherit',
      rotation_mode: c.rotation,
      rotation_work: c.work || 1,
      rotation_rest: c.rest || 2,
      rotation_anchor: '',
      rotation_groups: c.groups || 4,
    };
    const t = await post('/api/tasks', body);
    const ym = w.month.split('-').map(Number);
    const g = await post('/api/tasks/' + t.id + '/generate', { year: ym[0], month: ym[1] });
    try { localStorage.setItem('workday_wizard_done', '1'); } catch (e) { /* ignore */ }
    await Promise.all([loadMeta(), loadTasks()]);
    closeModal();
    state.month = w.month;
    openSchedule(t.id);
    toast('已生成 ' + g.days + ' 天排班' + (g.skipped_count ? '，停排 ' + g.skipped_count + ' 天' : ''));
  } catch (e) {
    toast(e.message, true);
    if (btn) { btn.disabled = false; btn.textContent = '创建并生成排班'; }
  }
}

function newTask() {
  if (!requireEditable(newTask)) return;
  state.editTask = {
    id: null,
    name: '',
    roster_id: state.rosters.length ? state.rosters[0].id : null,
    staffing_mode: 'all_days',
    skip_weekend: false,
    skip_holiday: false,
    weight_mode: 'inherit',
    weekend_weight: null,
    holiday_weight: null,
    night_weight: null,
    rotation_mode: 'none',
    rotation_work: 1,
    rotation_rest: 2,
    rotation_anchor: '',
    rotation_groups: 4,
    slots: defaultSlots(),
  };
  state.editPeriods = [];
  renderTasks();
}
async function editTask(id) {
  if (!requireEditable(function () { editTask(id); })) return;
  try {
    const res = await Promise.all([get('/api/tasks/' + id), get('/api/tasks/' + id + '/periods')]);
    const t = res[0];
    state.editPeriods = res[1];
    state.editAdvanced = false;
    state.editTask = {
      id: t.id, name: t.name, roster_id: t.roster_id, slots: t.slots,
      rotation_mode: t.rotation_mode || 'none',
      rotation_work: t.rotation_work || 1,
      rotation_rest: t.rotation_rest || 2,
      rotation_anchor: t.rotation_anchor || '',
      rotation_groups: t.rotation_groups || 4,
      staffing_mode: t.staffing_mode || 'all_days',
      skip_weekend: !!t.skip_weekend, skip_holiday: !!t.skip_holiday,
      weight_mode: t.weight_mode || 'inherit',
      weekend_weight: t.weekend_weight,
      holiday_weight: t.holiday_weight,
      night_weight: t.night_weight,
    };
    renderTasks();
  } catch (e) { toast(e.message, true); }
}
async function deleteTask(id) {
  if (!requireEditable(function () { deleteTask(id); })) return;
  const t = state.tasks.find(function (x) { return x.id === id; });
  if (!confirm('确定删除任务「' + (t ? t.name : '') + '」及其全部排班数据？')) return;
  try {
    await del('/api/tasks/' + id);
    if (state.scheduleTaskId === id) { state.scheduleTaskId = null; state.scheduleData = null; }
    await loadTasks();
    renderTasks();
    toast('已删除');
  } catch (e) { toast(e.message, true); }
}

function posLineHTML(i, p, j) {
  const pset = p.perm_ids || (p.perm_id != null ? [p.perm_id] : []);
  const tags = pset.length
    ? pset.map(function (id) { return '<span class="tag">' + esc(permName(id)) + '</span>'; }).join('')
    : '<span class="muted">不限</span>';
  const only = p.only_days || '';
  const onlySel = '<select onchange="setPos(' + i + ',' + j + ',\'only_days\',this.value)" title="仅在这些日子排班">' +
    '<option value=""' + (only === '' ? ' selected' : '') + '>每天</option>' +
    '<option value="holiday"' + (only === 'holiday' ? ' selected' : '') + '>仅节假日</option>' +
    '<option value="weekend"' + (only === 'weekend' ? ' selected' : '') + '>仅周末</option></select>';
  return '<div class="pos-line">' +
    '<span class="muted" style="width:52px">岗位' + (j + 1) + '</span>' +
    '<input type="text" class="pname" placeholder="岗位名称" value="' + esc(p.name) + '" onchange="setPos(' + i + ',' + j + ',\'name\',this.value)">' +
    onlySel +
    '<span class="muted">需权限：</span><span class="pos-perm-tags">' + tags + '</span>' +
    '<button class="btn small" onclick="openPosPermPicker(' + i + ',' + j + ')">+ 权限</button>' +
    '<button class="btn small danger" onclick="delPos(' + i + ',' + j + ')">删岗位</button>' +
    '</div>';
}
function openPosPermPicker(i, j) {
  const pos = state.editTask.slots[i].positions[j];
  const cur = new Set(pos.perm_ids || (pos.perm_id != null ? [pos.perm_id] : []));
  let h = '<div class="muted" style="margin-bottom:8px">勾选该岗位需要的权限（人员需<b>全部满足</b>才能胜任）：</div><div class="perm-box">';
  state.meta.permissions.forEach(function (pm) {
    h += '<label class="ck"><input type="checkbox" value="' + pm.id + '"' + (cur.has(pm.id) ? ' checked' : '') + '>' + esc(pm.name) + '</label>';
  });
  if (!state.meta.permissions.length) h += '<span class="muted">还没有权限，请先到「权限类别」添加</span>';
  h += '</div><div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="applyPosPerms(' + i + ',' + j + ')">确定</button></div>';
  openModal('岗位「' + pos.name + '」所需权限', h);
}
function applyPosPerms(i, j) {
  const pos = state.editTask.slots[i].positions[j];
  const ids = Array.from(document.querySelectorAll('#modal-root .perm-box input:checked')).map(function (cb) { return Number(cb.value); });
  pos.perm_ids = ids.sort(function (a, b) { return a - b; });
  pos.perm_id = pos.perm_ids.length ? pos.perm_ids[0] : null;
  closeModal();
  renderTasks();
}
function slotRowHTML(s, i) {
  let h = '<div class="slot-editor"><div class="s-head">' +
    '<b>时段 ' + (i + 1) + '</b>' +
    '<input type="text" size="6" value="' + esc(s.start) + '" onchange="setSlot(' + i + ',\'start\',this.value)">' +
    '<span class="muted">至</span>' +
    '<input type="text" size="6" value="' + esc(s.end) + '" onchange="setSlot(' + i + ',\'end\',this.value)">' +
    '<span class="muted" style="margin-left:8px">岗位数：</span>' +
    '<button class="btn small" onclick="setPosCount(' + i + ',1)">1人</button>' +
    '<button class="btn small" onclick="setPosCount(' + i + ',2)">2人</button>' +
    '<button class="btn small" onclick="setPosCount(' + i + ',3)">3人</button>' +
    '<span class="spacer"></span>' +
    '<button class="btn small" onclick="addSlot(' + i + ')">+插入时段</button>' +
    '<button class="btn small danger" onclick="removeSlot(' + i + ')">删除时段</button>' +
    '</div><div class="s-body">';
  s.positions.forEach(function (p, j) { h += posLineHTML(i, p, j); });
  if (!s.positions.length) h += '<div class="muted">未配置岗位</div>';
  h += '<div><button class="btn small" onclick="addPos(' + i + ')">+ 添加岗位</button></div>';
  h += '</div></div>';
  return h;
}
function staffingLabel(mode) {
  return ({ all_days: '全年无休', workdays: '仅工作日', off_holiday: '节假日休', custom: '自定义停排' })[mode] || '全年无休';
}
function setStaffingMode(v) {
  state.editTask.staffing_mode = v;
  renderTasks();
}
function setWeightMode(v) {
  state.editTask.weight_mode = v;
  renderTasks();
}
function setRotationMode(v) {
  state.editTask.rotation_mode = v;
  renderTasks();
}
function periodsHTML(taskId) {
  const list = state.editPeriods || [];
  if (!list.length) return '<span class="muted">暂无特殊时段</span>';
  const modeLabel = { all_days: '全年无休', workdays: '仅工作日', off_holiday: '跳过节假日' };
  return '<table class="mini"><thead><tr><th>开始</th><th>结束</th><th>覆盖策略</th><th>备注</th><th>操作</th></tr></thead><tbody>' +
    list.map(function (x) {
      return '<tr><td>' + esc(x.start) + '</td><td>' + esc(x.end) + '</td><td>' + esc(modeLabel[x.staffing_mode] || x.staffing_mode) + '</td>' +
        '<td>' + esc(x.note || '') + '</td>' +
        '<td><a class="link" href="javascript:void 0" onclick="delPeriod(' + x.id + ')">删除</a></td></tr>';
    }).join('') + '</tbody></table>';
}
async function addPeriod() {
  const id = state.editTask && state.editTask.id;
  if (!id) { toast('请先保存任务再添加特殊时段', true); return; }
  const start = (($('#per-start') || {}).value || '').trim();
  const end = (($('#per-end') || {}).value || '').trim() || start;
  const mode = ($('#per-mode') || {}).value || 'all_days';
  const note = (($('#per-note') || {}).value || '').trim();
  if (!start) { toast('请选择开始日期', true); return; }
  try {
    await post('/api/tasks/' + id + '/periods', { start: start, end: end, staffing_mode: mode, note: note });
    state.editPeriods = await get('/api/tasks/' + id + '/periods');
    toast('已添加特殊时段');
    renderTasks();
  } catch (e) { toast(e.message, true); }
}
async function addBoost() {
  const id = state.editTask && state.editTask.id;
  if (!id) { toast('请先保存任务', true); return; }
  const scope = ($('#boost-scope') || {}).value || 'holiday';
  const count = Number((($('#boost-count') || {}).value || '1')) || 1;
  const name = (($('#boost-name') || {}).value || '').trim();
  try {
    const r = await post('/api/tasks/' + id + '/boost', { scope: scope, count: count, name: name });
    toast('已添加 ' + r.added + ' 个加强岗' + (r.skipped ? '，跳过 ' + r.skipped + ' 个' : ''));
    const t = await get('/api/tasks/' + id);
    state.editTask.slots = t.slots;
    renderTasks();
  } catch (e) { toast(e.message, true); }
}
async function delPeriod(pid) {
  const id = state.editTask && state.editTask.id;
  try {
    await del('/api/periods/' + pid);
    if (id) state.editPeriods = await get('/api/tasks/' + id + '/periods');
    toast('已删除');
    renderTasks();
  } catch (e) { toast(e.message, true); }
}
function numOrNull(v) {
  const t = String(v == null ? '' : v).trim();
  if (!t) return null;
  const n = Number(t);
  return isNaN(n) ? null : Math.max(0, Math.min(9, n));
}

function renderTaskEditor() {
  const t = state.editTask;
  const isEdit = !!t.id;
  let rosters = '<option value="">请选择名单</option>';
  state.rosters.forEach(function (r) {
    rosters += '<option value="' + r.id + '"' + (r.id === t.roster_id ? ' selected' : '') + '>' + esc(r.name) + '（' + r.count + '人）</option>';
  });
  let h = '<div class="toolbar"><button class="btn" onclick="cancelEditTask()">← 返回</button>' +
    '<h3>' + (isEdit ? '编辑任务' : '新建任务') + '</h3></div>' +
    '<div class="card"><div class="form-row"><label>任务名称 *</label>' +
    '<input type="text" id="tf-name" value="' + esc(t.name) + '" placeholder="如：白班岗位排班" oninput="state.editTask.name=this.value">' +
    '<label>名单</label><select id="tf-roster" onchange="state.editTask.roster_id=Number(this.value)">' + rosters + '</select>' +
    '</div><div class="muted">每个班次时段可自定义时间，点击 1人/2人/3人 快速设置该班次的岗位数；每个岗位可单独指定所需权限。</div></div>';
  const sm = t.staffing_mode || 'all_days';
  const smOpt = function (v, label) {
    return '<option value="' + v + '"' + (sm === v ? ' selected' : '') + '>' + label + '</option>';
  };
  h += '<div class="card"><h3>排班覆盖</h3>' +
    '<div class="form-row"><label>停排规则</label>' +
    '<select id="tf-staffing" onchange="setStaffingMode(this.value)">' +
    smOpt('all_days', '全年无休（每天排班）') +
    smOpt('workdays', '仅工作日（跳过周末 + 节假日）') +
    smOpt('off_holiday', '跳过节假日（周末照排）') +
    smOpt('custom', '自定义') +
    '</select></div>' +
    (sm === 'custom'
      ? '<div class="row-inline" style="margin-top:8px">' +
        '<label class="ck"><input type="checkbox" id="tf-skip-we"' + (t.skip_weekend ? ' checked' : '') + ' onchange="state.editTask.skip_weekend=this.checked"> 跳过周末</label>' +
        '<label class="ck" style="margin-left:18px"><input type="checkbox" id="tf-skip-hol"' + (t.skip_holiday ? ' checked' : '') + ' onchange="state.editTask.skip_holiday=this.checked"> 跳过节假日</label></div>'
      : '') +
    '<div class="muted" style="margin-top:6px">停排日不生成排班；仍可在排班表中临时手工安排（会二次确认）。周末规则与节假日数据在「设置 → 节假日与周末」维护。</div></div>';
  const advCount = ((t.weight_mode && t.weight_mode !== 'inherit') ? 1 : 0) +
    ((t.rotation_mode && t.rotation_mode !== 'none') ? 1 : 0) +
    ((state.editPeriods || []).length ? 1 : 0) +
    (((t.slots || []).some(function (sl) {
      return (sl.positions || []).some(function (p) { return !!p.only_days; });
    })) ? 1 : 0);
  h += '<div class="toolbar" style="margin-top:14px"><button class="btn" onclick="state.editAdvanced=!state.editAdvanced;renderTasks()">' +
    (state.editAdvanced ? '收起高级设置' : '高级设置（权重 / 轮转 / 特殊时段 / 加强岗）') +
    (advCount ? ' <span class="tag">已配置 ' + advCount + ' 项</span>' : '') +
    '</button><span class="muted">日常只需设置上面的班次与停排规则</span></div>';
  if (state.editAdvanced) {
  const wmode = t.weight_mode || 'inherit';
  const wv = function (k) { return t[k] == null ? '' : t[k]; };
  h += '<div class="card"><h3>计分权重</h3>' +
    '<div class="form-row"><label>权重来源</label>' +
    '<select id="tf-weight-mode" onchange="setWeightMode(this.value)">' +
    '<option value="inherit"' + (wmode === 'inherit' ? ' selected' : '') + '>跟随全局（设置页系数）</option>' +
    '<option value="custom"' + (wmode === 'custom' ? ' selected' : '') + '>本排班表单独设置</option>' +
    '</select></div>' +
    (wmode === 'custom'
      ? '<div class="row-inline" style="margin-top:8px">' +
        '<label>周末系数</label><input type="number" step="0.1" min="0" max="9" id="tf-weekend-weight" value="' + esc(wv('weekend_weight')) + '" style="width:84px" onchange="state.editTask.weekend_weight=numOrNull(this.value)">' +
        '<label style="margin-left:14px">节假日系数</label><input type="number" step="0.1" min="0" max="9" id="tf-holiday-weight" value="' + esc(wv('holiday_weight')) + '" style="width:84px" onchange="state.editTask.holiday_weight=numOrNull(this.value)">' +
        '<label style="margin-left:14px">夜班系数</label><input type="number" step="0.1" min="0" max="9" id="tf-night-weight" value="' + esc(wv('night_weight')) + '" style="width:84px" onchange="state.editTask.night_weight=numOrNull(this.value)">' +
        '</div>'
      : '') +
    '<div class="muted" style="margin-top:6px">单班得分 = 考勤权重 × 日期系数 × 夜班系数；留空则使用全局值。系数影响统计、顶班建议与自动排班的公平性。</div></div>';
  const rm = t.rotation_mode || 'none';
  const rotOpt = function (v, label) {
    return '<option value="' + v + '"' + (rm === v ? ' selected' : '') + '>' + label + '</option>';
  };
  h += '<div class="card"><h3>轮转规则</h3>' +
    '<div class="form-row"><label>模式</label>' +
    '<select id="tf-rotation" onchange="setRotationMode(this.value)">' +
    rotOpt('none', '不轮转（按加权负担均衡）') +
    rotOpt('cycle', '上 X 休 Y（人员错峰休息）') +
    rotOpt('fixed_shift', '固定班别（人员固定到各时段）') +
    rotOpt('shift_cycle', '班次轮换（四班三运转）') +
    '</select></div>' +
    (rm === 'cycle'
      ? '<div class="row-inline" style="margin-top:8px">上 <input type="number" min="1" max="60" id="tf-rot-work" value="' + esc(String(t.rotation_work || 1)) + '" style="width:70px" onchange="state.editTask.rotation_work=Number(this.value)"> 天，' +
        '休 <input type="number" min="0" max="60" id="tf-rot-rest" value="' + esc(String(t.rotation_rest || 0)) + '" style="width:70px" onchange="state.editTask.rotation_rest=Number(this.value)"> 天，' +
        '锚点 <input type="date" id="tf-rot-anchor" value="' + esc(t.rotation_anchor || '') + '" onchange="state.editTask.rotation_anchor=this.value">' +
        '<span class="muted">留空默认 2026-01-01</span></div>'
      : '') +
    (rm === 'fixed_shift'
      ? '<div class="muted" style="margin-top:8px">人员按顺序平均分配到各时段并<b>固定班别</b>（第 1 组上第 1 个时段…）。每天排班、不自动休息。</div>'
      : '') +
    (rm === 'shift_cycle'
      ? '<div class="row-inline" style="margin-top:8px">每班连续 <input type="number" min="1" max="30" id="tf-rot-work" value="' + esc(String(t.rotation_work || 2)) + '" style="width:64px" onchange="state.editTask.rotation_work=Number(this.value)"> 天 × ' +
        '组数 <input type="number" min="1" max="20" id="tf-rot-groups" value="' + esc(String(t.rotation_groups || 4)) + '" style="width:64px" onchange="state.editTask.rotation_groups=Number(this.value)">，' +
        '全轮后休 <input type="number" min="0" max="30" id="tf-rot-rest" value="' + esc(String(t.rotation_rest || 2)) + '" style="width:64px" onchange="state.editTask.rotation_rest=Number(this.value)"> 天，' +
        '锚点 <input type="date" id="tf-rot-anchor" value="' + esc(t.rotation_anchor || '') + '" onchange="state.editTask.rotation_anchor=this.value"></div>' +
        '<div class="muted" style="margin-top:6px">例：4 组 × 3 班次、每班 2 天、全轮休 2 天 = 四班三运转（8 天一个周期）。系统按组自动轮换白/中/夜班。</div>'
      : '') +
    '<div class="muted" style="margin-top:6px">轮转只影响<b>自动排班</b>；手工指派仍可选，便于临时顶班。</div></div>';
  if (t.id) {
    h += '<div class="card"><h3>特殊时段（旺季/检修/项目）</h3>' +
      '<div class="muted">指定日期段临时改变停排策略，结束后自动恢复。例如生产旺季改为全年无休、检修期停排。</div>' +
      '<div class="row-inline" style="margin-top:10px">从 <input type="date" id="per-start"> 到 <input type="date" id="per-end"> ' +
      '<select id="per-mode"><option value="all_days">全年无休</option><option value="workdays">仅工作日</option><option value="off_holiday">跳过节假日</option></select> ' +
      '<input id="per-note" placeholder="备注（如 生产旺季）" style="width:170px"> <button class="btn" id="per-add" onclick="addPeriod()">添加</button></div>' +
      '<div id="per-list" style="margin-top:10px">' + periodsHTML(t.id) + '</div></div>';
    h += '<div class="card"><h3>加强岗（自动生成）</h3>' +
      '<div class="muted">为每个时段自动添加「仅节假日/仅周末」岗位，用于节假日加强值守；重复添加会自动跳过。</div>' +
      '<div class="row-inline" style="margin-top:10px">范围 ' +
      '<select id="boost-scope"><option value="holiday">仅节假日</option><option value="weekend">仅周末</option></select>' +
      ' 数量 <input type="number" id="boost-count" min="1" max="5" value="1" style="width:70px">' +
      ' 名称 <input id="boost-name" placeholder="默认：节假日加强岗" style="width:170px">' +
      ' <button class="btn" id="boost-add" onclick="addBoost()">自动添加</button></div></div>';
  }
  h += '<div class="toolbar"><h3>班次时段（共 ' + t.slots.length + ' 个）</h3><span class="spacer"></span>' +
    '<button class="btn" onclick="restoreDefaultSlots()">恢复默认12时段</button>' +
    '<button class="btn" onclick="addSlot(-1)">+ 添加时段</button></div>';
  t.slots.forEach(function (s, i) { h += slotRowHTML(s, i); });
  }
  h += '<div class="toolbar" style="margin-top:14px"><span class="spacer"></span>' +
    '<button class="btn" onclick="cancelEditTask()">取消</button>' +
    '<button class="btn primary" onclick="saveTask()">保存任务</button></div>';
  $('#tab-tasks').innerHTML = h;
}
function cancelEditTask() { state.editTask = null; renderTasks(); }
function restoreDefaultSlots() {
  if (!confirm('将时段恢复为默认的12个（00:00-02:00 ... 22:00-24:00）？保存后该任务已生成的排班会一并清除。')) return;
  state.editTask.slots = defaultSlots();
  renderTasks();
}
function setSlot(i, field, v) { state.editTask.slots[i][field] = v.trim(); }
function setPos(i, j, field, v) { state.editTask.slots[i].positions[j][field] = v; }
function setPosCount(i, n) {
  const s = state.editTask.slots[i];
  while (s.positions.length > n) s.positions.pop();
  while (s.positions.length < n) s.positions.push({ name: '岗位' + (s.positions.length + 1), perm_id: null, perm_ids: [] });
  renderTasks();
}
function addPos(i) {
  const s = state.editTask.slots[i];
  s.positions.push({ name: '岗位' + (s.positions.length + 1), perm_id: null, perm_ids: [] });
  renderTasks();
}
function delPos(i, j) {
  state.editTask.slots[i].positions.splice(j, 1);
  renderTasks();
}
function addSlot(i) {
  state.editTask.slots.splice(i + 1, 0, { start: '00:00', end: '01:00', positions: [{ name: '岗位1', perm_id: null, perm_ids: [] }] });
  renderTasks();
}
function removeSlot(i) {
  if (state.editTask.slots.length <= 1) { toast('至少保留一个时段', true); return; }
  const msg = state.editTask.id
    ? '删除该时段？保存后该时段已生成的排班也会一并删除。'
    : '删除该时段？';
  if (!confirm(msg)) return;
  state.editTask.slots.splice(i, 1);
  renderTasks();
}
async function saveTask() {
  const t = state.editTask;
  if (!t) return;
  if (!t.name || !t.name.trim()) { toast('请输入任务名称', true); return; }
  if (!t.roster_id) { toast('请选择名单', true); return; }
  t.slots.forEach(function (s) {
    s.positions.forEach(function (p, j) { if (!p.name || !p.name.trim()) p.name = '岗位' + (j + 1); });
  });
  const body = {
    name: t.name, roster_id: t.roster_id, slots: t.slots,
    staffing_mode: t.staffing_mode || 'all_days',
    skip_weekend: !!t.skip_weekend, skip_holiday: !!t.skip_holiday,
    weight_mode: t.weight_mode || 'inherit',
    weekend_weight: t.weight_mode === 'custom' ? t.weekend_weight : null,
    holiday_weight: t.weight_mode === 'custom' ? t.holiday_weight : null,
    night_weight: t.weight_mode === 'custom' ? t.night_weight : null,
    rotation_mode: t.rotation_mode || 'none',
    rotation_work: t.rotation_work || 1,
    rotation_rest: t.rotation_rest || 0,
    rotation_anchor: t.rotation_anchor || '',
    rotation_groups: t.rotation_groups || 4,
  };
  try {
    if (t.id) await put('/api/tasks/' + t.id, body);
    else await post('/api/tasks', body);
    state.editTask = null;
    await loadTasks();
    renderTasks();
    toast('任务已保存');
  } catch (e) { toast(e.message, true); }
}

/* ---------------- 排班表 ---------------- */
function openSchedule(id) {
  state.scheduleTaskId = id;
  state.scheduleData = null;
  state.scheduleMsg = null;
  renderTasks();
}
function closeSchedule() {
  state.scheduleTaskId = null;
  state.scheduleData = null;
  state.scheduleMsg = null;
  renderTasks();
}
function defaultFrom() {
  const t = today();
  return t.slice(0, 7) === state.month ? t : state.month + '-01';
}
function minFrom() {
  return state.month === currentMonth() ? today() : state.month + '-01';
}

function renderSchedule() {
  const tid = state.scheduleTaskId;
  const task = state.tasks.find(function (t) { return t.id === tid; });
  const el = $('#tab-tasks');
  el.innerHTML =
    '<div class="toolbar">' +
    '<button class="btn" onclick="closeSchedule()">← 返回任务列表</button>' +
    '<h3>' + esc(task ? task.name : '') + '</h3>' +
    '<span class="spacer"></span>' +
    '<label>月份</label><input type="month" id="sch-month" value="' + state.month + '" onchange="state.month=this.value;renderTasks()">' +
    '<span class="seg">' +
    '<button class="btn small' + (schedView() === 'calendar' ? ' seg-on' : '') + '" id="sch-view-cal" onclick="setSchedView(\'calendar\')">日历</button>' +
    '<button class="btn small' + (schedView() === 'table' ? ' seg-on' : '') + '" id="sch-view-table" onclick="setSchedView(\'table\')">列表</button>' +
    '</span>' +
    '<label class="chk"><input type="checkbox" id="sch-inc"> 从指定日期开始</label>' +
    '<input type="date" id="sch-from" min="' + minFrom() + '" value="' + defaultFrom() + '" style="width:132px">' +
    '<button class="btn" onclick="undoLast()" title="撤销最近一次排班/考勤/人员等修改">撤销</button>' +
    (currentRole() === 'viewer' ? '' : '<button class="btn" onclick="openIcsModal()">订阅日历</button>') +
    '<button class="btn" onclick="printSchedule()">打印</button>' +
    '<button class="btn" onclick="exportScheduleXlsx()">导出 Excel</button>' +
    '<button class="btn primary" onclick="doGenerate()">重新生成排班</button>' +
    (state.month === currentMonth()
      ? '<button class="btn" onclick="doGenerateFromToday()" title="以今天为界，仅重排今天及之后（保留之前不变）">从今天起重排</button>'
      : '') +
    '</div><div id="sched-msg"></div><div class="sched-wrap" id="sched-wrap"><div class="muted" style="padding:14px">加载中…</div></div>';
  loadScheduleGrid();
}
function schedView() {
  if (state.schedView) return state.schedView;
  return window.innerWidth <= 820 ? 'table' : 'calendar';
}
function setSchedView(v) {
  state.schedView = v;
  renderSchedule();
}
function showScheduleMsg() {
  const box = $('#sched-msg');
  if (!box) return;
  if (!state.scheduleMsg) { box.innerHTML = ''; return; }
  box.innerHTML = '<div class="warn-box">' + esc(state.scheduleMsg).replace(/\n/g, '<br>') + '</div>';
}
async function loadScheduleGrid() {
  const parts = state.month.split('-');
  try {
    const data = await get('/api/tasks/' + state.scheduleTaskId + '/schedule?year=' + Number(parts[0]) + '&month=' + Number(parts[1]));
    state.scheduleData = data;
    const wrap = $('#sched-wrap');
    if (wrap) wrap.innerHTML = schedViewHTML(data);
    showScheduleMsg();
  } catch (e) {
    const wrap = $('#sched-wrap');
    if (wrap) wrap.innerHTML = '<div class="card error-text">' + esc(e.message) + '</div>';
  }
}
function kindMark(item) {
  if (!item || !item.kind || item.kind === 'normal') return '';
  return '<span class="tag ' + kindTagClass(item.kind) + '">' + esc(item.kind_label || kindLabel(item.kind)) + '</span>';
}
function dropAttrs(date, pos) {
  return ' data-task="' + state.scheduleTaskId + '" data-date="' + date + '" data-pos="' + pos + '"';
}
function dragSpan(person, name, date, pos) {
  return '<span class="drag-person" draggable="true" data-task="' + state.scheduleTaskId +
    '" data-date="' + date + '" data-pos="' + pos + '" data-person="' + person +
    '" data-name="' + esc(name) + '" title="拖动到其他岗位可换岗">' + esc(name) + '</span>';
}
function moveAssignment(src, dst) {
  if (!src || !dst) return;
  if (src.task !== dst.task) { toast('暂不支持跨排班表拖动', true); return; }
  if (src.date !== dst.date) { toast('请拖到同一天的其他岗位（跨天请用点击编辑）', true); return; }
  if (src.pos === dst.pos) return;
  put('/api/schedule/assign', {
    task_id: Number(dst.task), date: dst.date,
    position_id: Number(dst.pos), person_id: Number(src.person)
  }).then(function () {
    toast('已把 ' + (src.name || '该人员') + ' 调到该岗位');
    loadScheduleGrid();
  }).catch(function (e) { toast(e.message, true); });
}
document.addEventListener('dragstart', function (e) {
  const el = e.target.closest && e.target.closest('.drag-person');
  if (!el) return;
  e.stopPropagation();
  e.dataTransfer.setData('application/x-workday', JSON.stringify({
    task: el.getAttribute('data-task'), date: el.getAttribute('data-date'),
    pos: el.getAttribute('data-pos'), person: el.getAttribute('data-person'),
    name: el.getAttribute('data-name')
  }));
  e.dataTransfer.effectAllowed = 'move';
  el.classList.add('dragging');
});
document.addEventListener('dragend', function (e) {
  const el = e.target.closest && e.target.closest('.drag-person');
  if (el) el.classList.remove('dragging');
});
document.addEventListener('dragover', function (e) {
  const z = e.target.closest && e.target.closest('.drop-zone');
  if (!z) return;
  e.preventDefault();
  e.stopPropagation();
  e.dataTransfer.dropEffect = 'move';
  z.classList.add('drag-over');
});
document.addEventListener('dragleave', function (e) {
  const z = e.target.closest && e.target.closest('.drop-zone');
  if (z) z.classList.remove('drag-over');
});
document.addEventListener('drop', function (e) {
  const z = e.target.closest && e.target.closest('.drop-zone');
  if (!z) return;
  e.preventDefault();
  e.stopPropagation();
  z.classList.remove('drag-over');
  let payload;
  try { payload = JSON.parse(e.dataTransfer.getData('application/x-workday')); } catch (err) { return; }
  moveAssignment(payload, {
    task: z.getAttribute('data-task'), date: z.getAttribute('data-date'), pos: z.getAttribute('data-pos')
  });
});

function schedViewHTML(d) {
  return schedView() === 'table' ? gridHTML(d) : calendarHTML(d);
}
function calendarHTML(d) {
  const wd = ['一', '二', '三', '四', '五', '六', '日'];
  const td = today();
  const lockPast = ((state.meta.settings || {}).lock_past || '1') === '1';
  const lead = d.days.length ? d.days[0].weekday : 0;
  let h = '<div class="cal"><div class="cal-hrow">' +
    wd.map(function (x) { return '<div class="cal-hd">周' + x + '</div>'; }).join('') +
    '</div><div class="cal-grid">';
  for (let i = 0; i < lead; i++) h += '<div class="cal-cell blank"></div>';
  d.days.forEach(function (day) {
    const isToday = day.date === td;
    const isPast = lockPast && day.date < td;
    let body = '';
    d.slots.forEach(function (s) {
      let rowsH = '';
      s.positions.forEach(function (p) {
        const rows = (d.cells[day.date] || {})[p.id] || [];
        const base = rows.find(function (r) { return r.cover_of == null; });
        const covers = rows.filter(function (r) { return r.cover_of != null; });
        const eff = covers.length ? covers[covers.length - 1] : base;
        let who;
        if (!base) {
          who = '<span class="cal-none">—</span>';
        } else if (covers.length) {
          who = '<span class="cover-mark">' + dragSpan(eff.person_id, eff.name, day.date, p.id) + '</span> ' +
            '<span class="muted">(代' + esc(base.name) + ')</span>';
          if (base.kind && base.kind !== 'normal') who += ' ' + kindMark(base);
        } else {
          who = dragSpan(base.person_id, base.name, day.date, p.id) + kindMark(base);
        }
        rowsH += '<div class="cal-pos-row drop-zone"' + dropAttrs(day.date, p.id) + '><span class="cal-pos">' + esc(p.name) + '</span>' +
          '<span class="cal-who">' + who + '</span></div>';
      });
      if (!rowsH) return;
      body += '<div class="cal-slot" ' +
        (isPast ? 'onclick="pastLockedMsg()"' : 'onclick="openAssignModal(\'' + day.date + '\',' + s.id + ')"') +
        '><div class="cal-time">' + esc(String(s.start).slice(0, 5)) + '–' + esc(String(s.end).slice(0, 5)) + '</div>' +
        rowsH + '</div>';
    });
    h += '<div class="cal-cell' + (isToday ? ' today' : '') + (isPast ? ' past' : '') +
      (day.is_weekend ? ' weekend' : '') + (day.day_type === 'holiday' ? ' holiday' : '') +
      (day.day_type === 'makeup' ? ' makeup' : '') + (day.staffed === false ? ' skip' : '') +
      '" data-day-type="' + esc(day.day_type || 'workday') + '"' +
      (isPast ? ' title="历史日期已锁定"' : '') + '>' +
      '<div class="cal-num">' + day.day + '<span class="cal-wd">周' + wd[day.weekday] + '</span>' +
      (day.holiday_name ? '<span class="cal-tag">' + esc(day.holiday_name) + '</span>' : '') +
      (day.staffed === false ? '<span class="cal-skip">停排</span>' : '') + '</div>' +
      (body || '<div class="cal-empty">—</div>') + '</div>';
  });
  return h + '</div></div>';
}
function pastLockedMsg() {
  toast('历史排班已锁定，不能修改（可在「设置 → 排班规则」关闭）', true);
}
function gridHTML(d) {
  const wd = ['一', '二', '三', '四', '五', '六', '日'];
  const td = today();
  const lockPast = ((state.meta.settings || {}).lock_past || '1') === '1';
  let h = '<table class="sched"><thead><tr><th class="corner">日期＼ 班次</th>';
  d.slots.forEach(function (s) {
    h += '<th>' + esc(s.start) + '-' + esc(s.end) + '</th>';
  });
  h += '</tr></thead><tbody>';
  d.days.forEach(function (day) {
    const isToday = day.date === td;
    const isPast = lockPast && day.date < td;
    const cls = (isToday ? ' today' : '') + (isPast ? ' past' : '') +
      (day.is_weekend ? ' weekend' : '') + (day.day_type === 'holiday' ? ' holiday' : '') +
      (day.staffed === false ? ' skip' : '');
    h += '<tr><td class="timecol' + cls + '"' + (isPast ? ' title="历史日期已锁定"' : '') + '>' +
      day.day + '日 周' + wd[day.weekday] +
      (day.holiday_name ? '<div class="cal-tag">' + esc(day.holiday_name) + '</div>' : '') +
      (day.staffed === false ? '<div class="cal-skip">停排' + (day.skip_reason ? '·' + esc(day.skip_reason) : '') + '</div>' : '') + '</td>';
    d.slots.forEach(function (s) {
      let inner = '';
      s.positions.forEach(function (p) {
        const rows = (d.cells[day.date] || {})[p.id] || [];
        const base = rows.find(function (r) { return r.cover_of == null; });
        const covers = rows.filter(function (r) { return r.cover_of != null; });
        if (!base) {
          inner += '<div class="sched-pos drop-zone"' + dropAttrs(day.date, p.id) + '><span class="pn">' + esc(p.name) + '</span> <span class="sched-empty">—</span></div>';
          return;
        }
        let who;
        if (covers.length) {
          const eff = covers[covers.length - 1];
          who = '<span class="cover-mark">' + dragSpan(eff.person_id, eff.name, day.date, p.id) + '</span> <span class="muted">(代' + esc(base.name) + ')</span>';
        } else {
          who = dragSpan(base.person_id, base.name, day.date, p.id) + kindMark(base);
        }
        if (covers.length && base.kind && base.kind !== 'normal') who += ' ' + kindMark(base);
        inner += '<div class="sched-pos drop-zone"' + dropAttrs(day.date, p.id) + '><span class="pn">' + esc(p.name) + '</span> ' + who + '</div>';
      });
      h += '<td class="cell' + cls + '" ' +
        (isPast ? 'onclick="pastLockedMsg()" title="历史排班已锁定，不能修改"'
          : 'onclick="openAssignModal(\'' + day.date + '\',' + s.id + ')"') +
        '>' + (inner || '<span class="sched-empty">—</span>') + '</td>';
    });
    h += '</tr>';
  });
  return h + '</tbody></table>';
}
async function runGenerate(startDate) {
  const parts = state.month.split('-');
  const body = { year: Number(parts[0]), month: Number(parts[1]) };
  if (startDate) body.start_date = startDate;
  const url = '/api/tasks/' + state.scheduleTaskId + '/generate';
  let preview = null;
  try {
    preview = await post(url, Object.assign({}, body, { dry_run: true }));
  } catch (e) {
    toast(e.message, true);
    return;
  }
  if (preview && preview.skipped_count > 0) {
    const list = (preview.skipped || []).slice(0, 8).map(function (x) { return x.date + '（' + x.reason + '）'; }).join('、');
    if (!confirm('本次将排班 ' + preview.days + ' 天，停排 ' + preview.skipped_count + ' 天：\n' +
      list + (preview.skipped_count > 8 ? ' …' : '') + '\n\n确定生成吗？')) return;
  }
  const r = await post(url, body);
  const from = r.locked_from || startDate;
  const head = r.incremental
    ? '已从 ' + from + ' 重新生成 ' + r.days + ' 天（保留前 ' + r.kept_days + ' 天不变）'
    : '已生成 ' + r.days + ' 天';
  const lockNote = r.locked_from ? '（历史已锁定，自动从 ' + r.locked_from + ' 起重排）' : '';
  if (r.warnings && r.warnings.length) {
    state.scheduleMsg = head + lockNote + '，但以下时段未能排满（人员/权限不足）：\n' + r.warnings.join('\n');
    toast('已生成，存在未排满岗位', true);
  } else {
    state.scheduleMsg = head + lockNote + '。';
    toast('排班已生成' + (r.locked_from ? '（历史已锁定）' : ''));
  }
  await loadScheduleGrid();
}
async function doGenerate() {
  if (!requireEditable(doGenerate)) return;
  const parts = state.month.split('-');
  const incEl = $('#sch-inc'), fromEl = $('#sch-from');
  const inc = !!(incEl && incEl.checked);
  const from = (fromEl && fromEl.value) || '';
  if (inc) {
    if (!from || from.slice(0, 7) !== state.month) {
      toast('请选择本月内的「从指定日期开始」日期', true);
      return;
    }
    const kept = (Number(from.slice(8, 10)) || 1) - 1;
    if (!confirm('将只重新生成 ' + from + ' 至月末的排班（该月 1 日 ~ ' +
        String(kept).padStart(2, '0') + ' 日的排班保持不变），按当前名单分配这段排班。继续？')) return;
  } else {
    if (!confirm('将重新生成 ' + Number(parts[0]) + '年' + Number(parts[1]) + '月 的排班，该月已有排班会被覆盖，继续？')) return;
  }
  try {
    await runGenerate(inc ? from : null);
  } catch (e) { toast(e.message, true); }
}
async function doGenerateFromToday() {
  if (!requireEditable(doGenerateFromToday)) return;
  const t = today();
  if (t.slice(0, 7) !== state.month) {
    toast('当前查看的不是本月，「从今天起重排」仅对本月可用', true);
    return;
  }
  const kept = Number(t.slice(8, 10)) - 1;
  if (!confirm('将从今天 ' + t + ' 起重新生成排班（该月 1 日 ~ ' +
      String(kept).padStart(2, '0') + ' 日的排班保持不变），按当前名单分配这段排班。继续？')) return;
  try {
    await runGenerate(t);
  } catch (e) { toast(e.message, true); }
}
async function openAssignModal(date, slotId) {
  if (!requireEditable(function () { openAssignModal(date, slotId); })) return;
  const d = state.scheduleData;
  if (!d) return;
  const slot = d.slots.find(function (x) { return x.id === slotId; });
  const task = state.tasks.find(function (t) { return t.id === state.scheduleTaskId; });
  if (!slot || !task) return;
  try {
    const res = await Promise.all([
      get('/api/rosters/' + task.roster_id + '/persons'),
      get('/api/attendance?date=' + date),
    ]);
    const persons = res[0], att = res[1];
    const busy = new Set();
    Object.values(d.cells[date] || {}).forEach(function (rows) {
      rows.forEach(function (r) { busy.add(r.person_id); });
    });
    const absent = new Set();
    att.groups.forEach(function (g) {
      const all = (g.base ? [g.base] : []).concat(g.covers);
      all.forEach(function (it) {
        if (isAbsentKind(it.kind)) absent.add(it.person_id);
      });
    });
    att.extra_records.forEach(function (r) {
      if (r.kind && isAbsentKind(r.kind)) absent.add(r.person_id);
    });

    state.assignCtx = { persons: persons, absent: absent, busy: busy, positions: [] };
    let h = '<div class="muted" style="margin-bottom:8px">' + date + ' · ' + esc(slot.start) + '-' + esc(slot.end) +
      '　点击下拉更换该岗位人员（✗ 表示不符合条件；「当天已排」的人仍可选择，选中后会自动从原岗位移入本岗位）</div>' +
      '<div class="form-row"><label style="min-width:110px">搜索人员</label>' +
      '<input type="text" id="as-search" placeholder="姓名 / 工号 / 电话，空格分隔多个关键词" style="min-width:280px;flex:1" oninput="filterAssign(this.value)">' +
      '<span class="muted" id="as-count">共 ' + persons.length + ' 人</span></div>';
    slot.positions.forEach(function (p) {
      const rows = (d.cells[date] || {})[p.id] || [];
      const base = rows.find(function (r) { return r.cover_of == null; });
      const covers = rows.filter(function (r) { return r.cover_of != null; });
      const currentId = base ? (covers.length ? covers[covers.length - 1].person_id : base.person_id) : null;
      state.assignCtx.positions.push({
        id: p.id,
        need: p.perm_ids || (p.perm_id != null ? [p.perm_id] : []),
        currentId: currentId,
        hasBase: !!base,
      });
      h += '<div class="form-row"><label style="min-width:110px">岗位「' + esc(p.name) + '」</label>';
      h += '<select id="as-sel-' + p.id + '" onchange="doAssign(\'' + date + '\',' + slotId + ',' + p.id + ',this.value)">' +
        assignOptionsHTML(p.id, '') + '</select>';
      if (base) h += '<button class="btn small danger" onclick="doAssign(\'' + date + '\',' + slotId + ',' + p.id + ',\'\')">清空</button>';
      h += '<span class="muted">需权限：' + esc(p.perm_name || '不限') + '</span></div>';
      if (covers.length && base) {
        h += '<div class="muted" style="margin:-2px 0 10px 120px">底班：' + esc(base.name) +
          '，当前顶班：' + esc(covers[covers.length - 1].name) + '（撤销顶班请到「考勤与顶班」）</div>';
      }
    });
    openModal('调整排班', h);
  } catch (e) { toast(e.message, true); }
}
function assignOptionsHTML(posId, query) {
  const c = state.assignCtx;
  const pos = c.positions.filter(function (x) { return x.id === posId; })[0];
  const hits = searchPersons(c.persons, query);
  const cur = pos.currentId == null ? null : c.persons.filter(function (x) { return x.id === pos.currentId; })[0];
  let h = '<option value="">' + (pos.hasBase ? '保持不变' : '（空缺）') + '</option>';
  if (cur && !hits.some(function (x) { return x.p.id === pos.currentId; })) {
    h += '<option value="' + cur.id + '" selected>' + esc(cur.name) + '（当前）</option>';
  }
  hits.forEach(function (x) {
    const pp = x.p;
    const flags = [];
    let blocked = false;
    if (c.absent.has(pp.id)) { flags.push('不在岗'); blocked = true; }
    if (pos.need.length && pos.need.some(function (id) { return !(pp.perm_ids || []).includes(id); })) { flags.push('无权限'); blocked = true; }
    if (c.busy.has(pp.id) && pp.id !== pos.currentId) flags.push('当天已排');
    h += '<option value="' + pp.id + '"' + (blocked ? ' disabled' : '') +
      (pp.id === pos.currentId ? ' selected' : '') + '>' + esc(pp.name) +
      (pp.code ? '（' + esc(pp.code) + '）' : '') + (flags.length ? ' ✗' + flags.join(' ✗') : '') + '</option>';
  });
  if (!hits.length) h += '<option value="" disabled>无匹配人员</option>';
  return h;
}
function filterAssign(v) {
  const c = state.assignCtx;
  if (!c) return;
  c.positions.forEach(function (pos) {
    const el = document.getElementById('as-sel-' + pos.id);
    if (el) el.innerHTML = assignOptionsHTML(pos.id, v);
  });
  const cnt = document.getElementById('as-count');
  if (cnt) {
    const n = searchPersons(c.persons, v).length;
    cnt.textContent = parseQuery(v).length ? ('匹配 ' + n + ' / ' + c.persons.length + ' 人') : ('共 ' + c.persons.length + ' 人');
  }
}
async function doAssign(date, slotId, positionId, val) {
  const personId = val === '' ? null : Number(val);
  const day = ((state.scheduleData || {}).days || []).find(function (x) { return x.date === date; });
  if (day && day.staffed === false && personId !== null) {
    if (!confirm(date + ' 按当前规则停排（' + (day.skip_reason || '休息日') + '），确定临时安排值班吗？')) {
      await openAssignModal(date, slotId);
      return;
    }
  }
  try {
    await put('/api/schedule/assign', {
      task_id: state.scheduleTaskId, date: date, position_id: positionId, person_id: personId,
    });
    closeModal();
    await loadScheduleGrid();
    toast('排班已更新');
  } catch (e) {
    toast(e.message, true);
    openAssignModal(date, slotId);
  }
}

/* ================= 人员名单 ================= */
function renderRoster() {
  const el = $('#tab-roster');
  el.innerHTML = '<div class="grid2"><div id="roster-list"></div><div id="roster-right"></div></div>';
  renderRosterList();
  renderPersons();
}
function renderRosterList() {
  let h = '<div class="toolbar"><h3>名单</h3><span class="spacer"></span><button class="btn primary" onclick="newRoster()">+ 新建名单</button></div>';
  if (!state.rosters.length) h += '<div class="card muted">还没有名单，点击「新建名单」。</div>';
  state.rosters.forEach(function (r) {
    h += '<div class="roster-item' + (r.id === state.activeRosterId ? ' active' : '') + '" onclick="selectRoster(' + r.id + ')">' +
      '<span class="rn">' + esc(r.name) + '</span><span class="muted">' + r.count + '人</span>' +
      '<button class="btn small" onclick="event.stopPropagation();renameRoster(' + r.id + ')">改名</button>' +
      '<button class="btn small danger" onclick="event.stopPropagation();removeRoster(' + r.id + ')">删除</button></div>';
  });
  $('#roster-list').innerHTML = h;
}
async function newRoster() {
  if (!requireEditable(newRoster)) return;
  const name = prompt('新名单名称（如：运维一班名单）：');
  if (!name || !name.trim()) return;
  try {
    const r = await post('/api/rosters', { name: name.trim() });
    await loadRosters();
    state.activeRosterId = r.id;
    state.personPage = 0;
    renderRoster();
    toast('名单已创建');
  } catch (e) { toast(e.message, true); }
}
async function renameRoster(id) {
  if (!requireEditable(function () { renameRoster(id); })) return;
  const r = state.rosters.find(function (x) { return x.id === id; });
  const name = prompt('名单名称：', r ? r.name : '');
  if (!name || !name.trim()) return;
  try {
    await put('/api/rosters/' + id, { name: name.trim() });
    await loadRosters();
    renderRoster();
    toast('已保存');
  } catch (e) { toast(e.message, true); }
}
async function removeRoster(id) {
  if (!requireEditable(function () { removeRoster(id); })) return;
  const r = state.rosters.find(function (x) { return x.id === id; });
  if (!confirm('确定删除名单「' + (r ? r.name : '') + '」及其全部人员？')) return;
  try {
    await del('/api/rosters/' + id);
    if (state.activeRosterId === id) state.activeRosterId = null;
    await loadRosters();
    renderRoster();
    toast('已删除');
  } catch (e) { toast(e.message, true); }
}
function selectRoster(id) { state.activeRosterId = id; state.personPage = 0; renderRoster(); }

async function renderPersons() {
  const box = $('#roster-right');
  if (!box) return;
  if (!state.activeRosterId) { box.innerHTML = '<div class="card muted">请先创建名单，再录入人员。</div>'; return; }
  box.innerHTML = '<div class="card">加载中…</div>';
  let persons;
  try {
    persons = await get('/api/rosters/' + state.activeRosterId + '/persons');
  } catch (e) {
    box.innerHTML = '<div class="card error-text">' + esc(e.message) + '</div>';
    return;
  }
  state.persons = persons;
  const disabledN = persons.filter(function (x) { return x.status === 'disabled'; }).length;
  const activeN = persons.length - disabledN;
  const rr = state.rosters.find(function (x) { return x.id === state.activeRosterId; });
  let h = '<div class="card"><div class="toolbar"><h3>人员：' + esc(rr ? rr.name : '') +
    '（在用 ' + activeN + ' 人' + (disabledN ? '，停用 ' + disabledN + ' 人' : '') + '）</h3>' +
    '<span class="spacer"></span>' +
    '<input type="text" id="pf-search" placeholder="搜索：姓名 / 工号 / 电话，空格分隔" value="' + esc(state.personQuery || '') +
    '" style="min-width:240px" oninput="filterPersonRows(this.value)">' +
    '<label class="chk"><input type="checkbox" ' + (state.showDisabled ? 'checked' : '') +
    ' onchange="toggleShowDisabled(this.checked)">显示已停用</label>' +
    '<input type="file" id="pf-import" accept=".xlsx,.xls,.ods,.csv" style="display:none" onchange="onImportFile(this)">' +
    '<button class="btn" onclick="importPersons()">导入 Excel</button>' +
    '<button class="btn" onclick="downloadTemplate()">下载模板</button>' +
    '<button class="btn" onclick="exportPersonsXlsx()">导出 Excel</button>' +
    '<button class="btn primary" onclick="openPersonModal(null)">+ 新增人员</button></div>' +
    '<div id="person-rows"></div></div>';
  box.innerHTML = h;
  renderPersonRows();
}
function filterPersonRows(v) {
  state.personQuery = v;
  state.personPage = 0;
  renderPersonRows();
}
const PERSON_PAGE_SIZE = 20;
async function saveWebhookUrl() {
  const v = (($('#webhook-url') || {}).value || '').trim();
  if (v && !/^https?:\/\//.test(v)) { toast('地址需以 http:// 或 https:// 开头', true); return; }
  try {
    await put('/api/settings', { webhook_url: v });
    state.meta.settings.webhook_url = v;
    toast(v ? 'Webhook 已保存' : 'Webhook 已关闭');
  } catch (e) { toast(e.message, true); }
}
async function testWebhook() {
  try {
    const r = await post('/api/webhook/test', {});
    toast('测试推送成功（' + (r.platform || '目标') + ' HTTP ' + r.status + '）');
  } catch (e) { toast(e.message, true); }
}

async function saveAdminTokenFromUI() {
  const el = $('#admin-token');
  const v = (el && el.value || '').trim();
  if (!v) { toast('请输入口令', true); return; }
  try {
    await put('/api/settings', { admin_token: v });
    saveAdminToken(v);
    state.meta.settings.admin_token_set = '1';
    setAuth('admin');
    toast('口令已保存（当前为管理员）');
    renderSettings();
  } catch (e) { toast(e.message, true); }
}
async function clearAdminToken() {
  if (!confirm('确定清除管理员口令？（清除后任何人可直接修改数据）')) return;
  try {
    await put('/api/settings', { admin_token: '' });
    saveAdminToken('');
    state.meta.settings.admin_token_set = '0';
    setAuth('admin');
    toast('口令已清除');
    renderSettings();
  } catch (e) { toast(e.message, true); }
}

function exportPersonsXlsx() {
  if (!state.activeRosterId) { toast('请先选择名单', true); return; }
  dl('/api/rosters/' + state.activeRosterId + '/persons/export', 'persons.xlsx');
}
function printSchedule() {
  const d = state.scheduleData;
  if (!d) { toast('排班尚未加载', true); return; }
  const task = state.tasks.find(function (t) { return t.id === state.scheduleTaskId; });
  const title = (task ? task.name : '排班表') + '　' + state.month;
  const w = window.open('', '_blank');
  if (!w) { toast('浏览器拦截了打印窗口，请允许弹窗后重试', true); return; }
  const css = [
    '@page{size:A4 landscape;margin:8mm}',
    'html,body{background:#fff!important;color:#000!important}',
    'body{margin:0;padding:0;font-family:system-ui,"PingFang SC","Microsoft YaHei",sans-serif}',
    'h1{font-size:15pt;margin:0 0 4mm;font-weight:600}',
    '.meta{font-size:8.5pt;color:#444;margin:0 0 4mm}',
    'table.sched{width:100%;border-collapse:collapse;font-size:8.5pt}',
    'table.sched th,table.sched td{border:1px solid #888!important;padding:3px 4px!important;position:static!important;background:#fff!important}',
    'table.sched th{background:#eee!important;font-weight:600}',
    'table.sched td.timecol{white-space:nowrap;font-weight:600;background:#f6f6f6!important}',
    'table.sched td.cell:hover{background:#fff!important}',
    '.sched-pos{margin:1px 0}',
    '.pn{color:#555;margin-right:2px}',
    '.muted{color:#777}',
    '.tag{border:1px solid #999;border-radius:3px;padding:0 3px;font-size:7.5pt}',
    '.cal,.toolbar,button,.tag.cover-mark{display:none!important}',
  ].join('\n');
  w.document.write('<!DOCTYPE html><html lang="zh-CN" data-theme="light"><head><meta charset="utf-8">' +
    '<title>' + esc(title) + '</title>' +
    '<link rel="stylesheet" href="' + location.origin + '/static/style.css">' +
    '<style>' + css + '</style></head><body>' +
    '<h1>' + esc(title) + '</h1>' +
    '<div class="meta">打印时间：' + new Date().toLocaleString('zh-CN') + '　共 ' + d.days.length + ' 天</div>' +
    gridHTML(d) +
    '</body></html>');
  w.document.close();
  w.focus();
  setTimeout(function () { try { w.print(); } catch (e) {} }, 350);
}

function exportScheduleXlsx() {
  if (!state.scheduleTaskId) { toast('请先打开一个排班表', true); return; }
  const parts = state.month.split('-');
  dl('/api/tasks/' + state.scheduleTaskId + '/schedule/export?year=' +
    Number(parts[0]) + '&month=' + Number(parts[1]), 'schedule.xlsx');
}
async function openIcsModal() {
  if (!state.scheduleTaskId) { toast('请先打开一个排班表', true); return; }
  try {
    const r = await post('/api/ics/token', {});
    const d = new Date();
    const from = today();
    const t2 = new Date(d.getTime() + 120 * 86400000);
    const to = t2.getFullYear() + '-' + pad2(t2.getMonth() + 1) + '-' + pad2(t2.getDate());
    const url = location.origin + '/api/tasks/' + state.scheduleTaskId + '/calendar.ics?token=' +
      encodeURIComponent(r.token) + '&from=' + from + '&to=' + to;
    openModal('订阅日历',
      '<div class="muted">把下面的地址添加到手机日历 / Outlook 的「订阅日历」，即可自动同步排班（只读）。</div>' +
      '<div class="form-row" style="margin-top:12px"><input id="ics-url" readonly value="' + esc(url) + '" style="flex:1;min-width:340px" onclick="this.select()">' +
      '<button class="btn primary small" onclick="copyIcsUrl()">复制</button></div>' +
      '<div class="muted" style="margin-top:8px">范围：' + from + ' ~ ' + to + '（可修改地址里的 from/to）。</div>' +
      '<div class="muted">个人订阅：把地址中的 /api/tasks/' + state.scheduleTaskId + ' 换成 /api/persons/人员ID。</div>');
  } catch (e) { toast(e.message, true); }
}
function copyIcsUrl() {
  const el = $('#ics-url');
  if (!el) return;
  el.select();
  const done = function () { toast('地址已复制'); };
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(el.value).then(done).catch(function () { document.execCommand('copy'); done(); });
  } else { document.execCommand('copy'); done(); }
}
function exportMonthlyReport() {
  let y = state.statsYear;
  let m = state.statsMonth;
  const d = new Date();
  if (!y) { y = d.getFullYear(); m = d.getMonth() + 1; }
  if (!m) { m = d.getMonth() + 1; }
  dl('/api/reports/monthly?year=' + y + '&month=' + m, 'report-' + y + '-' + pad2(m) + '.xlsx');
}
function exportStatsXlsx() {
  const y = state.statsYear;
  const m = (y !== 0 && state.statsMonth) ? state.statsMonth : 0;
  dl('/api/stats/export?year=' + y + '&month=' + m, 'stats.xlsx');
}

function importPersons() {
  if (!requireEditable(importPersons)) return;
  if (!state.activeRosterId) { toast('请先创建/选择名单', true); return; }
  const inp = $('#pf-import');
  if (inp) { inp.value = ''; inp.click(); }
}
function downloadTemplate() {
  location.href = '/api/templates/persons.csv';
}
async function onImportFile(inp) {
  const f = inp.files && inp.files[0];
  if (!f) return;
  if (!state.activeRosterId) { toast('请先创建/选择名单', true); return; }
  toast('导入中…');
  try {
    const buf = await f.arrayBuffer();
    const doImport = async function (retried) {
      const res = await fetch('/api/rosters/' + state.activeRosterId + '/persons/import', {
        method: 'POST',
        headers: authHeaders({ 'Content-Type': 'application/octet-stream' }),
        body: buf,
      });
      if (res.status === 401 && !retried) {
        const ok = await openLogin('导入需要管理员登录');
        if (ok) return doImport(true);
      }
      return res;
    };
    const res = await doImport(false);
    let data = {};
    try { data = await res.json(); } catch (e) { data = {}; }
    if (!res.ok) throw new Error(data.error || ('导入失败 HTTP ' + res.status));
    let msg = '导入完成：新增 ' + data.imported + ' 人';
    if (data.skipped) msg += '，跳过 ' + data.skipped + ' 行';
    toast(msg);
    if (data.warnings && data.warnings.length) {
      openModal('导入结果', '<div style="margin-bottom:10px"><b>' + esc(msg) + '</b></div>' +
        '<div class="warn-box">' + data.warnings.map(function (w) { return esc(w); }).join('<br>') + '</div>', { wide: true });
    }
    await renderPersons();
  } catch (e) {
    toast(e.message, true);
  }
}

function renderPersonRows() {
  const box = $('#person-rows');
  if (!box) return;
  const persons = state.persons || [];
  if (!persons.length) {
    box.innerHTML = '<div class="muted">还没有人员。点击「新增人员」录入姓名、类别与权限。</div>';
    return;
  }
  const q = state.personQuery || '';
  const hits = searchPersons(persons, q);
  if (!hits.length) {
    box.innerHTML = '<div class="muted">没有匹配「' + esc(q) + '」的人员。</div>';
    return;
  }
  const pages = Math.max(1, Math.ceil(hits.length / PERSON_PAGE_SIZE));
  let page = state.personPage || 0;
  if (page < 0) page = 0;
  if (page > pages - 1) page = pages - 1;
  state.personPage = page;
  const from = page * PERSON_PAGE_SIZE;
  const slice = hits.slice(from, from + PERSON_PAGE_SIZE);
  let h = '';
  if (parseQuery(q).length) {
    h += '<div class="muted" style="margin-bottom:6px">匹配 ' + hits.length + ' / ' + persons.length + ' 人</div>';
  }
  h += '<table class="list"><thead><tr><th>姓名</th><th>工号</th><th>电话</th><th>类别</th><th>权限</th><th>偏好权限</th><th>备注</th><th>操作</th></tr></thead><tbody>';
  slice.forEach(function (x) {
    const p = x.p;
    const dis = p.status === 'disabled';
    h += '<tr' + (dis ? ' class="row-disabled"' : '') + '><td><b>' + hl(p.name, q) + '</b>' +
      (dis ? ' <span class="tag orange">已停用</span>' : '') + '</td><td>' + hl(p.code, q) + '</td><td>' + hl(p.phone, q) + '</td>' +
      '<td>' + esc(catName(p.category_id)) + '</td><td>' +
      (p.perm_ids || []).map(function (id) { return '<span class="tag">' + esc(permName(id)) + '</span>'; }).join('') +
      ((p.perm_ids || []).length ? '' : '<span class="muted">无</span>') +
      '</td><td>' + (esc(permName(p.preferred_perm_id)) || '<span class="muted">无</span>') + '</td>' +
      '<td>' + hl(p.remark, q) + '</td><td class="act">' +
      (dis
        ? '<button class="btn small" onclick="restorePerson(' + p.id + ')">恢复</button>'
        : '<button class="btn small" onclick="openPersonModal(' + p.id + ')">编辑</button> ' +
          '<button class="btn small danger" onclick="removePerson(' + p.id + ')">停用</button>') +
      '</td></tr>';
  });
  h += '</tbody></table>';
  h += '<div class="pager-bar">' +
    '<span class="muted">第 ' + (from + 1) + '–' + (from + slice.length) + ' 条 / 共 ' + hits.length + ' 人</span>' +
    '<span class="spacer"></span>' +
    '<button class="btn small" ' + (page === 0 ? 'disabled' : '') + ' onclick="personGoto(' + (page - 1) + ')">‹ 上一页</button>' +
    '<span class="muted pager-idx">' + (page + 1) + ' / ' + pages + '</span>' +
    '<button class="btn small" ' + (page >= pages - 1 ? 'disabled' : '') + ' onclick="personGoto(' + (page + 1) + ')">下一页 ›</button>' +
    '</div>';
  box.innerHTML = h;
}
function personGoto(p) {
  state.personPage = p;
  renderPersonRows();
}
async function toggleShowDisabled(on) {
  state.showDisabled = on;
  try {
    await post('/api/settings', { show_disabled: on ? '1' : '0' });
  } catch (e) {
    toast('保存设置失败：' + e.message, true);
    return;
  }
  await renderPersons();
}
function openPersonModal(pid) {
  if (!requireEditable(function () { openPersonModal(pid); })) return;
  const p = pid ? state.persons.find(function (x) { return x.id === pid; }) : null;
  const catId = p ? p.category_id : null;
  const permSet = new Set(p ? (p.perm_ids || []) : []);
  let h = '<input type="hidden" id="pf-id" value="' + (p ? p.id : '') + '">' +
    '<div class="form-row"><label>姓名 *</label><input type="text" id="pf-name" value="' + esc(p ? p.name : '') + '"></div>' +
    '<div class="form-row"><label>工号</label><input type="text" id="pf-code" value="' + esc(p ? p.code : '') + '">' +
    '<label>电话</label><input type="text" id="pf-phone" value="' + esc(p ? p.phone : '') + '"></div>' +
    '<div class="form-row"><label>类别</label><select id="pf-cat" onchange="onCatChange()"><option value="">无</option>';
  state.meta.categories.forEach(function (c) {
    h += '<option value="' + c.id + '"' + (c.id === catId ? ' selected' : '') + '>' + esc(c.name) + '</option>';
  });
  h += '</select><span class="muted">选择类别自动带出默认权限，可再手动勾选调整</span></div>' +
    '<div class="form-row"><label>权限</label><div class="perm-box" id="pf-perms">';
  state.meta.permissions.forEach(function (pm) {
    h += '<label class="ck"><input type="checkbox" value="' + pm.id + '"' + (permSet.has(pm.id) ? ' checked' : '') + '>' + esc(pm.name) + '</label>';
  });
  h += '</div></div><div class="form-row"><label>偏好权限</label><select id="pf-pref"><option value="">无</option>';
  state.meta.permissions.forEach(function (pm) {
    h += '<option value="' + pm.id + '"' + (p && p.preferred_perm_id === pm.id ? ' selected' : '') + '>' + esc(pm.name) + '</option>';
  });
  h += '</select><span class="muted">自动排班时优先安排与其偏好相符的岗位</span></div>' +
    '<div class="form-row"><label>备注</label><input type="text" id="pf-remark" style="min-width:320px" value="' + esc(p ? p.remark : '') + '"></div>' +
    '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="savePerson()">保存</button></div>';
  openModal(p ? '编辑人员' : '新增人员', h);
}
function onCatChange() {
  const cid = Number($('#pf-cat').value) || null;
  const c = state.meta.categories.find(function (x) { return x.id === cid; });
  if (!c) return;
  document.querySelectorAll('#pf-perms input').forEach(function (cb) {
    cb.checked = (c.perm_ids || []).includes(Number(cb.value));
  });
  if (c.preferred_perm_id) $('#pf-pref').value = String(c.preferred_perm_id);
}
async function savePerson() {
  const id = $('#pf-id').value;
  const body = {
    roster_id: state.activeRosterId,
    name: $('#pf-name').value,
    code: $('#pf-code').value,
    phone: $('#pf-phone').value,
    category_id: Number($('#pf-cat').value) || null,
    perm_ids: Array.from(document.querySelectorAll('#pf-perms input:checked')).map(function (cb) { return Number(cb.value); }),
    preferred_perm_id: Number($('#pf-pref').value) || null,
    remark: $('#pf-remark').value,
  };
  try {
    if (id) await put('/api/persons/' + id, body);
    else await post('/api/persons', body);
    closeModal();
    toast('已保存');
    await loadRosters();
    renderRoster();
  } catch (e) { toast(e.message, true); }
}
async function removePerson(id) {
  if (!requireEditable(function () { removePerson(id); })) return;
  const p = state.persons.find(function (x) { return x.id === id; });
  if (!confirm('确定停用人员「' + (p ? p.name : '') + '」？\n' +
    '停用后不会再被排班，但历史排班与考勤记录保留；可随时恢复。')) return;
  try {
    await del('/api/persons/' + id);
    await loadRosters();
    renderRoster();
    toast('已停用');
  } catch (e) { toast(e.message, true); }
}

async function restorePerson(id) {
  if (!requireEditable(function () { restorePerson(id); })) return;
  const p = state.persons.find(function (x) { return x.id === id; });
  try {
    await post('/api/persons/' + id + '/restore', {});
    await loadRosters();
    renderRoster();
    toast('已恢复「' + (p ? p.name : '') + '」');
  } catch (e) { toast(e.message, true); }
}

/* ================= 权限类别 ================= */
function renderPerms() {
  const el = $('#tab-perms');
  let h = '<div class="grid2b">';
  h += '<div class="card"><h3>权限管理</h3>' +
    '<div class="muted" style="margin-bottom:10px">权限名称可自定义、数量可自行添加；人员勾选权限、岗位指定所需权限都从这里取。</div>';
  state.meta.permissions.forEach(function (p) {
    h += '<div class="form-row"><input type="text" id="pm-' + p.id + '" value="' + esc(p.name) + '" style="min-width:150px">' +
      '<button class="btn small" onclick="renamePerm(' + p.id + ')">保存</button>' +
      '<button class="btn small danger" onclick="removePerm(' + p.id + ')">删除</button></div>';
  });
  h += '<div class="form-row" style="border-top:1px dashed var(--line);padding-top:10px">' +
    '<input type="text" id="new-perm" placeholder="新权限名称" style="min-width:150px">' +
    '<button class="btn" onclick="addPerm()">+ 添加权限</button></div></div>';

  h += '<div class="card"><h3>人员类别与默认权限</h3>' +
    '<div class="muted" style="margin-bottom:10px">录入人员时选择类别，自动带出默认勾选的权限与偏好（可再手动调整）。</div>';
  state.meta.categories.forEach(function (c) {
    h += '<div class="form-row"><input type="text" id="cat-' + c.id + '" value="' + esc(c.name) + '" style="min-width:80px">';
    state.meta.permissions.forEach(function (pm) {
      h += '<label class="ck"><input type="checkbox" data-cat="' + c.id + '" value="' + pm.id + '"' +
        ((c.perm_ids || []).includes(pm.id) ? ' checked' : '') + '>' + esc(pm.name) + '</label>';
    });
    h += '<label class="ck">偏好 <select id="catpref-' + c.id + '"><option value="">无</option>';
    state.meta.permissions.forEach(function (pm) {
      h += '<option value="' + pm.id + '"' + (c.preferred_perm_id === pm.id ? ' selected' : '') + '>' + esc(pm.name) + '</option>';
    });
    h += '</select></label><button class="btn small" onclick="saveCat(' + c.id + ')">保存</button></div>';
  });
  h += '</div></div>';
  el.innerHTML = h;
}
async function addPerm() {
  if (!requireEditable(addPerm)) return;
  const name = $('#new-perm').value.trim();
  if (!name) { toast('请输入权限名称', true); return; }
  try {
    await post('/api/permissions', { name: name });
    await loadMeta(); renderPerms(); toast('已添加');
  } catch (e) { toast(e.message, true); }
}
async function renamePerm(id) {
  if (!requireEditable(function () { renamePerm(id); })) return;
  const name = $('#pm-' + id).value.trim();
  if (!name) { toast('名称不能为空', true); return; }
  try {
    await put('/api/permissions/' + id, { name: name });
    await loadMeta(); renderPerms(); toast('已保存');
  } catch (e) { toast(e.message, true); }
}
async function removePerm(id) {
  if (!requireEditable(function () { removePerm(id); })) return;
  if (!confirm('确定删除该权限？人员与岗位上对它的关联会一并清除。')) return;
  try {
    await del('/api/permissions/' + id);
    await loadMeta(); renderPerms(); toast('已删除');
  } catch (e) { toast(e.message, true); }
}
async function saveCat(id) {
  const body = {
    name: $('#cat-' + id).value.trim(),
    perm_ids: Array.from(document.querySelectorAll('input[data-cat="' + id + '"]:checked')).map(function (cb) { return Number(cb.value); }),
    preferred_perm_id: Number($('#catpref-' + id).value) || null,
  };
  try {
    await put('/api/categories/' + id, body);
    await loadMeta(); renderPerms(); toast('已保存');
  } catch (e) { toast(e.message, true); }
}

/* ================= 设置：考勤类型 ================= */
function nextFreeKind() {
  const used = {};
  attKindList().forEach(function (k) { used[k.kind] = 1; });
  document.querySelectorAll('#kinds-body .k-kind').forEach(function (inp) { if (inp.value.trim()) used[inp.value.trim()] = 1; });
  for (const ch of 'cdefghijklmnopqrstuvwxyz') { if (!used[ch]) return ch; }
  return 'k' + Date.now();
}
function kindRowHTML(k, isNew) {
  const locked = k.kind === 'normal';
  return '<tr>' +
    '<td>' + (isNew
      ? '<input class="k-kind" value="' + esc(k.kind) + '" style="width:70px" placeholder="代码">'
      : '<span class="k-kind-txt">' + esc(k.kind) + '</span>') + '</td>' +
    '<td><input class="k-label" value="' + esc(k.label) + '" style="min-width:110px" placeholder="显示名称"></td>' +
    '<td><input type="number" step="0.1" class="k-weight" value="' + fmtNum(k.weight) + '" style="width:80px"></td>' +
    '<td>' + (locked
      ? '<span class="muted">内置（计分基准）</span>'
      : '<label class="ck"><input type="checkbox" class="k-unavail"' + (k.unavailable ? ' checked' : '') + '>不在岗</label>') + '</td>' +
    '<td>' + (locked
      ? '<span class="muted">—</span>'
      : '<button class="btn small danger" onclick="this.closest(\'tr\').remove()">删除</button>') + '</td>' +
    '</tr>';
}
const THEME_KEY = 'workday_theme';
function readStoredTheme() {
  try {
    return window.localStorage.getItem(THEME_KEY) || 'system';
  } catch (e) {
    return 'system';
  }
}
function saveStoredTheme(mode) {
  try {
    window.localStorage.setItem(THEME_KEY, mode);
    return true;
  } catch (e) {
    return false;
  }
}
function themeMode() {
  let v = state.theme;
  if (!v) v = readStoredTheme();
  return (v === 'light' || v === 'dark') ? v : 'system';
}
function resolvedTheme(mode) {
  if (mode === 'light' || mode === 'dark') return mode;
  return (window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches) ? 'dark' : 'light';
}
function themeLabel(mode) {
  return mode === 'system' ? '跟随系统' : (mode === 'dark' ? '深色' : '浅色');
}
function applyTheme() {
  const mode = themeMode();
  const theme = resolvedTheme(mode);
  state.theme = mode;
  const root = document.documentElement;
  root.setAttribute('data-theme', theme);
  root.style.colorScheme = theme;
  const btn = document.getElementById('theme-btn');
  if (btn) {
    btn.textContent = mode === 'system' ? '🖥' : (theme === 'dark' ? '🌙' : '☀️');
    btn.title = '主题：' + themeLabel(mode) + '（点击切换）';
  }
}
function setTheme(mode) {
  state.theme = mode;
  const saved = saveStoredTheme(mode);
  applyTheme();
  if (currentTab === 'settings') renderSettings();
  toast('主题：' + themeLabel(mode) + (saved ? '' : '（本机存储不可用，仅本次生效）'));
}
function cycleTheme() {
  const m = themeMode();
  setTheme(m === 'system' ? 'light' : (m === 'light' ? 'dark' : 'system'));
}
function renderSettings() {
  const el = $('#tab-settings');
  const role = currentRole();
  if (role !== 'admin') {
    el.innerHTML = '<div class="toolbar"><h3>设置</h3></div>' +
      '<div class="card"><h3>当前权限：' + roleLabel(role) + '</h3>' +
      '<div class="muted">系统设置仅管理员可修改；排班、考勤、日历等操作请到对应页面。</div>' +
      '<div class="muted" id="version-info" style="margin-top:8px"></div></div>';
    loadVersion();
    return;
  }
  const wMode = (state.meta.settings || {}).weekend_mode || 'sat_sun';
  const wDays = (state.meta.settings || {}).weekend_days || '6,7';
  const altAnchor = (state.meta.settings || {}).alt_anchor || '2026-01-05';
  const wByType = ((state.meta.settings || {}).weight_by_daytype || '1') === '1';
  const wWe = String((state.meta.settings || {}).weekend_weight || '1.5');
  const wHol = String((state.meta.settings || {}).holiday_weight || '2.0');
  const wNight = String((state.meta.settings || {}).night_weight || '1.0');
  const nStart = String((state.meta.settings || {}).night_start || '22:00');
  const nEnd = String((state.meta.settings || {}).night_end || '06:00');
  const calYear = Number(state.calYear || new Date().getFullYear());
  const calMonth = Number(state.calMonth || 0);
  let yopts2 = '';
  [calYear - 1, calYear, calYear + 1].forEach(function (y) {
    yopts2 += '<option value="' + y + '"' + (y === calYear ? ' selected' : '') + '>' + y + ' 年</option>';
  });
  let mopts2 = '<option value="0"' + (calMonth === 0 ? ' selected' : '') + '>全年</option>';
  for (let m = 1; m <= 12; m++) {
    mopts2 += '<option value="' + m + '"' + (calMonth === m ? ' selected' : '') + '>' + m + ' 月</option>';
  }

  const multi = ((state.meta.settings || {}).multi_shift || '0') === '1';
  const coverMulti = ((state.meta.settings || {}).cover_multi_shift || '0') === '1';
  const avoidRepeat = ((state.meta.settings || {}).avoid_repeat_slot || '1') === '1';
  const lockPast = ((state.meta.settings || {}).lock_past || '1') === '1';
  const coverWin = String((state.meta.settings || {}).cover_window || '2');
  const limRest = String((state.meta.settings || {}).min_rest_hours || '0');
  const limConsec = String((state.meta.settings || {}).max_consecutive_days || '0');
  const limShifts = String((state.meta.settings || {}).max_month_shifts || '0');
  const limHours = String((state.meta.settings || {}).max_month_hours || '0');
  let wopts = '';
  [1, 2, 3, 6, 12].forEach(function (n) {
    wopts += '<option value="' + n + '"' + (coverWin === String(n) ? ' selected' : '') + '>近 ' + n + ' 个月</option>';
  });
  wopts += '<option value="0"' + (coverWin === '0' ? ' selected' : '') + '>按自然年（旧行为）</option>';
  let h = '<div class="toolbar"><h3>设置</h3>' +
    '<span class="muted">常用设置已精简；口令、通知、备份、自检等在「全部设置」</span>' +
    '<span class="spacer"></span>' +
    '<button class="btn small' + (!state.settingsAdvanced ? ' seg-on' : '') + '" onclick="state.settingsAdvanced=false;renderSettings()">常用</button>' +
    '<button class="btn small' + (state.settingsAdvanced ? ' seg-on' : '') + '" onclick="state.settingsAdvanced=true;renderSettings()">全部设置</button></div>';
  h += '<div class="card"><h3>外观</h3><div class="seg-row">' +
    [['system', '跟随系统'], ['light', '浅色'], ['dark', '深色']].map(function (x) {
      return '<button class="btn small' + (themeMode() === x[0] ? ' seg-on' : '') +
        '" onclick="setTheme(\'' + x[0] + '\')">' + x[1] + '</button>';
    }).join('') +
    '</div>' +
    '<div class="muted" style="margin-top:8px">「跟随系统」随操作系统的深色/浅色设置自动切换；选「浅色」或「深色」后固定不变。偏好保存在本机浏览器，顶栏右上角的按钮可快速循环切换。</div></div>';
  h += '<div class="card"><h3>排班规则</h3>' +
    '<label class="ck"><input type="checkbox" id="multi-shift"' + (multi ? ' checked' : '') +
    ' onchange="toggleMultiShift(this.checked)"> 允许每人每天上多个不重叠班次</label>' +
    '<div class="muted" style="margin-top:6px">开启（默认）：同一人当天可在不同排班表兼班（时间不重叠）；<b>时间重叠仍拦截</b>，同一排班表内仍为「一人一岗」。关闭＝每人每天最多一班，跨排班表也拦截。</div>' +
    '<label class="ck" style="margin-top:10px"><input type="checkbox" id="avoid-repeat"' + (avoidRepeat ? ' checked' : '') +
    ' onchange="toggleAvoidRepeat(this.checked)"> 同任务不连续两天排同一班次</label>' +
    '<div class="muted" style="margin-top:6px">开启（默认）：自动排班与手工指派都会拦「昨天上过同一时段的人今天再上同一时段」。关闭后允许连着上同一班次。</div>' +
    '<label class="ck" style="margin-top:10px"><input type="checkbox" id="cover-multi-shift"' + (coverMulti ? ' checked' : '') +
    ' onchange="toggleCoverMultiShift(this.checked)"> 顶班允许一人一天多班</label>' +
    '<div class="muted" style="margin-top:6px">仅影响<b>顶班</b>：开启后顶班人无需让出自己当天的班，可同时保留原班并接手被顶班次（<b>时间不重叠</b>，重叠仍拦截）。<b>不影响自动排班算法</b>（仍以均匀分配为主）。</div>' +
    '<label class="ck" style="margin-top:10px"><input type="checkbox" id="lock-past"' + (lockPast ? ' checked' : '') +
    ' onchange="toggleLockPast(this.checked)"> 锁定历史排班（早于今天的排班不允许修改）</label>' +
    '<div class="muted" style="margin-top:6px">开启（默认）：早于今天的日期在排班表中<b>置灰</b>，手工指派、顶班/撤销顶班、自动排班都不能改动历史；生成当月时只重排<b>今天及以后</b>。关闭后历史可自由修改。</div>' +
    '<div style="margin-top:12px"><label>顶班参考窗口</label> ' +
    '<select id="cover-window" onchange="setCoverWindow(this.value)">' + wopts + '</select> ' +
    '<span class="muted">顶班建议按窗口内的工作量排序（越少越优先）</span></div>' +
    '<div class="muted" style="margin-top:6px">默认「近 2 个月」：只看最近两个月的排班与考勤，更贴近当前负担；选「按自然年」则与旧行为一致。</div>' +
    '<div style="margin-top:12px"><label>排班约束</label> ' +
    '最小休息 <input type="number" id="lim-rest" min="0" max="24" value="' + esc(limRest) + '" style="width:70px" onchange="saveLimit(\'min_rest_hours\',this.value)"> 小时 ' +
    '最大连续 <input type="number" id="lim-consec" min="0" max="60" value="' + esc(limConsec) + '" style="width:70px" onchange="saveLimit(\'max_consecutive_days\',this.value)"> 天 ' +
    '月班次上限 <input type="number" id="lim-shifts" min="0" max="1000" value="' + esc(limShifts) + '" style="width:80px" onchange="saveLimit(\'max_month_shifts\',this.value)"> 班 ' +
    '月工时上限 <input type="number" id="lim-hours" min="0" max="1000" value="' + esc(limHours) + '" style="width:80px" onchange="saveLimit(\'max_month_hours\',this.value)"> 小时</div>' +
    '<div class="muted" style="margin-top:6px">0 = 不限制；约束同时作用于自动排班与手工指派/顶班。</div></div>';
  const showDis = ((state.meta.settings || {}).show_disabled || '0') === '1';
  h += '<div class="card"><h3>人员显示</h3>' +
    '<label class="ck"><input type="checkbox" id="show-disabled"' + (showDis ? ' checked' : '') +
    ' onchange="toggleShowDisabledSetting(this.checked)"> 在人员列表中显示「已停用」人员</label>' +
    '<div class="muted" style="margin-top:6px">停用（软删除）不会删除历史排班与考勤记录，可在人员页随时恢复。</div></div>';
  const groups = {};
  (state.scenarios || []).forEach(function (x) { (groups[x.group] = groups[x.group] || []).push(x); });
  let sg = '';
  ['行政', '倒班值守', '特殊', '自定义'].forEach(function (g) {
    if (!groups[g]) return;
    sg += '<div class="scenario-group"><div class="scenario-group-title">' + esc(g) + '</div><div class="scenario-grid">' +
      groups[g].map(function (x) {
        const card = '<button class="scenario-card" onclick="applyScenario(\'' + x.key + '\')">' +
          '<b>' + esc(x.label) + '</b><span class="muted">' + esc(x.desc) + '</span>' +
          '<span class="scenario-meta">周末×' + fmtNum(x.weekend_weight) + ' · 节假日×' + fmtNum(x.holiday_weight) + ' · 夜班×' + fmtNum(x.night_weight) +
          (x.rotation_mode && x.rotation_mode !== 'none' ? ' · ' + ({ cycle: '上X休Y', fixed_shift: '固定班别', shift_cycle: '班次轮换' }[x.rotation_mode] || x.rotation_mode) : '') +
          (x.boost ? ' · 加强岗' : '') + '</span></button>';
        return x.custom
          ? '<div class="scenario-item">' + card + '<button class="btn small danger" onclick="deleteScenario(' + x.id + ')">删除</button></div>'
          : card;
      }).join('') + '</div></div>';
  });
  h += '<div class="card"><h3>排班场景（一键应用）</h3>' +
    '<div class="muted">按公司实际情况选一个，自动配置周末规则、计分系数，并把<b>所有排班表</b>设为对应的停排策略（之后仍可逐个调整）。</div>' +
    '<div style="margin-top:8px"><button class="btn" onclick="saveCurrentScenario()">保存为我的场景（模板）</button> ' +
    '<button class="btn" onclick="revertScenario()">撤销上次场景应用</button> <span id="sc-last" class="muted"></span></div>' +
    (sg || '<div class="muted" style="margin-top:8px">场景加载中…</div>') + '</div>';
  const tokSet = ((state.meta.settings || {}).admin_token_set || '0') === '1';
  if (state.settingsAdvanced) {
  h += '<div class="card"><h3>访问口令</h3>' +
    '<div class="muted" style="margin-bottom:10px">设置口令后，页面默认进入<b>只读模式</b>：任何人都能查看，修改需点顶部「管理员登录」。不设置＝不需要登录、可直接修改。口令只保存在本机数据库，页面接口不会回显。</div>' +
    '<div class="row-inline"><input type="password" id="admin-token" placeholder="' + (tokSet ? '已设置，输入新口令可修改' : '未设置') + '" style="width:260px" autocomplete="new-password">' +
    '<button class="btn primary" onclick="saveAdminTokenFromUI()">' + (tokSet ? '修改口令' : '设置口令') + '</button>' +
    (tokSet ? '<button class="btn" onclick="clearAdminToken()">清除口令</button>' : '') +
    '</div>' +
    '<div class="muted" style="margin-top:8px">当前状态：' + (tokSet ? '<b style="color:var(--ok,#2e7d32)">已启用</b>' : '未启用') + '　·　导出 Excel / 下载备份为只读下载，不受口令限制。</div></div>';
  h += '<div class="card"><h3>用户管理</h3>' +
    '<div class="muted">管理员可创建账号：<b>排班员</b>可排班/考勤/日历；<b>只读</b>仅查看。</div>' +
    '<div class="row-inline" style="margin-top:10px"><label>按名单授权</label>' +
    '<input type="checkbox" id="scope-enabled" ' + ((((state.meta.settings || {}).roster_scope_enabled || '0') === '1') ? 'checked' : '') + ' onchange="saveScopeEnabled(this.checked)">' +
    '<span class="muted">开启后，非管理员只能看到分配给自己的名单（在用户行点「名单」配置）</span></div>' +
    '<div class="row-inline" style="margin-top:10px">' +
    '<input id="nu-name" placeholder="用户名" style="width:130px">' +
    '<input id="nu-pass" type="password" placeholder="密码≥6位" style="width:150px">' +
    '<select id="nu-role"><option value="scheduler">排班员</option><option value="admin">管理员</option><option value="viewer">只读</option></select>' +
    '<button class="btn primary" onclick="addUser()">新增用户</button></div>' +
    '<div id="user-list" style="margin-top:10px"><span class="muted">加载中…</span></div></div>';
  const hookUrl = (state.meta.settings || {}).webhook_url || '';
  const autoBk = ((state.meta.settings || {}).auto_backup || '1') === '1';
  const keepN = String((state.meta.settings || {}).backup_keep || '14');
  const auditKeep = String((state.meta.settings || {}).audit_keep || '5000');
  h += '<div class="card"><h3>Webhook 通知</h3>' +
    '<div class="muted">支持<b>企业微信 / 钉钉 / 飞书群机器人</b>地址（自动适配消息格式），也支持自定义 HTTP 接口。每次成功的写操作会推送一条通知；保存后请点「发送测试」验证。8 秒超时，失败只记服务端日志，不影响页面操作。</div>' +
    '<div class="row-inline" style="margin-top:10px"><input id="webhook-url" placeholder="https://example.com/hook" value="' + esc(hookUrl) + '" style="width:360px">' +
    '<button class="btn primary" onclick="saveWebhookUrl()">保存</button>' +
    '<button class="btn" onclick="testWebhook()">发送测试</button></div>' +
    '<div class="muted" style="margin-top:8px">变更会在 4 秒内合并成一条通知，避免刷屏；最近推送结果如下。</div>' +
    '<div id="hook-logs" style="margin-top:10px"><span class="muted">加载中…</span></div></div>';
  h += '<div class="card"><h3>数据备份</h3>' +
    '<div class="muted">备份为 SQLite 单文件一致性快照（`VACUUM INTO`），停止服务后可直接替换 <code>data.db</code> 还原。</div>' +
    '<div style="margin-top:10px"><button class="btn" onclick="downloadCurrentBackup()">下载当前快照</button>' +
    ' <button class="btn primary" onclick="backupNow()">立即备份</button>' +
    ' <span class="muted">文件保存在数据库同级的 <code>backups/</code> 目录</span></div>' +
    '<div style="margin-top:10px"><button class="btn" onclick="dl(\'/api/export/full\',\'workday-export.json\')">导出全部数据（JSON）</button>' +
    ' <span class="muted">用于归档或迁移；还原请用下方备份列表的「还原」</span></div>' +
    '<div class="row-inline" style="margin-top:10px"><label>异地备份目录</label>' +
    '<input id="backup-mirror" placeholder="/mnt/nas/workday-backup（留空=关闭）" value="' + esc(String((state.meta.settings || {}).backup_mirror_dir || '')) + '" style="width:320px">' +
    '<button class="btn" onclick="saveBackupMirror()">保存</button>' +
    '<button class="btn" onclick="verifyBackups()">校验备份</button></div>' +
    '<div class="muted" style="margin-top:6px">每次备份会同时复制到该目录（建议挂载 NAS）；「校验备份」会逐一打开本地与异地备份做完整性检查。</div>' +
    '<div class="row-inline" style="margin-top:12px">' +
    '<label class="ck"><input type="checkbox" id="auto-backup"' + (autoBk ? ' checked' : '') + ' onchange="toggleAutoBackup(this.checked)"> 自动备份（每日一份）</label>' +
    '<label style="margin-left:18px">保留份数</label> <input type="number" id="backup-keep" min="1" max="365" value="' + esc(keepN) + '" style="width:90px" onchange="setBackupKeep(this.value)">' +
    '</div><div id="backup-list" style="margin-top:12px"><span class="muted">加载中…</span></div></div>';
  h += '<div class="card"><h3>操作记录与撤销</h3>' +
    '<div class="muted">自动记录排班调整、顶班、考勤、人员变更等的行级差异，可逐步回滚。撤销只影响该次操作改动的行，不影响之后的其它操作。</div>' +
    '<div style="margin-top:10px"><button class="btn" onclick="undoLast()">撤销最近一次</button>' +
    '<label style="margin-left:18px">日志保留</label> <input type="number" id="audit-keep" min="10" max="100000" value="' + esc(auditKeep) + '" style="width:110px" onchange="setAuditKeep(this.value)"> 条' +
    '<span class="muted" style="margin-left:8px">超出自动清理最旧的记录</span></div>' +
    '<div id="audit-list" style="margin-top:12px"><span class="muted">加载中…</span></div></div>';
  h += '<div class="card"><h3>数据自检</h3>' +
    '<div class="muted">检查孤立引用、同日冲突、时段重叠、重复底班、悬空顶班、失效权限与考勤类型等。</div>' +
    '<div style="margin-top:8px"><button class="btn" onclick="runSelfcheck()">开始自检</button> ' +
    '<button class="btn" onclick="repairCovers()">一键修复悬空顶班</button></div></div>' +
    '<div id="selfcheck-result"></div>';
  h += '<div class="toolbar"><h3>考勤类型设置</h3>' +
    '<span class="muted">修改名称与分数后保存即生效（无需重启）。「不在岗」类型当天不参与排班。</span>' +
    '<span class="spacer"></span>' +
    '<button class="btn" onclick="addKindRow()">+ 新增类型</button>' +
    '<button class="btn primary" onclick="saveAttKinds()">保存</button></div>';
  h += '<div class="card"><table class="list"><thead><tr>' +
    '<th>代码</th><th>名称</th><th>分数</th><th>是否不在岗</th><th>操作</th>' +
    '</tr></thead><tbody id="kinds-body">';
  attKindList().forEach(function (k) { h += kindRowHTML(k, false); });
  h += '</tbody></table>' +
    '<div class="muted" style="margin-top:10px">分数用于统计加权（正常×1）。「缺勤」通常为 0 分；「事假/病假」按实际折算。</div></div>';
  if (state.meta.db_path) {
    h += '<div class="card"><h3>数据文件</h3><div class="muted">所有配置与排班都保存在：<code>' + esc(state.meta.db_path) + '</code></div>' +
      '<div class="muted" style="margin-top:6px">若重启后配置丢失，通常是启动的「程序位置」变了 → 读到了另一个 data.db。请固定从同一处启动，并定期备份该文件。</div>' +
      '<div class="muted" id="version-info" style="margin-top:6px"></div></div>';
  }
  }
  el.innerHTML = h;
  loadBackupList();
  loadAuditList();
  loadVersion();
  loadHookLogs();
  loadScenarioHistory();
  loadUsers();
}
async function loadVersion() {
  const box = $('#version-info');
  if (!box) return;
  try {
    const v = await get('/api/version');
    box.textContent = '版本 ' + v.version + ' · 时区 ' + v.tz + ' · 进程 ' + v.pid;
  } catch (e) { /* ignore */ }
}
async function setAuditKeep(v) {
  const n = parseInt(v, 10);
  if (!(n >= 10 && n <= 100000)) { toast('日志保留条数需在 10~100000', true); renderSettings(); return; }
  try { await put('/api/settings', { audit_keep: String(n) }); state.meta.settings.audit_keep = String(n); toast('已保存'); }
  catch (e) { toast(e.message, true); }
}

function saveCurrentScenario() {
  if (!requireEditable(saveCurrentScenario)) return;
  const st = state.meta.settings || {};
  const opts = [
    ['keep', '保持各排班表现状（推荐）'],
    ['all_days', '每天都要排班（全年无休）'],
    ['workdays', '只排工作日（周末和节假日休息）'],
    ['off_holiday', '只跳过法定节假日（周末照排）'],
  ].map(function (x) {
    return '<option value="' + x[0] + '"' + (x[0] === 'keep' ? ' selected' : '') + '>' + x[1] + '</option>';
  }).join('');
  openModal('保存为我的场景',
    '<div class="muted">把当前的「周末规则 + 计分系数」存成一个模板，以后在场景库里一键套用。</div>' +
    '<div class="form-row" style="margin-top:12px"><label style="min-width:110px">模板名称</label>' +
    '<input id="sc-name" placeholder="如：我们公司的值守规则" style="min-width:260px"></div>' +
    '<div class="form-row"><label style="min-width:110px">套用时排班表</label>' +
    '<select id="sc-staffing">' + opts + '</select></div>' +
    '<div class="muted" style="margin-top:4px">选「保持现状」时只调整周末规则和系数，不会改动各排班表已设的排班方式。</div>' +
    '<div class="muted" style="margin-top:10px">保存的系数：周末 ×' + fmtNum(Number(st.weekend_weight || 1.5)) +
    '　节假日 ×' + fmtNum(Number(st.holiday_weight || 2)) +
    '　夜班 ×' + fmtNum(Number(st.night_weight || 1)) + '</div>' +
    '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="doSaveScenario()">保存</button></div>');
}
async function doSaveScenario() {
  const name = (($('#sc-name') || {}).value || '').trim();
  if (!name) { toast('请输入场景名称', true); return; }
  const st = state.meta.settings || {};
  const staffing = ($('#sc-staffing') || {}).value || 'keep';
  try {
    await post('/api/scenarios', {
      name: name,
      config: {
        weekend_mode: st.weekend_mode || 'sat_sun',
        weekend_days: st.weekend_days || '6,7',
        weekend_weight: Number(st.weekend_weight || 1.5),
        holiday_weight: Number(st.holiday_weight || 2),
        night_weight: Number(st.night_weight || 1),
        staffing_mode: staffing,
      },
    });
    await loadScenarios();
    closeModal();
    renderSettings();
    toast('已保存自定义场景');
  } catch (e) { toast(e.message, true); }
}
async function deleteScenario(id) {
  if (!confirm('删除这个自定义场景？')) return;
  try {
    await del('/api/scenarios/' + id);
    await loadScenarios();
    renderSettings();
    toast('已删除');
  } catch (e) { toast(e.message, true); }
}

async function applyScenario(key) {
  if (!requireEditable(function () { applyScenario(key); })) return;
  const def = (state.scenarios || []).find(function (x) { return x.key === key; });
  if (!def) return;
  let tasks = [];
  try { tasks = await get('/api/tasks'); } catch (e) { tasks = []; }
  const modeLabel = {
    all_days: '全年无休（每天排班）',
    workdays: '仅工作日（跳过周末 + 节假日）',
    off_holiday: '跳过节假日（周末照排）',
    custom: '自定义停排',
    keep: '保持各排班表现状',
  }[def.staffing_mode] || def.staffing_mode;
  const wmLabel = { sat_sun: '周六日', alt: '大小周', none: '无周末' }[def.weekend_mode] || def.weekend_mode;
  const rotLabel = {
    none: '不轮转', cycle: '上X休Y', fixed_shift: '固定班别', shift_cycle: '班次轮换/四班三运转'
  }[def.rotation_mode] || '—';
  let msg = '场景：' + def.label + '\n\n' +
    '周末规则：' + wmLabel + (def.weekend_days ? '（' + def.weekend_days + '）' : '') + '\n' +
    '计分系数：周末×' + fmtNum(def.weekend_weight) + '、节假日×' + fmtNum(def.holiday_weight) + '、夜班×' + fmtNum(def.night_weight) + '\n' +
    '轮转：' + rotLabel + (def.rotation_mode === 'shift_cycle'
      ? '（每班 ' + def.rotation_work + ' 天 × ' + def.rotation_groups + ' 组，全轮休 ' + def.rotation_rest + ' 天）' : '') + '\n' +
    '停排策略：' + modeLabel + '（共 ' + tasks.length + ' 个）' +
    (def.boost ? '\n加强岗：自动为每个时段添加「' + (def.boost === 'weekend' ? '仅周末' : '仅节假日') + '」岗位' : '');
  const risky = tasks.filter(function (t) { return Number(t.hours_per_day || 0) >= 20 && def.staffing_mode !== 'all_days'; });
  if (risky.length) {
    msg += '\n\n⚠ 风险：以下 24 小时值守排班表停排后会出现空岗：\n' +
      risky.map(function (t) { return '· ' + t.name + '（每天 ' + fmtNum(t.hours_per_day) + ' 小时）'; }).join('\n');
  }
  if (!confirm(msg + '\n\n确定应用吗？')) return;
  try {
    const r = await post('/api/scenario', { scenario: key });
    await Promise.all([loadMeta(), loadTasks()]);
    toast('已应用：' + r.label + '（' + r.tasks + ' 个排班表）');
    renderSettings();
  } catch (e) { toast(e.message, true); }
}
function calRefresh() {
  if (currentTab === 'calendar') renderCalendarTab();
  else renderSettings();
}
function calShift(n) {
  let y = Number(state.calYear || new Date().getFullYear());
  let m = Number(state.calMonth || (new Date().getMonth() + 1)) + n;
  if (m < 1) { m = 12; y -= 1; }
  if (m > 12) { m = 1; y += 1; }
  state.calYear = y; state.calMonth = m;
  renderCalendarTab();
}
function calGoToday() {
  const d = new Date();
  state.calYear = d.getFullYear();
  state.calMonth = d.getMonth() + 1;
  renderCalendarTab();
}
function calendarRulesHTML() {
  const st = state.meta.settings || {};
  const wMode = st.weekend_mode || 'sat_sun';
  const wDays = st.weekend_days || '6,7';
  const altAnchor = st.alt_anchor || '2026-01-05';
  const wByType = (st.weight_by_daytype || '1') === '1';
  const wWe = String(st.weekend_weight || '1.5');
  const wHol = String(st.holiday_weight || '2.0');
  const wNight = String(st.night_weight || '1.0');
  const nStart = String(st.night_start || '22:00');
  const nEnd = String(st.night_end || '06:00');
  return '<div class="row-inline"><label>周末规则</label> ' +
    '<select id="weekend-mode" onchange="saveCalSetting(\'weekend_mode\',this.value)">' +
    '<option value="sat_sun"' + (wMode === 'sat_sun' ? ' selected' : '') + '>固定周六日</option>' +
    '<option value="alt"' + (wMode === 'alt' ? ' selected' : '') + '>大小周</option>' +
    '<option value="none"' + (wMode === 'none' ? ' selected' : '') + '>无周末（天天上班）</option></select>' +
    (wMode === 'sat_sun' ? '<span style="margin-left:14px">周末是周</span><input id="weekend-days" value="' + esc(wDays) + '" style="width:72px" onchange="saveCalSetting(\'weekend_days\',this.value)" title="1=周一 … 7=周日，逗号分隔">' : '') +
    (wMode === 'alt' ? '<span style="margin-left:14px">小周锚点(周一)</span><input type="date" id="alt-anchor" value="' + esc(altAnchor) + '" onchange="saveCalSetting(\'alt_anchor\',this.value)">' : '') +
    '</div>' +
    '<div class="row-inline" style="margin-top:10px">' +
    '<label class="ck"><input type="checkbox" id="weight-by-daytype"' + (wByType ? ' checked' : '') + ' onchange="saveCalSetting(\'weight_by_daytype\',this.checked?\'1\':\'0\')"> 节假日值班加权</label>' +
    '<span style="margin-left:14px">周末系数</span><input id="weekend-weight" value="' + esc(wWe) + '" style="width:64px" onchange="saveCalSetting(\'weekend_weight\',this.value)">' +
    '<span style="margin-left:10px">节假日系数</span><input id="holiday-weight" value="' + esc(wHol) + '" style="width:64px" onchange="saveCalSetting(\'holiday_weight\',this.value)">' +
    '<span style="margin-left:12px">夜班系数</span><input id="night-weight" value="' + esc(wNight) + '" style="width:64px" onchange="saveCalSetting(\'night_weight\',this.value)">' +
    '<span style="margin-left:10px">夜班时段</span><input id="night-start" value="' + esc(nStart) + '" style="width:62px" onchange="saveCalSetting(\'night_start\',this.value)">' +
    '<span>–</span><input id="night-end" value="' + esc(nEnd) + '" style="width:62px" onchange="saveCalSetting(\'night_end\',this.value)">' +
    '</div>';
}
async function renderCalendarTab() {
  const el = $('#tab-calendar');
  if (!el) return;
  const now = new Date();
  let y = Number(state.calYear || now.getFullYear());
  let m = Number(state.calMonth || (now.getMonth() + 1));
  if (!(m >= 1 && m <= 12)) m = now.getMonth() + 1;
  state.calYear = y; state.calMonth = m;
  el.innerHTML = '<div class="toolbar">' +
    '<button class="btn" onclick="calShift(-1)">‹ 上月</button>' +
    '<h3>' + y + ' 年 ' + m + ' 月</h3>' +
    '<button class="btn" onclick="calShift(1)">下月 ›</button>' +
    '<span class="spacer"></span>' +
    '<button class="btn" onclick="calGoToday()">今天</button>' +
    '<button class="btn primary" onclick="calFetch(true)">在线更新本月</button>' +
    '<button class="btn" onclick="calFetch(false)">预览</button>' +
    '<button class="btn" onclick="calExport()">导出 CSV</button>' +
    '<button class="btn" onclick="calReset()">恢复本月</button></div>' +
    '<details open class="card rules-panel"><summary><b>公司日历规则</b> <span class="muted">周末规则 / 计分系数 / 夜班时段</span></summary>' +
    '<div class="rules-body">' + calendarRulesHTML() + '</div></details>' +
    '<div id="cal-grid-box" class="card"><div class="muted">加载中…</div></div>' +
    '<div class="muted" style="margin-top:8px">点击任意日期可修改类型/名称；节假日与调休上班会参与统计、加权和停排判断。公司自定义日期优先于在线/内置数据。</div>';
  try {
    const d = await get('/api/calendar?year=' + y + '&month=' + m);
    state.calData = d;
    paintCalendarGrid(d);
  } catch (e) {
    const box = $('#cal-grid-box');
    if (box) box.innerHTML = '<div class="error-text">' + esc(e.message) + '</div>';
  }
}
function paintCalendarGrid(d) {
  const box = $('#cal-grid-box');
  if (!box) return;
  const wd = ['一', '二', '三', '四', '五', '六', '日'];
  const td = today();
  const items = d.items || [];
  let lead = 0;
  if (items.length) {
    const f = new Date(items[0].date + 'T00:00:00');
    lead = (f.getDay() + 6) % 7;
  }
  const counts = { workday: 0, weekend: 0, holiday: 0, makeup: 0 };
  items.forEach(function (x) { counts[x.kind] = (counts[x.kind] || 0) + 1; });
  let h = '<div class="cal-edit-grid">' + wd.map(function (x) { return '<div class="cal-edit-hd">周' + x + '</div>'; }).join('');
  for (let i = 0; i < lead; i++) h += '<div class="cal-edit-cell blank"></div>';
  items.forEach(function (it) {
    const dt = new Date(it.date + 'T00:00:00');
    const wi = (dt.getDay() + 6) % 7;
    const cls = 'cal-edit-cell ' + it.kind + (it.date === td ? ' today' : '');
    h += '<div class="' + cls + '" data-date="' + it.date + '" data-kind="' + it.kind + '" onclick="openDayEditor(\'' + it.date + '\')">' +
      '<div class="ce-top"><b>' + dt.getDate() + '</b><span class="ce-wd">周' + wd[wi] + '</span>' +
      (it.name ? '<span class="ce-tag">' + esc(it.name) + '</span>' : '') + '</div>' +
      '<div class="ce-kind">' + esc(it.kind_label || '') + (it.source === 'custom' ? ' · 自定义' : '') + '</div></div>';
  });
  h += '</div>';
  h += '<div class="muted" style="margin-top:10px">本月：工作日 ' + counts.workday + ' · 周末 ' + counts.weekend +
    ' · 节假日 ' + counts.holiday + ' · 调休上班 ' + counts.makeup + '　（红色=节假日，蓝色=调休上班）</div>';
  box.innerHTML = h;
}
const DAY_KINDS = [['workday', '工作日'], ['weekend', '周末'], ['holiday', '节假日'], ['makeup', '调休上班']];
function openDayEditor(date) {
  if (!requireEditable(function () { openDayEditor(date); })) return;
  const it = ((state.calData || {}).items || []).find(function (x) { return x.date === date; }) ||
    { date: date, kind: 'workday', name: '', source: 'rule' };
  const opts = DAY_KINDS.map(function (k) {
    return '<option value="' + k[0] + '"' + (it.kind === k[0] ? ' selected' : '') + '>' + k[1] + '</option>';
  }).join('');
  openModal('编辑日期 ' + date,
    '<div class="form-row"><label style="min-width:80px">类型</label><select id="day-kind">' + opts + '</select>' +
    (it.source === 'rule' ? '<span class="muted">当前按周末规则推算</span>' : '<span class="muted">来源：' + (it.source === 'custom' ? '公司自定义' : '法定/预设') + '</span>') + '</div>' +
    '<div class="form-row"><label style="min-width:80px">名称</label><input id="day-name" value="' + esc(it.name || '') + '" placeholder="如 国庆节 / 公司年会" style="min-width:260px"></div>' +
    '<div class="form-row"><label style="min-width:80px">批量到</label><input type="date" id="day-end" min="' + date + '">' +
    '<span class="muted">留空=只改当天；填写=从该日批量设置到结束日</span></div>' +
    '<div class="m-foot"><button class="btn danger" onclick="dayReset(\'' + date + '\')">恢复默认</button>' +
    '<span class="spacer"></span><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="saveDayEditor(\'' + date + '\')">保存</button></div>');
}
async function saveDayEditor(date) {
  const kind = ($('#day-kind') || {}).value || 'workday';
  const name = (($('#day-name') || {}).value || '').trim();
  const end = (($('#day-end') || {}).value || '').trim();
  try {
    if (end && end > date) {
      const r = await post('/api/calendar/batch', { start: date, end: end, kind: kind, name: name });
      toast('已批量设置 ' + r.days + ' 天');
    } else {
      await put('/api/calendar/' + encodeURIComponent(date), { kind: kind, name: name });
      toast('已保存 ' + date);
    }
    closeModal();
    renderCalendarTab();
  } catch (e) { toast(e.message, true); }
}
async function dayReset(date) {
  try {
    await del('/api/calendar/' + encodeURIComponent(date));
    closeModal();
    toast('已恢复默认：' + date);
    renderCalendarTab();
  } catch (e) { toast(e.message, true); }
}

function calParams() {
  const y = Number(state.calYear || new Date().getFullYear());
  const m = Number(state.calMonth || 0);
  return { year: y, month: m };
}
async function loadCalendar() {
  const box = $('#cal-list');
  if (!box) return;
  const p = calParams();
  try {
    const d = await get('/api/calendar?year=' + p.year + (p.month ? '&month=' + p.month : ''));
    const items = (d.items || []).filter(function (x) { return x.source !== 'rule'; });
    const hol = items.filter(function (x) { return x.kind === 'holiday'; }).length;
    const mk = items.filter(function (x) { return x.kind === 'makeup'; }).length;
    if (!items.length) {
      box.innerHTML = '<span class="muted">所选范围内没有节假日/调休设置（全部按周末规则推算）</span>';
      return;
    }
    box.innerHTML = '<div class="muted" style="margin-bottom:6px">节假日 ' + hol + ' 天 · 调休上班 ' + mk + ' 天</div>' +
      '<table class="mini"><thead><tr><th>日期</th><th>类型</th><th>名称</th><th>来源</th><th>操作</th></tr></thead><tbody>' +
      items.map(function (x) {
        return '<tr><td>' + esc(x.date) + '</td><td>' + esc(x.kind_label) + '</td><td>' + esc(x.name) + '</td>' +
          '<td>' + (x.source === 'custom' ? '公司自定义' : '法定/预设') + '</td>' +
          '<td><a class="link" href="javascript:void 0" onclick="calDelete(&#39;' + esc(x.date) + '&#39;)">恢复默认</a></td></tr>';
      }).join('') + '</tbody></table>';
  } catch (e) {
    box.innerHTML = '<span class="muted">读取失败：' + esc(e.message) + '</span>';
  }
}
async function saveLimit(key, val) {
  if (!requireAdmin(function () { saveLimit(key, val); })) return;
  const n = parseInt(val, 10);
  if (!(n >= 0)) { toast('请输入非负整数', true); renderSettings(); return; }
  try {
    const body = {};
    body[key] = String(n);
    await put('/api/settings', body);
    state.meta.settings[key] = String(n);
    toast('已保存');
    renderSettings();
  } catch (e) { toast(e.message, true); }
}

async function saveCalSetting(key, val) {
  if (!requireAdmin(function () { saveCalSetting(key, val); })) return;
  try {
    const body = {}; body[key] = String(val);
    await put('/api/settings', body);
    state.meta.settings[key] = String(val);
    toast('已保存');
    calRefresh();
  } catch (e) { toast(e.message, true); }
}
async function calFetch(save) {
  const p = calParams();
  const body = { year: p.year, save: !!save };
  if (p.month) body.month = p.month;
  try {
    const r = await post('/api/calendar/fetch', body);
    if (!save) {
      const items = r.items || [];
      openModal('节假日预览（' + (r.source === 'network' ? '在线' : '内置') + '）',
        '<div class="muted">' + esc(String(p.year)) + ' 年' + (p.month ? ' ' + p.month + ' 月' : '全年') +
        '：共 ' + items.length + ' 天</div>' +
        '<div style="margin-top:8px;max-height:360px;overflow:auto">' +
        items.map(function (x) {
          return '<div>' + esc(x.date) + ' · ' + esc(x.kind === 'holiday' ? '放假' : '调休上班') + (x.name ? ' · ' + esc(x.name) : '') + '</div>';
        }).join('') + '</div>' +
        (r.warning ? '<div class="warn-box" style="margin-top:8px">' + esc(r.warning) + '</div>' : ''),
        { wide: true });
    } else {
      toast((r.source === 'network' ? '已在线更新：' : '已用内置数据更新：') + '应用 ' + r.applied + ' 天' +
        (r.skipped ? '，跳过自定义 ' + r.skipped + ' 天' : ''));
      calRefresh();
    }
  } catch (e) { toast(e.message, true); }
}
async function calApply() {
  const start = (($('#cal-start') || {}).value || '').trim();
  const end = (($('#cal-end') || {}).value || '').trim() || start;
  const kind = ($('#cal-kind') || {}).value || 'holiday';
  const name = (($('#cal-name') || {}).value || '').trim();
  if (!start) { toast('请选择日期', true); return; }
  try {
    if (start === end) {
      await put('/api/calendar/' + encodeURIComponent(start), { kind: kind, name: name });
      toast('已设置 ' + start);
    } else {
      const r = await post('/api/calendar/batch', { start: start, end: end, kind: kind, name: name });
      toast('已设置 ' + r.days + ' 天');
    }
    // 自动切到所设置日期的年月，便于确认
    state.calYear = Number(start.slice(0, 4));
    state.calMonth = Number(start.slice(5, 7));
    calRefresh();
  } catch (e) { toast(e.message, true); }
}
async function calDelete(date) {
  try { await del('/api/calendar/' + encodeURIComponent(date)); toast('已恢复默认：' + date); calRefresh(); }
  catch (e) { toast(e.message, true); }
}
async function calReset() {
  const p = calParams();
  if (!confirm('恢复默认会删除所选范围内的法定/预设节假日（公司自定义保留），确定吗？')) return;
  try {
    const body = { year: p.year }; if (p.month) body.month = p.month;
    const r = await post('/api/calendar/reset', body);
    toast('已删除 ' + r.removed + ' 条预设');
    calRefresh();
  } catch (e) { toast(e.message, true); }
}
function calExport() {
  const p = calParams();
  dl('/api/calendar/export?year=' + p.year + (p.month ? '&month=' + p.month : ''), 'calendar-' + p.year + '.csv');
}

async function loadAuditList() {
  const box = $('#audit-list');
  if (!box) return;
  try {
    const items = await get('/api/audit?limit=10');
    if (!items.length) { box.innerHTML = '<span class="muted">暂无操作记录</span>'; return; }
    box.innerHTML = '<table class="mini"><thead><tr><th>时间</th><th>操作人</th><th>操作</th><th>详情</th><th>变更</th><th>撤销</th></tr></thead><tbody>' +
      items.map(function (it) {
        const cnt = [];
        if (it.inserted) cnt.push('+' + it.inserted);
        if (it.deleted) cnt.push('-' + it.deleted);
        if (it.updated) cnt.push('~' + it.updated);
        return '<tr' + (it.undone ? ' style="opacity:.5"' : '') + '><td>' + esc(it.ts) + '</td>' +
          '<td>' + esc(it.actor || '-') + '</td>' +
          '<td>' + esc(it.action) + '</td><td>' + esc(it.label) + '</td><td>' + esc(cnt.join(' ')) + '</td>' +
          '<td>' + (it.undone ? '<span class="muted">已撤销</span>'
            : '<a class="link" href="javascript:void 0" onclick="undoAudit(' + it.id + ')">撤销</a>') + '</td></tr>';
      }).join('') + '</tbody></table>';
  } catch (e) {
    box.innerHTML = '<span class="muted">读取失败：' + esc(e.message) + '</span>';
  }
}
async function undoAudit(id) {
  try {
    const r = await post('/api/audit/undo', { id: id });
    toast('已撤销：' + r.action + ' · ' + r.label);
    await refreshAfterUndo();
  } catch (e) { toast(e.message, true); }
}
async function undoLast() {
  if (!confirm('撤销最近一次操作？（只回滚该次改动的数据）')) return;
  try {
    const r = await post('/api/audit/undo', {});
    toast('已撤销：' + r.action + ' · ' + r.label);
    await refreshAfterUndo();
  } catch (e) { toast(e.message, true); }
}
async function refreshAfterUndo() {
  try { await loadMeta(); } catch (e) { /* ignore */ }
  const active = document.querySelector('#nav button.active');
  const tab = active ? active.getAttribute('data-tab') : '';
  if (tab === 'settings') { renderSettings(); return; }
  if (tab === 'tasks') {
    if (state.scheduleTaskId) { loadScheduleGrid(); } else { renderTasks(); }
    return;
  }
  if (tab === 'roster') { renderPersons(); return; }
  if (tab === 'attendance') { renderAttendance(); return; }
  if (tab === 'stats') { renderStats(); return; }
}

async function loadUsers() {
  const box = $('#user-list');
  if (!box) return;
  try {
    const us = await get('/api/users');
    state.usersCache = us;
    if (!us.length) { box.innerHTML = '<span class="muted">暂无用户</span>'; return; }
    box.innerHTML = '<table class="mini"><thead><tr><th>用户名</th><th>角色</th><th>状态</th><th>最近登录</th><th>操作</th></tr></thead><tbody>' +
      us.map(function (u) {
        const roleSel = '<select onchange="setUserRole(' + u.id + ',this.value)">' +
          [['admin', '管理员'], ['scheduler', '排班员'], ['viewer', '只读']].map(function (r) {
            return '<option value="' + r[0] + '"' + (u.role === r[0] ? ' selected' : '') + '>' + r[1] + '</option>';
          }).join('') + '</select>';
        return '<tr><td>' + esc(u.username) + '</td><td>' + roleSel + '</td>' +
          '<td>' + (u.active ? '<span style="color:#2e7d32">启用</span>' : '<span class="muted">停用</span>') + '</td>' +
          '<td>' + esc(u.last_login || '-') + '</td>' +
          '<td><a class="link" href="javascript:void 0" onclick="editUserRosters(' + u.id + ')">名单</a> ' +
          '<a class="link" href="javascript:void 0" onclick="resetUserPass(' + u.id + ')">重置密码</a> ' +
          '<a class="link" href="javascript:void 0" onclick="toggleUserActive(' + u.id + ',' + (u.active ? 'false' : 'true') + ')">' +
          (u.active ? '停用' : '启用') + '</a></td></tr>';
      }).join('') + '</tbody></table>';
  } catch (e) { box.innerHTML = '<span class="muted">读取失败：' + esc(e.message) + '</span>'; }
}
async function saveScopeEnabled(on) {
  try {
    await put('/api/settings', { roster_scope_enabled: on ? '1' : '0' });
    state.meta.settings.roster_scope_enabled = on ? '1' : '0';
    toast(on ? '已开启按名单授权' : '已关闭按名单授权');
  } catch (e) { toast(e.message, true); }
}
async function editUserRosters(id) {
  const u = (state.usersCache || []).find(function (x) { return x.id === id; });
  if (!u) return;
  try {
    const rosters = await get('/api/rosters');
    const has = u.rosters || [];
    const body = rosters.length
      ? rosters.map(function (r) {
          return '<label style="display:block;margin:6px 0"><input type="checkbox" class="ur-' + id + '" value="' + r.id + '"' +
            (has.indexOf(r.id) >= 0 ? ' checked' : '') + '> ' + esc(r.name) + '</label>';
        }).join('')
      : '<div class="muted">暂无名单</div>';
    openModal('名单授权：' + u.username,
      '<div class="muted" style="margin-bottom:8px">勾选后，该账号在「按名单授权」开启时只能看到这些名单及其排班表/人员。</div>' + body +
      '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
      '<button class="btn primary" onclick="saveUserRosters(' + id + ')">保存</button></div>');
  } catch (e) { toast(e.message, true); }
}
async function saveUserRosters(id) {
  const ids = Array.from(document.querySelectorAll('.ur-' + id + ':checked')).map(function (x) { return Number(x.value); });
  try {
    await put('/api/users/' + id, { rosters: ids });
    toast('名单授权已保存');
    closeModal();
    loadUsers();
  } catch (e) { toast(e.message, true); }
}

async function addUser() {
  const name = (($('#nu-name') || {}).value || '').trim();
  const pass = (($('#nu-pass') || {}).value || '');
  const role = ($('#nu-role') || {}).value || 'scheduler';
  if (!name || pass.length < 6) { toast('用户名必填，密码至少 6 位', true); return; }
  try {
    await post('/api/users', { username: name, password: pass, role: role });
    toast('已创建用户：' + name);
    loadUsers();
  } catch (e) { toast(e.message, true); }
}
async function setUserRole(id, role) {
  try { await put('/api/users/' + id, { role: role }); toast('角色已更新'); loadUsers(); }
  catch (e) { toast(e.message, true); loadUsers(); }
}
async function toggleUserActive(id, active) {
  try { await put('/api/users/' + id, { active: active }); toast(active ? '已启用' : '已停用'); loadUsers(); }
  catch (e) { toast(e.message, true); loadUsers(); }
}
async function resetUserPass(id) {
  const p = window.prompt('输入新密码（至少 6 位）：');
  if (!p) return;
  try { await put('/api/users/' + id, { password: p }); toast('密码已重置，该用户需重新登录'); loadUsers(); }
  catch (e) { toast(e.message, true); }
}

async function loadHookLogs() {
  const box = $('#hook-logs');
  if (!box) return;
  try {
    const items = await get('/api/webhook/logs?limit=5');
    if (!items.length) { box.innerHTML = '<span class="muted">暂无推送记录</span>'; return; }
    box.innerHTML = '<table class="mini"><thead><tr><th>时间</th><th>结果</th><th>目标</th><th>说明</th></tr></thead><tbody>' +
      items.map(function (x) {
        return '<tr><td>' + esc(x.ts) + '</td>' +
          '<td>' + (x.ok ? '<span style="color:#2e7d32">成功</span>' : '<span style="color:#c62828">失败</span>') + '</td>' +
          '<td>' + esc(x.platform || '-') + '</td>' +
          '<td>' + esc((x.error || x.content || '').replace(/\n/g, ' ').slice(0, 60)) + '</td></tr>';
      }).join('') + '</tbody></table>';
  } catch (e) { box.innerHTML = '<span class="muted">读取失败</span>'; }
}
async function loadScenarioHistory() {
  const el = $('#sc-last');
  if (!el) return;
  try {
    const items = await get('/api/scenario/history?limit=1');
    el.textContent = items.length ? ('上次应用：' + items[0].label + '（' + items[0].ts + '）') : '尚未应用过场景';
  } catch (e) { el.textContent = ''; }
}
async function revertScenario() {
  if (!requireAdmin(revertScenario)) return;
  if (!confirm('恢复上次场景应用前的周末规则、系数与各排班表的停排/轮转？')) return;
  try {
    const r = await post('/api/scenario/revert', {});
    await Promise.all([loadMeta(), loadTasks()]);
    toast('已撤销：' + r.reverted);
    renderSettings();
  } catch (e) { toast(e.message, true); }
}
function restoreBackup(name) {
  if (!requireAdmin(function () { restoreBackup(name); })) return;
  const tokSet = ((state.meta.settings || {}).admin_token_set || '0') === '1';
  openModal('还原备份（危险操作）',
    '<div class="warn-box">将用备份覆盖当前<b>全部数据</b>；系统会先自动备份当前数据。<br>' +
    '还原会同时恢复备份当时的访问口令（如果之后改过口令，需要改用备份里的口令登录）。</div>' +
    '<div class="form-row" style="margin-top:10px"><label style="min-width:110px">备份文件</label><code>' + esc(name) + '</code></div>' +
    '<div class="form-row"><label style="min-width:110px">输入文件名确认</label>' +
    '<input id="rb-name" placeholder="' + esc(name) + '" style="min-width:280px" autocomplete="off"></div>' +
    (tokSet
      ? '<div class="form-row"><label style="min-width:110px">管理员口令</label>' +
        '<input type="password" id="rb-token" style="min-width:220px" autocomplete="current-password"></div>'
      : '<div class="muted">当前未设置管理员口令，无法执行还原。</div>') +
    '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn danger" ' + (tokSet ? '' : 'disabled') + ' onclick="doRestore(\'' + esc(name) + '\')">确认还原</button></div>');
}
async function doRestore(name) {
  const c = (($('#rb-name') || {}).value || '').trim();
  if (c !== name) { toast('文件名不一致，请完整输入：' + name, true); return; }
  const tk = (($('#rb-token') || {}).value || '').trim();
  if (!tk) { toast('请输入管理员口令', true); return; }
  try {
    const r = await fetch('/api/backup/restore', {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        'X-Admin-Token': adminToken(),
        'X-Reauth-Token': tk,
      },
      body: JSON.stringify({ name: name, confirm_name: c }),
    });
    let data = {};
    try { data = await r.json(); } catch (e) { data = {}; }
    if (!r.ok) throw new Error(data.error || ('还原失败 HTTP ' + r.status));
    closeModal();
    toast('已还原：' + data.restored + '，即将刷新');
    setTimeout(function () { location.reload(); }, 900);
  } catch (e) { toast(e.message, true); }
}
async function loadBackupList() {
  const box = $('#backup-list');
  if (!box) return;
  try {
    const d = await get('/api/backups');
    if (!d.items || !d.items.length) { box.innerHTML = '<span class="muted">暂无备份</span>'; return; }
    box.innerHTML = '<table class="mini"><thead><tr><th>备份文件</th><th>大小</th><th>操作</th></tr></thead><tbody>' +
      d.items.slice(0, 10).map(function (it) {
        return '<tr><td>' + esc(it.name) + '</td><td>' + fmtSize(it.size) + '</td>' +
          '<td><a class="link" href="javascript:void 0" onclick="dlBackup(&#39;' + esc(it.name) + '&#39;)">下载</a> ' +
          '<a class="link" href="javascript:void 0" style="color:#c62828" onclick="restoreBackup(&#39;' + esc(it.name) + '&#39;)">还原</a></td></tr>';
      }).join('') + '</tbody></table>' +
      (d.items.length > 10 ? '<div class="muted" style="margin-top:6px">仅显示最近 10 份（共 ' + d.items.length + ' 份）</div>' : '') +
      '<div class="muted" style="margin-top:6px">目录：' + esc(d.dir) + '</div>';
  } catch (e) {
    box.innerHTML = '<span class="muted">读取失败：' + esc(e.message) + '</span>';
  }
}
function fmtSize(n) {
  n = Number(n) || 0;
  if (n >= 1048576) return (n / 1048576).toFixed(1) + ' MB';
  if (n >= 1024) return (n / 1024).toFixed(0) + ' KB';
  return n + ' B';
}
async function saveBackupMirror() {
  const v = (($('#backup-mirror') || {}).value || '').trim();
  try {
    await put('/api/settings', { backup_mirror_dir: v });
    state.meta.settings.backup_mirror_dir = v;
    toast(v ? '异地备份已开启' : '异地备份已关闭');
  } catch (e) { toast(e.message, true); }
}
async function verifyBackups() {
  try {
    toast('正在校验…');
    const r = await post('/api/backup/verify', {});
    const table = function (title, rows) {
      if (!rows || !rows.length) return '<div class="muted">' + title + '：无备份</div>';
      return '<h4>' + title + '</h4><table class="mini"><thead><tr><th>文件</th><th>大小</th><th>结果</th><th>说明</th></tr></thead><tbody>' +
        rows.map(function (x) {
          return '<tr><td>' + esc(x.name) + '</td><td>' + fmtSize(x.size) + '</td>' +
            '<td>' + (x.ok ? '<span style="color:#2e7d32">OK</span>' : '<span style="color:#c62828">损坏</span>') + '</td>' +
            '<td>' + esc(x.error || ('表 ' + x.tables)) + '</td></tr>';
        }).join('') + '</tbody></table>';
    };
    openModal('备份校验',
      table('本地备份', r.local) +
      (r.mirror_dir ? '<div style="margin-top:14px">' + table('异地备份（' + esc(r.mirror_dir) + '）', r.mirror) + '</div>' : '') +
      '<div class="m-foot"><button class="btn primary" onclick="closeModal()">关闭</button></div>',
      { wide: true });
  } catch (e) { toast(e.message, true); }
}

async function backupNow() {
  try { const r = await post('/api/backup/run', {}); toast(r.name ? ('已备份：' + r.name) : '备份完成'); loadBackupList(); }
  catch (e) { toast(e.message, true); }
}
async function toggleAutoBackup(on) {
  try { await put('/api/settings', { auto_backup: on ? '1' : '0' }); state.meta.settings.auto_backup = on ? '1' : '0'; toast(on ? '已开启自动备份' : '已关闭自动备份'); }
  catch (e) { toast(e.message, true); renderSettings(); }
}
async function setBackupKeep(v) {
  const n = parseInt(v, 10);
  if (!(n >= 1 && n <= 365)) { toast('保留份数需在 1~365', true); renderSettings(); return; }
  try { await put('/api/settings', { backup_keep: String(n) }); state.meta.settings.backup_keep = String(n); toast('已保存'); loadBackupList(); }
  catch (e) { toast(e.message, true); }
}
async function toggleMultiShift(on) {
  try {
    await post('/api/settings', { multi_shift: on ? '1' : '0' });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.multi_shift = on ? '1' : '0';
    toast(on ? '已开启：每人每天可上多个不重叠班次' : '已恢复：每人每天最多一班');
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function toggleAvoidRepeat(on) {
  try {
    await post('/api/settings', { avoid_repeat_slot: on ? '1' : '0' });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.avoid_repeat_slot = on ? '1' : '0';
    toast(on ? '已开启：同任务不连续两天排同一班次' : '已关闭：允许连着上同一班次');
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function toggleCoverMultiShift(on) {
  try {
    await post('/api/settings', { cover_multi_shift: on ? '1' : '0' });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.cover_multi_shift = on ? '1' : '0';
    toast(on ? '已开启：顶班可一天多班（时间不重叠）' : '已关闭：顶班仍为一人一天一岗');
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function toggleLockPast(on) {
  try {
    await post('/api/settings', { lock_past: on ? '1' : '0' });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.lock_past = on ? '1' : '0';
    toast(on ? '已开启：历史排班锁定' : '已关闭：历史排班可修改');
    if (state.scheduleData) {
      const wrap = $('#sched-wrap');
      if (wrap) wrap.innerHTML = schedViewHTML(state.scheduleData);
    }
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function setCoverWindow(v) {
  try {
    await post('/api/settings', { cover_window: String(v) });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.cover_window = String(v);
    toast(String(v) === '0' ? '已改为按自然年统计' : ('已改为近 ' + v + ' 个月'));
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function toggleShowDisabledSetting(on) {
  try {
    await post('/api/settings', { show_disabled: on ? '1' : '0' });
    if (!state.meta.settings) state.meta.settings = {};
    state.meta.settings.show_disabled = on ? '1' : '0';
    state.showDisabled = on;
    toast(on ? '已显示停用人员' : '已隐藏停用人员');
  } catch (e) {
    toast(e.message, true);
    renderSettings();
  }
}
async function repairCovers() {
  if (!confirm('将修复「顶班记录指向不存在的底班」：\n' +
    '· 该岗位当天已有其它底班 → 删除这条冗余顶班；\n' +
    '· 否则 → 把该顶班升为正常排班。\n继续？')) return;
  try {
    const r = await post('/api/selfcheck/repair', {});
    toast('已修复：删除 ' + (r.removed || 0) + ' 条，转为底班 ' + (r.promoted || 0) + ' 条');
    await runSelfcheck();
  } catch (e) { toast(e.message, true); }
}
async function runSelfcheck() {
  const box = $('#selfcheck-result');
  if (!box) return;
  box.innerHTML = '<div class="muted" style="margin-top:10px">检测中…</div>';
  let d;
  try {
    d = await get('/api/selfcheck');
  } catch (e) {
    box.innerHTML = '<div class="card error-text" style="margin-top:10px">' + esc(e.message) + '</div>';
    return;
  }
  let h = '<div class="card" style="margin-top:10px"><b>' +
    (d.ok ? '未发现问题' : '发现 ' + d.issues + ' 个问题') + '</b>' +
    '<span class="muted"> 排班 ' + d.counts.schedules + ' 行 · 考勤 ' + d.counts.attendance +
    ' 行 · 人员 ' + d.counts.persons + ' 人 · 名单 ' + d.counts.rosters + ' 个</span></div>';
  d.checks.forEach(function (c) {
    const info = c.name.indexOf('已启用多班次') === 0;
    let tag;
    if (info) tag = '<span class="tag gray">' + c.count + ' 条</span>';
    else if (c.count === 0) tag = '<span class="tag green">正常</span>';
    else tag = '<span class="tag red">' + c.count + ' 项</span>';
    h += '<div class="card"><div><b>' + esc(c.name) + '</b>：' + tag + '</div>';
    if (!info && c.items && c.items.length) {
      const cols = Object.keys(c.items[0]);
      h += '<table class="list" style="margin-top:6px"><thead><tr>';
      cols.forEach(function (k) { h += '<th>' + esc(k) + '</th>'; });
      h += '</tr></thead><tbody>';
      c.items.forEach(function (it) {
        h += '<tr>';
        cols.forEach(function (k) {
          const v = it[k];
          h += '<td>' + esc(Array.isArray(v) ? v.join('、') : (v == null ? '' : String(v))) + '</td>';
        });
        h += '</tr>';
      });
      h += '</tbody></table>';
      if (c.count > c.items.length) h += '<div class="muted">仅显示前 ' + c.items.length + ' 条</div>';
    }
    h += '</div>';
  });
  box.innerHTML = h;
}
function addKindRow() {
  const body = $('#kinds-body');
  if (!body) return;
  body.insertAdjacentHTML('beforeend', kindRowHTML({ kind: nextFreeKind(), label: '', weight: 0, unavailable: true }, true));
}
async function saveAttKinds() {
  const rows = Array.from(document.querySelectorAll('#kinds-body tr'));
  const kinds = rows.map(function (tr) {
    const codeEl = tr.querySelector('.k-kind');
    const code = codeEl ? codeEl.value.trim() : tr.querySelector('.k-kind-txt').textContent.trim();
    const unavailEl = tr.querySelector('.k-unavail');
    return {
      kind: code,
      label: tr.querySelector('.k-label').value.trim(),
      weight: Number(tr.querySelector('.k-weight').value),
      unavailable: unavailEl ? unavailEl.checked : false,
    };
  });
  try {
    await post('/api/att_kinds', { kinds: kinds });
    await loadMeta();
    renderSettings();
    toast('已保存');
  } catch (e) { toast(e.message, true); }
}

/* ================= 考勤与顶班 ================= */
function kindOptions(sel) {
  return attKindList().map(function (o) {
    return '<option value="' + o.kind + '"' + (o.kind === sel ? ' selected' : '') + '>' +
      esc(o.label) + ' (' + fmtNum(o.weight) + ')</option>';
  }).join('');
}
function attShiftDate(days) {
  const p = state.attendanceDate.split('-');
  const d = new Date(Number(p[0]), Number(p[1]) - 1, Number(p[2]));
  d.setDate(d.getDate() + days);
  const pad = function (n) { return String(n).padStart(2, '0'); };
  state.attendanceDate = d.getFullYear() + '-' + pad(d.getMonth() + 1) + '-' + pad(d.getDate());
  renderAttendance();
}
function attGotoToday() {
  state.attendanceDate = today();
  renderAttendance();
}
const REQ_STATUS = { pending: '待审批', approved: '已通过', rejected: '已拒绝', cancelled: '已撤销', revoked: '已撤销通过' };
function reqStatusTag(st) {
  const color = { pending: '#b45309', approved: '#2e7d32', rejected: '#c62828', cancelled: '#777', revoked: '#777' }[st] || '#555';
  return '<span style="color:' + color + '">' + esc(REQ_STATUS[st] || st) + '</span>';
}
function renderRequests() {
  const el = $('#tab-requests');
  if (!el) return;
  const canReview = currentRole() === 'admin' || currentRole() === 'scheduler';
  el.innerHTML = '<div class="toolbar"><h3>请假与换班</h3>' +
    '<select id="req-status" onchange="loadRequests()">' +
    '<option value="pending">待审批</option><option value="">全部</option>' +
    '<option value="approved">已通过</option><option value="rejected">已拒绝</option><option value="revoked">已撤销通过</option></select>' +
    '<span class="spacer"></span>' +
    '<button class="btn primary" onclick="openRequestModal()">+ 新建申请</button></div>' +
    '<div id="req-body"><div class="card muted">加载中…</div></div>';
  loadRequests();
}
async function loadRequests() {
  const box = $('#req-body');
  if (!box) return;
  const st = ($('#req-status') || {}).value || '';
  try {
    const list = await get('/api/requests' + (st ? '?status=' + encodeURIComponent(st) : ''));
    if (!list.length) { box.innerHTML = '<div class="card muted">暂无申请</div>'; return; }
    const canReview = currentRole() === 'admin' || currentRole() === 'scheduler';
    box.innerHTML = '<div class="card"><table class="mini"><thead><tr><th>时间</th><th>类型</th><th>人员</th><th>日期</th><th>详情</th><th>状态</th><th>操作</th></tr></thead><tbody>' +
      list.map(function (x) {
        let detail = x.kind === 'leave'
          ? ('请假：' + (x.att_kind_label || x.att_kind))
          : ('换班：与 ' + (x.target_person_name || '?'));
        if (x.reason) detail += ' · ' + x.reason;
        if (x.review_note) detail += '（审批备注：' + x.review_note + '）';
        const ops = [];
        if (x.status === 'pending' && canReview) {
          ops.push('<a class="link" href="javascript:void 0" onclick="approveRequest(' + x.id + ')">通过</a>');
          ops.push('<a class="link" href="javascript:void 0" style="color:#c62828" onclick="rejectRequest(' + x.id + ')">拒绝</a>');
          ops.push('<a class="link" href="javascript:void 0" onclick="cancelRequest(' + x.id + ')">撤销</a>');
        } else if (x.status === 'pending') {
          ops.push('<span class="muted">待管理员审批</span>');
        } else if (x.status === 'approved' && canReview) {
          ops.push('<a class="link" href="javascript:void 0" style="color:#c62828" onclick="revokeRequest(' + x.id + ')">撤销通过</a>');
        }
        return '<tr><td>' + esc(x.created_at) + '</td><td>' + (x.kind === 'leave' ? '请假' : '换班') + '</td>' +
          '<td>' + esc(x.person_name) + '</td><td>' + esc(x.date) + '</td><td>' + esc(detail) + '</td>' +
          '<td>' + reqStatusTag(x.status) + '</td><td>' + ops.join(' ') + '</td></tr>';
      }).join('') + '</tbody></table></div>';
  } catch (e) { box.innerHTML = '<div class="card error-text">' + esc(e.message) + '</div>'; }
}
async function openRequestModal() {
  let persons = [];
  try { persons = await get('/api/persons'); } catch (e) { toast(e.message, true); return; }
  if (!persons.length) { toast('还没有人员，请先录入名单', true); return; }
  const popts = persons.map(function (p) {
    return '<option value="' + p.id + '">' + esc(p.name) + (p.code ? '（' + esc(p.code) + '）' : '') + ' · ' + esc(p.roster_name) + '</option>';
  }).join('');
  const kopts = attKindList().filter(function (k) { return k.unavailable; }).map(function (k) {
    return '<option value="' + esc(k.kind) + '">' + esc(k.label) + '</option>';
  }).join('') || '<option value="a">事假</option>';
  openModal('新建申请',
    '<div class="form-row"><label style="min-width:80px">类型</label>' +
    '<select id="rq-kind" onchange="toggleReqKind()"><option value="leave">请假</option><option value="swap">换班</option></select></div>' +
    '<div class="form-row"><label style="min-width:80px">人员</label><select id="rq-person">' + popts + '</select></div>' +
    '<div class="form-row"><label style="min-width:80px">日期</label><input type="date" id="rq-date" value="' + today() + '"></div>' +
    '<div class="form-row" id="rq-leave-row"><label style="min-width:80px">假别</label><select id="rq-att">' + kopts + '</select></div>' +
    '<div class="form-row" id="rq-swap-row" style="display:none"><label style="min-width:80px">换班对象</label><select id="rq-target">' + popts + '</select></div>' +
    '<div class="form-row"><label style="min-width:80px">原因</label><input id="rq-reason" style="min-width:260px" placeholder="选填"></div>' +
    '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="submitRequest()">提交</button></div>');
}
function toggleReqKind() {
  const k = ($('#rq-kind') || {}).value;
  const leave = $('#rq-leave-row');
  const swap = $('#rq-swap-row');
  if (leave) leave.style.display = k === 'leave' ? '' : 'none';
  if (swap) swap.style.display = k === 'swap' ? '' : 'none';
}
async function submitRequest() {
  const kind = ($('#rq-kind') || {}).value || 'leave';
  const body = {
    kind: kind,
    person_id: Number(($('#rq-person') || {}).value),
    date: (($('#rq-date') || {}).value || '').trim(),
    reason: (($('#rq-reason') || {}).value || '').trim(),
  };
  if (!body.date) { toast('请选择日期', true); return; }
  if (kind === 'leave') body.att_kind = ($('#rq-att') || {}).value || 'a';
  else body.target_person_id = Number(($('#rq-target') || {}).value);
  try {
    await post('/api/requests', body);
    closeModal();
    toast('申请已提交，等待审批');
    renderRequests();
  } catch (e) { toast(e.message, true); }
}
function coverCandidateOptions(cands) {
  if (!cands || !cands.length) return '<option value="">无推荐人选</option>';
  return '<option value="">请选择…</option>' + cands.map(function (c) {
    let tag = '';
    if (!c.eligible) tag = c.busy ? ' ⚠时段冲突' : (c.risky ? ' ⚠需轮动' : ' ⚠不可用');
    return '<option value="' + c.person_id + '">' + esc(c.name) + (c.code ? '（' + esc(c.code) + '）' : '') + tag + '</option>';
  }).join('');
}
async function approveRequest(id) {
  try {
    const r = await post('/api/requests/' + id + '/approve', {});
    state.coverNeeds = r.needs_cover || [];
    if (state.coverNeeds.length) {
      openModal('已通过：安排顶班',
        '<div class="muted">该人员以下班次需要顶班，可直接选人安排，或到考勤页手动处理。</div>' +
        '<div class="card" style="margin-top:10px"><table class="mini"><thead><tr><th>日期</th><th>任务</th><th>时段</th><th>岗位</th><th>顶班人员</th><th>操作</th></tr></thead><tbody>' +
        state.coverNeeds.map(function (x, i) {
          return '<tr id="rqrow-' + i + '"><td>' + esc(x.date || '') + '</td><td>' + esc(x.task_name) + '</td>' +
            '<td>' + esc(x.start + '-' + x.end) + '</td><td>' + esc(x.position_name) + '</td>' +
            '<td><select id="rqc-' + i + '" style="min-width:150px">' + coverCandidateOptions(x.candidates) + '</select></td>' +
            '<td><button class="btn primary small" id="rqcb-' + i + '" onclick="applyCoverFromRequest(' + i + ')">安排</button> ' +
            '<a class="link" href="javascript:void 0" onclick="goCoverFromRequest(' + i + ')">去考勤页</a></td></tr>';
        }).join('') + '</tbody></table></div>' +
        '<div class="m-foot"><button class="btn" onclick="closeModal()">关闭</button></div>',
        { wide: true });
    } else {
      toast('已通过');
    }
    loadRequests();
  } catch (e) { toast(e.message, true); }
}
async function applyCoverFromRequest(i) {
  const x = (state.coverNeeds || [])[i];
  const sel = $('#rqc-' + i);
  if (!x || !sel || !sel.value) { toast('请选择顶班人员', true); return; }
  const pid = Number(sel.value);
  try {
    await post('/api/cover', { task_id: x.task_id, date: x.date, position_id: x.position_id, person_id: pid });
    sel.disabled = true;
    const btn = $('#rqcb-' + i);
    if (btn) { btn.disabled = true; btn.textContent = '已安排'; }
    toast('已安排顶班：' + (sel.options[sel.selectedIndex] || {}).text);
  } catch (e) { toast(e.message, true); }
}
function goCoverFromRequest(i) {
  const x = (state.coverNeeds || [])[i];
  if (!x) return;
  state.attendanceDate = x.date;
  state.attClosed = {};
  closeModal();
  renderTab('attendance');
  setTimeout(function () {
    const el = document.getElementById('attg-' + x.task_id + '-' + x.position_id);
    if (!el) return;
    el.scrollIntoView({ block: 'center' });
    el.style.outline = '2px solid #e8a33d';
    setTimeout(function () { el.style.outline = ''; }, 2500);
  }, 700);
}
async function revokeRequest(id) {
  if (!confirm('撤销这条已通过的申请？将回滚考勤/换班；已有顶班时需先撤销顶班。')) return;
  try {
    await post('/api/requests/' + id + '/revoke', {});
    toast('已撤销并回滚');
    loadRequests();
  } catch (e) { toast(e.message, true); }
}
async function rejectRequest(id) {
  const note = window.prompt('拒绝原因（选填）：') || '';
  try { await post('/api/requests/' + id + '/reject', { note: note }); toast('已拒绝'); loadRequests(); }
  catch (e) { toast(e.message, true); }
}
async function cancelRequest(id) {
  if (!confirm('撤销这条申请？')) return;
  try { await post('/api/requests/' + id + '/cancel', {}); toast('已撤销'); loadRequests(); }
  catch (e) { toast(e.message, true); }
}

function renderAttendance() {
  const el = $('#tab-attendance');
  el.innerHTML =
    '<div class="toolbar"><label>日期</label>' +
    '<button class="btn small" onclick="attShiftDate(-1)">‹ 前一天</button>' +
    '<input type="date" id="att-date" value="' + state.attendanceDate + '" onchange="state.attendanceDate=this.value;renderAttendance()">' +
    '<button class="btn small" onclick="attShiftDate(1)">后一天 ›</button>' +
    '<button class="btn small" onclick="attGotoToday()">今天</button>' +
    '<span class="spacer"></span>' +
    '<button class="btn primary" onclick="openLeaveModal()">+ 录入请假/不在岗时段</button></div>' +
    '<div class="att-summary" id="att-summary"></div>' +
    '<div class="att-hint">顶班建议列出<b>全部</b>具备该岗位权限的人员，★ 为建议人选；选择「当天已排」者会自动从其原岗位移入本岗位。按起止日期批量录入的连续不在岗（' + esc(absentLabels()) + '），重新生成排班时会自动跳过。</div>' +
    '<div id="att-body"><div class="card">加载中…</div></div>';
  loadAttendance();
}
async function loadAttendance() {
  const box = $('#att-body');
  if (!box) return;
  let data;
  try {
    data = await get('/api/attendance?date=' + state.attendanceDate);
  } catch (e) {
    box.innerHTML = '<div class="card error-text">' + esc(e.message) + '</div>';
    return;
  }
  const buckets = [];
  const bindex = {};
  function bucketOf(id, name) {
    const key = (id == null ? 0 : id);
    if (!(key in bindex)) {
      bindex[key] = buckets.length;
      buckets.push({ key: String(key), name: name || '（未分组）', tasks: [], tindex: {}, extras: [] });
    }
    return buckets[bindex[key]];
  }
  function taskOf(ro, g) {
    const key = (g.task_id == null ? 0 : g.task_id);
    if (!(key in ro.tindex)) {
      ro.tindex[key] = ro.tasks.length;
      ro.tasks.push({ key: String(key), id: key, name: g.task_name || '（未命名排班表）', slots: [], sindex: {}, groups: [] });
    }
    return ro.tasks[ro.tindex[key]];
  }
  function slotOf(tk, g) {
    const key = (g.slot_id == null ? (g.start + '-' + g.end) : g.slot_id);
    if (!(key in tk.sindex)) {
      tk.sindex[key] = tk.slots.length;
      tk.slots.push({ head: g.start + '-' + g.end, groups: [] });
    }
    return tk.slots[tk.sindex[key]];
  }
  data.groups.forEach(function (g) {
    const tk = taskOf(bucketOf(g.roster_id, g.roster_name), g);
    tk.groups.push(g);
    slotOf(tk, g).groups.push(g);
  });
  data.extra_records.forEach(function (r) { bucketOf(r.roster_id, r.roster_name).extras.push(r); });

  const editedPids = {};
  state.sugLists = {};
  const absentPids = {};
  const needSug = [];
  let posCount = 0;
  let h = '';
  buckets.forEach(function (ro) {
    const closed = !!state.attClosed[ro.key];
    h += '<div class="att-roster"><div class="att-roster-head" onclick="toggleAttRoster(\'' + ro.key + '\')">' +
      '<span class="chev" id="atchev-' + ro.key + '">' + (closed ? '▸' : '▾') + '</span>名单：' + esc(ro.name) + '</div>' +
      '<div class="att-roster-body" id="attbody-' + ro.key + '"' + (closed ? ' style="display:none"' : '') + '>';
    ro.tasks.forEach(function (tk) {
      posCount += tk.groups.length;
      const pend = tk.groups.filter(function (g) {
        const e = g.covers.length ? g.covers[g.covers.length - 1] : g.base;
        if (e && isAbsentKind(e.kind)) absentPids[e.person_id] = true;
        return e && isAbsentKind(e.kind);
      }).length;
      h += '<div class="att-task"><div class="att-task-head"><span class="tt">排班表：' + esc(tk.name) + '</span>' +
        '<span class="tag gray">' + tk.groups.length + ' 个岗位</span>' +
        (pend ? '<span class="tag red">' + pend + ' 个待顶班</span>' : '') + '</div>';
      tk.slots.forEach(function (sl) {
        h += '<div class="att-slot"><div class="att-slot-head"><span class="t">' + esc(sl.head) + '</span>' +
          (sl.groups.length > 1 ? '<span class="tag gray">' + sl.groups.length + ' 岗</span>' : '') + '</div>';
        sl.groups.forEach(function (g) {
          const eff = g.covers.length ? g.covers[g.covers.length - 1] : g.base;
          const effAbsent = eff && isAbsentKind(eff.kind);
          h += '<div class="att-group' + (effAbsent ? ' abnormal' : '') + '" id="attg-' + g.task_id + '-' + g.position_id + '">';
          let first = true;
          if (g.base) { h += attRowHTML(g, 'base', g.base, editedPids, first); first = false; }
          g.covers.forEach(function (c) { h += attRowHTML(g, 'cover', c, editedPids, first); first = false; });
          if (effAbsent) {
            needSug.push(g);
            h += '<div class="att-row att-sug' + (eff.kind === 'absent' ? ' miss' : '') + '">' +
              '<span class="att-pos-name"></span>' +
              '<span class="att-role">待顶班</span>' +
              '<input type="text" class="att-sug-filter" placeholder="搜索人员：姓名 / 工号" oninput="filterSug(' + g.position_id + ',this.value)">' +
              '<select id="sug-' + g.position_id + '" class="att-sug-sel"><option value="">加载中…</option></select>' +
              '<button class="btn primary small" onclick="applyCoverSug(' + g.task_id + ',' + g.position_id + ')">安排顶班</button></div>';
          }
          h += '</div>';
        });
        h += '</div>';
      });
      h += '</div>';
    });
    if (ro.extras.length) {
      h += '<div class="att-task"><div class="att-task-head"><span class="tt">当天无排班的考勤记录</span>' +
        '<span class="tag gray">' + ro.extras.length + ' 条</span></div>';
      ro.extras.forEach(function (r) {
        h += attEditRow(r.person_id, r.name, r.kind, r.reason, '无排班');
      });
      h += '</div>';
    }
    h += '</div></div>';
  });
  const sum = $('#att-summary');
  if (sum) {
    const nAbsent = Object.keys(absentPids).length;
    sum.innerHTML = '<span class="chip">' + posCount + ' 个岗位</span>' +
      (nAbsent ? '<span class="chip red">' + nAbsent + ' 人不在岗</span>'
        : '<span class="chip green">全员在岗</span>') +
      (needSug.length ? '<span class="chip amber">' + needSug.length + ' 个待顶班</span>'
        : '<span class="chip gray">无待顶班</span>');
  }
  if (!posCount && !data.extra_records.length) {
    box.innerHTML = '<div class="card muted">当天没有排班记录，也没有考勤记录。请先在「排班任务」生成排班。</div>';
    return;
  }
  box.innerHTML = h;
  needSug.forEach(function (g) { loadSug(g); });
}
function toggleAttRoster(key) {
  const body = document.getElementById('attbody-' + key);
  const chev = document.getElementById('atchev-' + key);
  if (!body) return;
  const hide = body.style.display !== 'none';
  body.style.display = hide ? 'none' : '';
  state.attClosed[key] = hide;
  if (chev) chev.textContent = hide ? '▸' : '▾';
}
function attKindSelHTML(pid, kind) {
  return '<select id="k-' + pid + '" class="att-kind" onchange="saveAttKind(this)">' + kindOptions(kind) + '</select>';
}
function attReasonHTML(reason) {
  return '<input type="text" class="att-reason" placeholder="事由（填写后自动保存）" style="width:200px" ' +
    'value="' + esc(reason) + '" onchange="saveAttReason(this)">';
}
function attEditRow(pid, name, kind, reason, roleText) {
  const k = kind || 'normal';
  const abnormal = k !== 'normal';
  return '<div class="att-row' + (abnormal ? ' abnormal' : '') + '" data-pid="' + pid + '">' +
    '<span class="att-role">' + esc(roleText) + '</span>' +
    '<span class="att-name">' + esc(name) + '</span>' +
    attKindSelHTML(pid, k) +
    (abnormal ? attReasonHTML(reason) : '') +
    '<span class="spacer"></span>' +
    '<button class="btn small danger" onclick="delAtt(' + pid + ')">删除记录</button></div>';
}
function attRowHTML(g, role, person, editedPids, first) {
  const pid = person.person_id;
  const canEdit = !editedPids[pid];
  if (canEdit) editedPids[pid] = true;
  const kind = person.kind || 'normal';
  const abnormal = kind !== 'normal';
  let h = '<div class="att-row' + (abnormal ? ' abnormal' : '') + '" data-pid="' + pid + '">' +
    (first ? '<span class="att-pos-name">' + esc(g.position_name) +
      (g.perm_name ? ' <span class="tag green">需权限 ' + esc(g.perm_name) + '</span>' : '') + '</span>'
      : '<span class="att-pos-name"></span>') +
    '<span class="att-role">' + (role === 'base' ? '底班' : '顶班') + '</span>' +
    '<span class="att-name">' + esc(person.name) + (role === 'cover' ? ' <span class="tag orange">代班</span>' : '') + '</span>';
  if (canEdit) {
    h += attKindSelHTML(pid, kind) + (abnormal ? attReasonHTML(person.reason) : '');
  } else {
    h += '<span class="tag ' + (kind === 'normal' ? 'green' : kindTagClass(kind)) + '">' + esc(kindLabel(kind)) + '</span>' +
      '<span class="muted">当日考勤按人共用</span>';
  }
  if (role === 'cover') {
    h += '<span class="spacer"></span>' +
      '<button class="btn small danger" onclick="revokeCover(' + g.task_id + ',' + g.position_id + ')">撤销顶班</button>';
  }
  h += '</div>';
  return h;
}
async function loadSug(g) {
  try {
    const list = await get('/api/cover/suggest?task_id=' + g.task_id + '&date=' + state.attendanceDate + '&position_id=' + g.position_id);
    if (!state.sugLists) state.sugLists = {};
    state.sugLists[g.position_id] = list;
    const sel = document.getElementById('sug-' + g.position_id);
    if (!sel) return;
    sel.innerHTML = sugOptionsHTML(g.position_id, '');
  } catch (e) { /* ignore */ }
}
function sugOptionsHTML(posId, query) {
  const list = (state.sugLists || {})[posId] || [];
  if (!list.length) return '<option value="">无符合条件的人员</option>';
  const hits = searchPersons(list, query);
  if (!hits.length) return '<option value="">无匹配人员</option>';
  let html = '<option value="">请选择顶班人员…</option>';
  hits.forEach(function (x) {
    const v = x.p;
    const tags = [];
    if (v.suggested) tags.push('建议');
    if (v.busy) tags.push('当天已排');
    if (v.risky) tags.push('昨天同班次');
    html += '<option value="' + v.person_id + '"' + (v.suggested ? ' selected' : '') + '>' +
      (v.suggested ? '★ ' : '') + esc(v.name) + (v.code ? '（' + esc(v.code) + '）' : '') +
      ' · ' + (v.score_months ? ('近' + v.score_months + '月') : '全年') + ' ' + v.total + ' 班' +
      (tags.length ? '［' + tags.join('·') + '］' : '') + '</option>';
  });
  return html;
}
function filterSug(posId, v) {
  const sel = document.getElementById('sug-' + posId);
  if (!sel) return;
  sel.innerHTML = sugOptionsHTML(posId, v);
  const hits = searchPersons((state.sugLists || {})[posId] || [], v);
  if (parseQuery(v).length && hits.length === 1) sel.value = String(hits[0].p.person_id);
}
async function postAtt(pid, kind, reason) {
  if (!requireEditable(function () { postAtt(pid, kind, reason); })) return;
  try {
    await post('/api/attendance', {
      person_id: pid,
      date: state.attendanceDate,
      kind: kind,
      reason: reason || '',
    });
    toast(kind === 'normal' ? '已恢复为在岗' : ('已记录 ' + kindLabel(kind)));
    loadAttendance();
  } catch (e) {
    toast(e.message, true);
    loadAttendance();
  }
}
async function saveAttKind(sel) {
  if (!requireEditable(function () { saveAttKind(sel); })) { if (sel && sel.blur) sel.blur(); return; }
  const row = sel.closest('.att-row');
  const reasonEl = row.querySelector('.att-reason');
  await postAtt(Number(row.getAttribute('data-pid')), sel.value, reasonEl ? reasonEl.value : '');
}
async function saveAttReason(inp) {
  if (!requireEditable(function () { saveAttReason(inp); })) return;
  const row = inp.closest('.att-row');
  const sel = row.querySelector('select');
  await postAtt(Number(row.getAttribute('data-pid')), sel.value, inp.value);
}
async function delAtt(pid) {
  if (!requireEditable(function () { delAtt(pid); })) return;
  if (!confirm('删除该考勤记录（恢复为正常）？')) return;
  try {
    await del('/api/attendance?person_id=' + pid + '&date=' + state.attendanceDate);
    toast('已删除');
    loadAttendance();
  } catch (e) { toast(e.message, true); }
}
async function openLeaveModal() {
  if (!state.rosters.length) { toast('请先在「人员名单」创建名单并录入人员', true); return; }
  let groups;
  try {
    groups = await Promise.all(state.rosters.map(function (r) { return get('/api/rosters/' + r.id + '/persons'); }));
  } catch (e) { toast(e.message, true); return; }
  const flat = [];
  state.rosters.forEach(function (r, i) {
    groups[i].forEach(function (p) {
      flat.push({
        id: p.id, name: p.name, code: p.code, phone: p.phone, remark: p.remark,
        category_id: p.category_id, perm_ids: p.perm_ids, preferred_perm_id: p.preferred_perm_id,
        roster_name: r.name,
      });
    });
  });
  if (!flat.length) { toast('名单里还没有人员', true); return; }
  state.leaveCtx = { flat: flat };
  const h = '<div class="form-row"><label>搜索人员</label>' +
    '<input type="text" id="lv-search" placeholder="姓名 / 工号 / 电话，空格分隔多个关键词" style="min-width:280px;flex:1" oninput="filterLeave(this.value)">' +
    '<span class="muted" id="lv-count">共 ' + flat.length + ' 人</span></div>' +
    '<div class="form-row"><label>人员 *</label><select id="lv-person" style="min-width:220px">' + leaveOptionsHTML('') + '</select></div>' +
    '<div class="form-row"><label>开始日期 *</label><input type="date" id="lv-start" value="' + state.attendanceDate + '">' +
    '<label>结束日期 *</label><input type="date" id="lv-end" value="' + state.attendanceDate + '"></div>' +
    '<div class="form-row"><label>不在岗类型 *</label><select id="lv-kind">' +
    attKindList().filter(function (x) { return x.unavailable; }).map(function (x) {
      return '<option value="' + x.kind + '">' + esc(x.label) + '（计 ' + fmtNum(x.weight) + ' 分）</option>';
    }).join('') +
    '<option value="normal">清除该时段记录（恢复正常）</option></select></div>' +
    '<div class="form-row"><label>事由</label><input type="text" id="lv-reason" style="min-width:320px" placeholder="如：家中有事 / 出差 / 病假"></div>' +
    '<div class="m-foot"><button class="btn" onclick="closeModal()">取消</button>' +
    '<button class="btn primary" onclick="saveLeave()">保存</button></div>';
  openModal('录入请假 / 不在岗时段', h);
}
function leaveOptionsHTML(query) {
  const c = state.leaveCtx;
  const hits = searchPersons(c.flat, query);
  if (!hits.length) return '<option value="">无匹配人员</option>';
  let h = '', cur = null;
  hits.forEach(function (x) {
    const p = x.p;
    if (p.roster_name !== cur) {
      if (cur !== null) h += '</optgroup>';
      h += '<optgroup label="' + esc(p.roster_name) + '">';
      cur = p.roster_name;
    }
    h += '<option value="' + p.id + '">' + esc(p.name) + (p.code ? '（' + esc(p.code) + '）' : '') + '</option>';
  });
  return h + '</optgroup>';
}
function filterLeave(v) {
  const c = state.leaveCtx;
  if (!c) return;
  const hits = searchPersons(c.flat, v);
  const sel = document.getElementById('lv-person');
  if (sel) {
    sel.innerHTML = leaveOptionsHTML(v);
    if (hits.length === 1 && sel.options.length === 1) sel.value = String(hits[0].p.id);
  }
  const cnt = document.getElementById('lv-count');
  if (cnt) {
    cnt.textContent = parseQuery(v).length
      ? ('匹配 ' + hits.length + ' / ' + c.flat.length + ' 人')
      : ('共 ' + c.flat.length + ' 人');
  }
}
async function saveLeave() {
  const body = {
    person_id: Number($('#lv-person').value) || null,
    start: $('#lv-start').value,
    end: $('#lv-end').value,
    kind: $('#lv-kind').value,
    reason: $('#lv-reason').value,
  };
  if (!body.person_id) { toast('请选择人员', true); return; }
  if (!body.start || !body.end) { toast('请选择起止日期', true); return; }
  if (body.end < body.start) { toast('结束日期不能早于开始日期', true); return; }
  try {
    const r = await post('/api/attendance/range', body);
    closeModal();
    toast(body.kind === 'normal' ? ('已清除 ' + r.days + ' 天记录') : ('已录入 ' + r.days + ' 天不在岗'));
    loadAttendance();
  } catch (e) { toast(e.message, true); }
}
async function applyCoverSug(taskId, positionId) {
  if (!requireEditable(function () { applyCoverSug(taskId, positionId); })) return;
  const sel = document.getElementById('sug-' + positionId);
  if (!sel || !sel.value) { toast('请先选择顶班人员', true); return; }
  try {
    await post('/api/cover', {
      task_id: taskId, date: state.attendanceDate, position_id: positionId, person_id: Number(sel.value),
    });
    toast('顶班已安排');
    loadAttendance();
  } catch (e) { toast(e.message, true); }
}
async function revokeCover(taskId, positionId) {
  if (!requireEditable(function () { revokeCover(taskId, positionId); })) return;
  if (!confirm('撤销该岗位当天的顶班安排（由底班人员复岗）？')) return;
  try {
    await del('/api/cover?task_id=' + taskId + '&date=' + state.attendanceDate + '&position_id=' + positionId);
    toast('已撤销');
    loadAttendance();
  } catch (e) { toast(e.message, true); }
}

/* ================= 统计 ================= */
function statsRangeLabel() {
  if (state.statsYear === 0) return '全部年份';
  if (state.statsMonth) return state.statsYear + '年' + state.statsMonth + '月';
  return state.statsYear + '年';
}
function statsQuery() {
  let q = '?year=' + state.statsYear;
  if (state.statsYear !== 0 && state.statsMonth) q += '&month=' + state.statsMonth;
  return q;
}
function renderStats() {
  const el = $('#tab-stats');
  const cur = new Date().getFullYear();
  let yopts = '';
  [cur, cur - 1, cur - 2].forEach(function (v) {
    yopts += '<option value="' + v + '"' + (v === state.statsYear ? ' selected' : '') + '>' + v + '年</option>';
  });
  yopts += '<option value="0"' + (state.statsYear === 0 ? ' selected' : '') + '>全部</option>';
  const yearAll = state.statsYear === 0;
  let mopts = '<option value="0"' + (!yearAll && state.statsMonth === 0 ? ' selected' : '') + '>全部月份</option>';
  for (let m = 1; m <= 12; m++) {
    mopts += '<option value="' + m + '"' + (!yearAll && state.statsMonth === m ? ' selected' : '') + '>' + m + '月</option>';
  }
  el.innerHTML =
    '<div class="toolbar"><label>统计时间</label>' +
    '<select onchange="state.statsYear=Number(this.value); if(!state.statsYear){state.statsMonth=0;} else if(!state.statsMonth){state.statsMonth=new Date().getMonth()+1;} renderStats()">' + yopts + '</select>' +
    '<select ' + (yearAll ? 'disabled ' : '') + 'onchange="state.statsMonth=Number(this.value);renderStats()">' + mopts + '</select>' +
    '<span class="muted">范围：' + esc(statsRangeLabel()) + ' · 总分数 = ' + esc(weightHint()) + '</span>' +
    '<span class="spacer"></span>' +
    '<button class="btn" onclick="exportStatsXlsx()">导出 Excel</button>' +
    ((currentRole() === 'admin' || currentRole() === 'scheduler') ? '<button class="btn primary" onclick="exportMonthlyReport()">导出月报</button>' : '') +
    '</div>' +
    '<div id="stats-body"><div class="card">加载中…</div></div>';
  loadStats();
}
async function loadStats() {
  const box = $('#stats-body');
  if (!box) return;
  let data;
  try {
    data = await get('/api/stats' + statsQuery());
  } catch (e) {
    box.innerHTML = '<div class="card error-text">' + esc(e.message) + '</div>';
    return;
  }
  if (!data.length) {
    box.innerHTML = '<div class="card muted">暂无人员，请先在「人员名单」录入。</div>';
    return;
  }
  const kinds = attKindList();
  const labelCols = 2 + kinds.length;
  const byPerson = {};
  data.forEach(function (r) {
    const e = byPerson[r.person_id] || (byPerson[r.person_id] = { name: r.name, code: r.code, total: 0, count: 0 });
    e.total += r.total;
    e.count += r.count;
  });
  const top = Object.keys(byPerson).map(function (k) { return byPerson[k]; })
    .sort(function (a, b) { return b.total - a.total; }).slice(0, 10);
  const maxTotal = top.length ? Math.max(top[0].total, 1) : 1;
  const chart = top.length
    ? '<div class="card"><h3>总分数 Top 10</h3><div class="bars">' +
      top.map(function (x) {
        return '<div class="bar-row"><span class="bar-name">' + esc(x.name) + '</span>' +
          '<span class="bar-track"><span class="bar-fill" style="width:' + (x.total / maxTotal * 100).toFixed(1) + '%"></span></span>' +
          '<span class="bar-val">' + x.total.toFixed(1) + '</span></div>';
      }).join('') + '</div></div>'
    : '';
  const groups = [];
  const gindex = {};
  data.forEach(function (r) {
    const key = r.task_id;
    if (!(key in gindex)) {
      gindex[key] = groups.length;
      groups.push({ key: String(key), id: key, name: r.task_id ? (r.task_name || '（无名排班表）') : '未参与排班', roster: r.roster_name || '', rows: [] });
    }
    groups[gindex[key]].rows.push(r);
  });
  state.statsGroups = groups;
  state.statsKinds = kinds;
  state.statsLabelCols = labelCols;
  state.statsRendered = {};
  state.statsPage = {};
  const bigStats = data.length > 300;
  let h = '<div class="card"><table class="list"><thead><tr><th>姓名</th><th>工号</th>';
  kinds.forEach(function (k) { h += '<th class="num">' + esc(k.label) + '</th>'; });
  h += '<th class="num">工作日</th><th class="num">周末</th><th class="num">节假日</th>' +
    '<th class="num">总班次</th><th class="num">总分数</th><th>明细</th></tr></thead><tbody>';
  let gCount = 0, gTotal = 0, gWd = 0, gWe = 0, gHol = 0;
  const seen = {};
  groups.forEach(function (g) {
    if (!(g.key in state.statsClosed)) state.statsClosed[g.key] = bigStats;
    const closed = !!state.statsClosed[g.key];
    let subCount = 0, subTotal = 0, subWd = 0, subWe = 0, subHol = 0;
    g.rows.forEach(function (r) {
      seen[r.person_id] = 1;
      subCount += r.count;
      subTotal += r.total;
      subWd += (r.workday || 0);
      subWe += (r.weekend || 0);
      subHol += (r.holiday || 0);
    });
    g.subCount = subCount;
    g.subTotal = subTotal;
    g.subWd = subWd; g.subWe = subWe; g.subHol = subHol;
    h += '<tr class="group-row" id="gh-' + g.key + '" onclick="toggleStatsGroup(\'' + g.key + '\')"><td colspan="' + (labelCols + 6) + '">' +
      '<span class="chev" id="chev-' + g.key + '">' + (closed ? '▸' : '▾') + '</span>排班表：' + esc(g.name) +
      (g.id ? ' <span class="tag gray">名单：' + esc(g.roster) + '</span>' : '') +
      '（' + g.rows.length + '人）</td></tr>';
    if (closed) {
      state.statsRendered[g.key] = 0;
    } else {
      h += statsRowsHTML(g, kinds, labelCols);
      state.statsRendered[g.key] = 1;
    }
    gCount += subCount;
    gTotal += subTotal;
    gWd += subWd; gWe += subWe; gHol += subHol;
  });
  h += '</tbody><tfoot><tr class="total-row"><td colspan="' + labelCols + '">全员合计（' + Object.keys(seen).length + '人 · ' + groups.length + ' 个排班表）</td>' +
    '<td class="num">' + gWd + '</td><td class="num">' + gWe + '</td><td class="num">' + gHol + '</td>' +
    '<td class="num">' + gCount + '</td><td class="num">' + gTotal.toFixed(2) + '</td><td></td></tr></tfoot></table></div>';
  box.innerHTML = chart + h;
}
const STATS_PAGE_SIZE = 50;
function statsRowsHTML(g, kinds, labelCols) {
  const total = g.rows.length;
  const pages = Math.max(1, Math.ceil(total / STATS_PAGE_SIZE));
  let page = state.statsPage[g.key] || 0;
  if (page < 0) page = 0;
  if (page > pages - 1) page = pages - 1;
  state.statsPage[g.key] = page;
  const from = page * STATS_PAGE_SIZE;
  let h = '';
  g.rows.slice(from, from + STATS_PAGE_SIZE).forEach(function (r) {
    let kcells = '';
    kinds.forEach(function (k) { kcells += '<td class="num">' + (r[k.kind] || 0) + '</td>'; });
    h += '<tr class="gbody gbody-' + g.key + '"><td><b>' + esc(r.name) + '</b></td><td>' + esc(r.code) + '</td>' + kcells +
      '<td class="num">' + (r.workday || 0) + '</td><td class="num">' + (r.weekend || 0) + '</td><td class="num">' + (r.holiday || 0) + '</td>' +
      '<td class="num">' + r.count + '</td>' +
      '<td class="num"><b>' + r.total.toFixed(2) + '</b></td>' +
      '<td><button class="btn small" onclick="openDetail(' + r.person_id + ',' + g.id + ',\'' + esc(String(r.name).replace(/'/g, '')) + '\',\'' + esc(String(g.name).replace(/'/g, '')) + '\')">查看</button></td></tr>';
  });
  if (pages > 1) {
    h += '<tr class="gbody gbody-' + g.key + ' pager-row"><td colspan="' + (labelCols + 6) + '">' +
      '<button class="btn small" ' + (page === 0 ? 'disabled' : '') + ' onclick="statsGoto(\'' + g.key + '\',' + (page - 1) + ')">‹ 上一页</button>' +
      '<span class="muted" style="margin:0 12px">第 ' + (page + 1) + ' / ' + pages + ' 页 · 本页 ' +
      Math.min(STATS_PAGE_SIZE, total - from) + ' 人 · 共 ' + total + ' 人</span>' +
      '<button class="btn small" ' + (page >= pages - 1 ? 'disabled' : '') + ' onclick="statsGoto(\'' + g.key + '\',' + (page + 1) + ')">下一页 ›</button>' +
      '</td></tr>';
  }
  h += '<tr class="subtotal-row gbody gbody-' + g.key + '"><td colspan="' + labelCols + '">' + esc(g.name) + ' 小计</td>' +
    '<td class="num">' + (g.subWd || 0) + '</td><td class="num">' + (g.subWe || 0) + '</td><td class="num">' + (g.subHol || 0) + '</td>' +
    '<td class="num">' + g.subCount + '</td><td class="num">' + g.subTotal.toFixed(2) + '</td><td></td></tr>';
  return h;
}
function statsGoto(key, page) {
  state.statsPage[key] = page;
  const g = (state.statsGroups || []).filter(function (x) { return x.key === key; })[0];
  const gh = document.getElementById('gh-' + key);
  if (!g || !gh) return;
  document.querySelectorAll('.gbody-' + key).forEach(function (el) { el.remove(); });
  gh.insertAdjacentHTML('afterend', statsRowsHTML(g, state.statsKinds || [], state.statsLabelCols));
  state.statsRendered[key] = 1;
  state.statsClosed[key] = false;
  const chev = document.getElementById('chev-' + key);
  if (chev) chev.textContent = '▾';
}
function toggleStatsGroup(key) {
  const gh = document.getElementById('gh-' + key);
  if (!gh) return;
  const willClose = !state.statsClosed[key];
  if (!willClose && !state.statsRendered[key]) {
    const g = (state.statsGroups || []).filter(function (x) { return x.key === key; })[0];
    if (g) {
      gh.insertAdjacentHTML('afterend', statsRowsHTML(g, state.statsKinds || [], state.statsLabelCols));
      state.statsRendered[key] = 1;
    }
  }
  document.querySelectorAll('.gbody-' + key).forEach(function (el) {
    el.style.display = willClose ? 'none' : '';
  });
  state.statsClosed[key] = willClose;
  const chev = document.getElementById('chev-' + key);
  if (chev) chev.textContent = willClose ? '▸' : '▾';
}
async function openDetail(pid, taskId, name, taskName) {
  const title = '明细：' + name + (taskName ? '（' + taskName + '）' : '');
  openModal(title, '<div class="muted">加载中…</div>');
  try {
    const rows = await get('/api/stats/detail?person_id=' + pid + '&task_id=' + taskId + '&' + statsQuery().slice(1));
    let h = '';
    if (!rows.length) {
      h = '<div class="muted">该排班表在「' + esc(statsRangeLabel()) + '」范围内没有排班记录。</div>';
    } else {
      let total = 0, iCovered = 0, coveredForMe = 0, noCover = 0;
      const byKind = {};
      rows.forEach(function (r) {
        total += r.weight;
        const abnormal = r.kind !== 'normal';
        if (abnormal) byKind[r.kind_label] = (byKind[r.kind_label] || 0) + 1;
        if (r.is_cover) iCovered++;
        else if (r.covered_by && r.covered_by.length) coveredForMe++;
        else if (abnormal) noCover++;
      });
      const kindBits = Object.keys(byKind).map(function (k) { return k + ' ' + byKind[k]; }).join(' · ');
      h += '<div class="detail-summary">' +
        '<span class="chip">' + rows.length + ' 个班次</span>' +
        '<span class="chip">总分 ' + total.toFixed(2) + '</span>' +
        (kindBits ? '<span class="chip amber">' + esc(kindBits) + '</span>'
          : '<span class="chip green">全部正常</span>') +
        (coveredForMe ? '<span class="chip green">' + coveredForMe + ' 次有人给我顶班</span>' : '') +
        (noCover ? '<span class="chip red">' + noCover + ' 次无人顶班</span>' : '') +
        (iCovered ? '<span class="chip orange">我替他人顶班 ' + iCovered + ' 次</span>' : '') +
        '</div>';
      rows.forEach(function (r) {
        const abnormal = r.kind !== 'normal';
        const ktag = r.kind === 'normal' ? 'green' : kindTagClass(r.kind);
        let note = '';
        if (r.is_cover) {
          note = '<span class="tag orange">我顶了' + esc(r.cover_of_name || '他人') + '的班</span>';
        } else if (r.covered_by && r.covered_by.length) {
          note = '<span class="tag green">' + esc(r.covered_by.join('、')) + ' 给我顶班</span>';
        } else if (abnormal) {
          note = '<span class="tag red">无人顶班</span>';
        }
        h += '<div class="stats-detail-row"><span class="d">' + r.date + '</span><span class="w">' + esc(r.time) + '</span>' +
          '<span class="flex1">' + esc(r.task_name) + ' · ' + esc(r.position_name) + '</span>' +
          note +
          '<span class="tag ' + ktag + '">' + esc(r.kind_label) + '</span>' +
          (abnormal && r.reason ? '<span class="reason" title="' + esc(r.reason) + '">' + esc(r.reason) + '</span>' : '') +
          '<span class="muted">' + r.weight + ' 分</span></div>';
      });
      h += '<div class="stats-detail-row" style="border-top:2px solid var(--line)"><b>合计：' + total.toFixed(2) +
        ' 分（' + rows.length + ' 个班次 = ' + esc(weightHint()) + '）</b></div>';
    }
    openModal(title, h, { wide: true });
  } catch (e) {
    openModal(title, '<div class="error-text">' + esc(e.message) + '</div>');
  }
}

/* ================= 启动 ================= */
async function init() {
  try {
    await loadMeta();
    await loadRosters();
    await loadTasks();
    await loadScenarios();
    await initAuth();
    renderTab('tasks');
  } catch (e) {
    toast('初始化失败：' + e.message, true);
  }
}
document.querySelectorAll('#nav button').forEach(function (b) {
  b.addEventListener('click', function () { renderTab(b.dataset.tab); });
});
applyTheme();
if (window.matchMedia) {
  const mq = window.matchMedia('(prefers-color-scheme: dark)');
  const onSysTheme = function () { if (themeMode() === 'system') applyTheme(); };
  if (mq.addEventListener) mq.addEventListener('change', onSysTheme);
  else if (mq.addListener) mq.addListener(onSysTheme);
}
init();
