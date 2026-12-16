const NS = window.ONESOFT;
const STORE_KEY = 'onesoft.demo.v1';
const SAMPLE_VIDEO = 'https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4';

const ICONS = {
  home: '<path d="M3 10.8 12 3l9 7.8"/><path d="M5 9.5V20a1 1 0 0 0 1 1h4.5v-6h3v6H18a1 1 0 0 0 1-1V9.5"/>',
  grid: '<rect x="3.5" y="3.5" width="7" height="7" rx="2"/><rect x="13.5" y="3.5" width="7" height="7" rx="2"/><rect x="3.5" y="13.5" width="7" height="7" rx="2"/><rect x="13.5" y="13.5" width="7" height="7" rx="2"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.2-4.2"/>',
  store: '<path d="M4 9.5 5.4 4h13.2L20 9.5"/><path d="M4 9.5a2.6 2.6 0 0 0 5.3 0 2.6 2.6 0 0 0 5.4 0 2.6 2.6 0 0 0 5.3 0"/><path d="M5.5 12.5V20h13v-7.5"/>',
  image: '<rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="8.5" cy="9.5" r="1.6"/><path d="m21 15.5-4.8-4.8L5.5 20"/>',
  doc: '<path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4"/><path d="M10 12h5M10 16h5"/>',
  video: '<rect x="3" y="5" width="13" height="14" rx="3"/><path d="m16 10 5-3v10l-5-3z"/>',
  zip: '<path d="M4 7a2 2 0 0 1 2-2h4l2 2h6a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"/><path d="M12 9v2M12 13v2M12 17v1"/>',
  download: '<path d="M12 3v12"/><path d="m7 10 5 5 5-5"/><path d="M4 19h16"/>',
  pen: '<path d="M4 20l1-4L16.5 4.5a2.1 2.1 0 0 1 3 3L8 19z"/><path d="m14.5 6.5 3 3"/>',
  swap: '<path d="M4 8h13"/><path d="m13 4 4 4-4 4"/><path d="M20 16H7"/><path d="m11 12-4 4 4 4"/>',
  music: '<path d="M9 18V5l10-2v13"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="16.5" cy="16" r="2.5"/>',
  board: '<path d="M4 20c1-6 5-15 13-16 2 4-4 9-9 12"/><circle cx="6" cy="18" r="1.5"/>',
  hash: '<path d="M5 9h14M5 15h14M10 3 8 21M16 3l-2 18"/>',
  pdf: '<path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4"/><path d="M9.5 13h5M9.5 16.5h3.5"/>',
  wifi: '<path d="M3 9a14 14 0 0 1 18 0"/><path d="M6 12.5a9 9 0 0 1 12 0"/><path d="M9 16a4 4 0 0 1 6 0"/><circle cx="12" cy="19" r="1"/>',
  clip: '<rect x="8" y="3" width="8" height="4" rx="1.5"/><path d="M8 5H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-2"/><path d="M8.5 11h7M8.5 15h5"/>',
  pie: '<path d="M12 3a9 9 0 1 0 9 9h-9z"/><path d="M15 3.5A9 9 0 0 1 20.5 9H15z"/>',
  spark: '<path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"/><path d="M19 15l.8 2.2L22 18l-2.2.8L19 21l-.8-2.2L16 18l2.2-.8z"/>',
  check: '<path d="m4.5 12.5 5 5 10-11"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  x: '<path d="m6 6 12 12M18 6 6 18"/>',
  trash: '<path d="M4 7h16"/><path d="M9 7V4.5h6V7"/><path d="M6.5 7l1 13h9l1-13"/>',
  play: '<path d="M8 5.5v13l11-6.5z" fill="currentColor" stroke="none"/>',
  pause: '<rect x="6.5" y="5" width="4" height="14" rx="1" fill="currentColor" stroke="none"/><rect x="13.5" y="5" width="4" height="14" rx="1" fill="currentColor" stroke="none"/>',
  left: '<path d="m14.5 5-7 7 7 7"/>',
  right: '<path d="m9.5 5 7 7-7 7"/>',
  rotate: '<path d="M20 12a8 8 0 1 1-2.6-5.9"/><path d="M20 4v5h-5"/>',
  zoomIn: '<circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.2-4.2M8 11h6M11 8v6"/>',
  zoomOut: '<circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.2-4.2M8 11h6"/>',
  upload: '<path d="M12 16V4"/><path d="m7 9 5-5 5 5"/><path d="M4 20h16"/>',
  save: '<path d="M5 3h11l3 3v15H5z"/><path d="M8 3v6h8V3"/><rect x="8" y="14" width="8" height="7" rx="1"/>',
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  file: '<path d="M7 3h7l4 4v14H7z"/><path d="M14 3v4h4"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  bolt: '<path d="M13 3 5 13.5h6L10 21l8-10.5h-6z"/>',
  volume: '<path d="M4 9.5h4l5-4v13l-5-4H4z"/><path d="M16.5 9a4.5 4.5 0 0 1 0 6"/>',
  maximize: '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  arrowRight: '<path d="M4 12h15"/><path d="m14 7 5 5-5 5"/>',
  box: '<path d="M4 8.5 12 4l8 4.5v7L12 20l-8-4.5z"/><path d="M4 8.5 12 13l8-4.5M12 13v7"/>'
};

function icon(name, size = 20) {
  return `<svg class="ic" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICONS[name] || ''}</svg>`;
}
function esc(s) {
  return String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}
function fmtSize(mb) {
  return mb >= 1024 ? (mb / 1024).toFixed(1) + ' GB' : mb.toFixed(mb < 10 ? 1 : 0) + ' MB';
}

/* ---------- state ---------- */
function defaultState() {
  return {
    installed: NS.plugins.filter(p => p.preinstalled).map(p => p.id),
    editorText: NS.sampleNote,
    recent: []
  };
}
function loadState() {
  const base = defaultState();
  try {
    const raw = localStorage.getItem(STORE_KEY);
    if (!raw) return base;
    const saved = JSON.parse(raw);
    return Object.assign(base, saved);
  } catch (e) { return base; }
}
let state = loadState();
function saveState() {
  try { localStorage.setItem(STORE_KEY, JSON.stringify(state)); } catch (e) { /* ignore */ }
}
function pluginById(id) { return NS.plugins.find(p => p.id === id); }
function installedPlugins() {
  return NS.plugins.filter(p => state.installed.includes(p.id));
}

/* ---------- routing ---------- */
let route = { name: 'home' };
let cleanups = [];
let marketFilter = { q: '', cat: 'all' };

function runCleanups() {
  cleanups.forEach(fn => { try { fn(); } catch (e) { /* ignore */ } });
  cleanups = [];
}
function onCleanup(fn) { cleanups.push(fn); }

function navigate(next) {
  runCleanups();
  route = next;
  if (next.name === 'plugin') {
    const p = pluginById(next.id);
    if (p) {
      state.recent = [p.id].concat(state.recent.filter(x => x !== p.id)).slice(0, 6);
      saveState();
    }
  }
  render();
  document.getElementById('stage').scrollTop = 0;
}

/* ---------- toast ---------- */
function toast(msg, kind = 'ok') {
  const box = document.getElementById('toasts');
  const el = document.createElement('div');
  el.className = 'toast ' + kind;
  el.innerHTML = `<span class="toast-dot"></span><span>${esc(msg)}</span>`;
  box.appendChild(el);
  setTimeout(() => { el.classList.add('out'); setTimeout(() => el.remove(), 260); }, 2400);
}

/* ---------- install / uninstall ---------- */
function installPlugin(id) {
  const p = pluginById(id);
  if (!p || p.status === 'soon' || state.installed.includes(id)) return;
  state.installed.push(id);
  saveState();
  toast(`已安装「${p.name}」，可从左侧打开`);
  render();
}
function uninstallPlugin(id) {
  const p = pluginById(id);
  if (!p) return;
  state.installed = state.installed.filter(x => x !== id);
  saveState();
  toast(`已卸载「${p.name}」`);
  if (route.name === 'plugin' && route.id === id) route = { name: 'market' };
  render();
}

/* ---------- sidebar / crumb ---------- */
function renderChrome() {
  document.getElementById('brandMark').innerHTML = icon('box', 18);
  document.getElementById('railSearchIcon').innerHTML = icon('search', 15);
  document.getElementById('topbarSearchIcon').innerHTML = icon('search', 16);
  document.getElementById('paletteSearchIcon').innerHTML = icon('search', 18);

  const nav = document.getElementById('nav');
  const readyCount = NS.plugins.filter(p => p.status === 'ready' && !state.installed.includes(p.id)).length;
  let html = '';
  html += navItem({ active: route.name === 'home', icon: 'home', label: '工作台', act: 'home' });
  html += `<div class="nav-sec-title">已安装 · ${state.installed.length}</div>`;
  html += installedPlugins().map(p => navItem({
    active: route.name === 'plugin' && route.id === p.id,
    icon: p.icon, color: p.color, label: p.name, act: 'plugin:' + p.id
  })).join('');
  html += `<div class="nav-sec-title">发现</div>`;
  html += navItem({ active: route.name === 'market', icon: 'store', label: '插件市场', act: 'market', badge: readyCount || '' });
  html += navItem({ active: route.name === 'dev', icon: 'file', label: '插件声明 · SDK', act: 'dev' });
  nav.innerHTML = html;

  nav.querySelectorAll('[data-act]').forEach(btn => {
    btn.addEventListener('click', () => {
      const act = btn.getAttribute('data-act');
      if (act === 'home') navigate({ name: 'home' });
      else if (act === 'market') navigate({ name: 'market' });
      else if (act === 'dev') navigate({ name: 'dev' });
      else if (act.startsWith('plugin:')) navigate({ name: 'plugin', id: act.slice(7) });
    });
  });

  const crumb = document.getElementById('crumb');
  if (route.name === 'home') crumb.innerHTML = `<span class="crumb-cur">工作台</span>`;
  else if (route.name === 'market') crumb.innerHTML = `<span class="crumb-cur">插件市场</span>`;
  else if (route.name === 'dev') crumb.innerHTML = `<span class="crumb-cur">插件声明 · SDK</span>`;
  else if (route.name === 'plugin') {
    const p = pluginById(route.id);
    crumb.innerHTML = `<span class="crumb-link" id="crumbBack">工作台</span><span class="crumb-sep">/</span><span class="crumb-cur">${p ? esc(p.name) : ''}</span>`;
    const back = document.getElementById('crumbBack');
    if (back) back.addEventListener('click', () => navigate({ name: 'home' }));
  }
}
function navItem(o) {
  const badge = o.badge ? `<span class="nav-badge">${o.badge}</span>` : '';
  const icWrap = o.color
    ? `<span class="nav-ic tinted" style="--pc:${o.color};background:color-mix(in srgb, ${o.color} 22%, transparent)">${icon(o.icon, 14)}</span>`
    : `<span class="nav-ic">${icon(o.icon, 17)}</span>`;
  return `<button class="nav-item ${o.active ? 'active' : ''}" data-act="${o.act}" type="button">${icWrap}<span class="nav-label">${esc(o.label)}</span>${badge}</button>`;
}

/* ---------- render root ---------- */
function render() {
  renderChrome();
  const stage = document.getElementById('stage');
  if (route.name === 'home') { stage.innerHTML = homeHTML(); mountHome(stage); }
  else if (route.name === 'market') renderMarket(stage);
  else if (route.name === 'dev') renderDev(stage);
  else if (route.name === 'plugin') renderPluginView(stage);
}

/* ---------- home ---------- */
function homeHTML() {
  const installed = installedPlugins();
  const remaining = NS.plugins.filter(p => p.status === 'ready' && !state.installed.includes(p.id));
  const recent = state.recent.map(pluginById).filter(p => p && state.installed.includes(p.id))
    .concat(installed.filter(p => !state.recent.includes(p.id))).slice(0, 4);
  const heroTiles = installed.slice(0, 4).map((p, i) =>
    `<span class="float-tile t${i + 1}" style="--pc:${p.color}">${icon(p.icon, 22)}</span>`).join('');

  return `
  <div class="view home-view">
    <section class="hero">
      <div class="hero-copy">
        <span class="eyebrow">${icon('spark', 14)} 一个入口，装下所有小工具</span>
        <h1>把臃肿的软件，<br>收进一个轻桌面。</h1>
        <p>看图、读文档、播视频、解压、下载、记事、搜软件——都在同一个地方完成。用不到的插件不装，装上的随时可卸。</p>
        <div class="hero-actions">
          <button class="btn btn-primary" data-open="market" type="button">逛插件市场 ${icon('arrowRight', 16)}</button>
          <button class="btn btn-ghost" data-open="palette" type="button">${icon('search', 16)} Ctrl K 全局搜索</button>
        </div>
      </div>
      <div class="hero-art" aria-hidden="true">
        <div class="orb orb-a"></div>
        <div class="orb orb-b"></div>
        <div class="art-window">
          <div class="art-window-bar"><i></i><i></i><i></i></div>
          <div class="art-window-body">
            ${installed.slice(0, 6).map(p => `<span class="art-tile" style="--pc:${p.color}">${icon(p.icon, 20)}</span>`).join('')}
          </div>
        </div>
        <div class="float-tiles">${heroTiles}</div>
      </div>
    </section>

    <section class="stat-row">
      <div class="stat-card"><span class="stat-ic blue">${icon('grid', 18)}</span><div><b>${installed.length}</b><span>已启用应用</span></div></div>
      <div class="stat-card"><span class="stat-ic green">${icon('store', 18)}</span><div><b>${remaining.length}</b><span>市场可装插件</span></div></div>
      <div class="stat-card"><span class="stat-ic amber">${icon('bolt', 18)}</span><div><b>1</b><span>统一窗口 · 无需切换</span></div></div>
    </section>

    <section class="home-sec">
      <div class="sec-head">
        <h2>我的应用</h2>
        <button class="link-btn" data-open="market" type="button">+ 添加插件</button>
      </div>
      <div class="app-grid">
        ${recent.map(p => `
          <button class="app-card" data-launch="${p.id}" type="button">
            <span class="ptile" style="--pc:${p.color}">${icon(p.icon, 22)}</span>
            <span class="app-card-txt"><b>${esc(p.name)}</b><span>${p.id === 'focus' ? '声明式插件示例' : catName(p.cat) + ' · v' + p.version}</span></span>
            ${icon('arrowRight', 16)}
          </button>`).join('')}
        <button class="app-card dashed" data-open="market" type="button">
          <span class="ptile ghost">${icon('plus', 22)}</span>
          <span class="app-card-txt"><b>安装更多插件</b><span>按需取用，不占空间</span></span>
        </button>
      </div>
    </section>

    <section class="home-sec">
      <div class="sec-head"><h2>为你推荐</h2><span class="sec-sub">来自插件市场</span></div>
      <div class="rec-grid">
        ${remaining.slice(0, 3).map(p => `
          <article class="rec-card">
            <div class="rec-top">
              <span class="ptile" style="--pc:${p.color}">${icon(p.icon, 20)}</span>
              <div><b>${esc(p.name)}</b><span>${catName(p.cat)} · ${p.size}</span></div>
            </div>
            <p>${esc(p.desc)}</p>
            <button class="btn btn-soft btn-sm" data-install="${p.id}" type="button">${icon('plus', 15)} 安装</button>
          </article>`).join('')}
      </div>
    </section>
  </div>`;
}
function mountHome(root) {
  root.querySelectorAll('[data-open]').forEach(el => {
    el.addEventListener('click', () => {
      const v = el.getAttribute('data-open');
      if (v === 'market') navigate({ name: 'market' });
      else if (v === 'palette') openPalette();
    });
  });
  root.querySelectorAll('[data-launch]').forEach(el => {
    el.addEventListener('click', () => navigate({ name: 'plugin', id: el.getAttribute('data-launch') }));
  });
  bindInstallButtons(root);
}
function catName(id) {
  const c = NS.categories.find(x => x.id === id);
  return c ? c.name : id;
}

/* ---------- market ---------- */
function renderMarket(stage) {
  stage.innerHTML = `
  <div class="view market-view">
    <header class="market-head">
      <div>
        <h1>插件市场</h1>
        <p>只装你用得上的那一小块，其余的一概不占地方。</p>
      </div>
      <div class="market-search">
        ${icon('search', 16)}
        <input id="marketQ" type="text" placeholder="搜索插件…" value="${esc(marketFilter.q)}" />
      </div>
    </header>
    <div class="chips" id="marketChips"></div>
    <div class="plugin-grid" id="marketGrid"></div>
  </div>`;

  paintChips();
  paintMarketGrid();

  const input = document.getElementById('marketQ');
  input.addEventListener('input', () => { marketFilter.q = input.value.trim(); paintMarketGrid(); });
  document.getElementById('marketChips').addEventListener('click', e => {
    const chip = e.target.closest('[data-cat]');
    if (!chip) return;
    marketFilter.cat = chip.getAttribute('data-cat');
    paintChips();
    paintMarketGrid();
  });
}
function paintChips() {
  const box = document.getElementById('marketChips');
  if (!box) return;
  box.innerHTML = NS.categories.map(c => {
    const n = c.id === 'all' ? NS.plugins.length : NS.plugins.filter(p => p.cat === c.id).length;
    return `<button class="chip ${marketFilter.cat === c.id ? 'active' : ''}" data-cat="${c.id}" type="button">${c.name}<span>${n}</span></button>`;
  }).join('');
}
function paintMarketGrid() {
  const grid = document.getElementById('marketGrid');
  if (!grid) return;
  const q = marketFilter.q.toLowerCase();
  const list = NS.plugins.filter(p => {
    if (marketFilter.cat !== 'all' && p.cat !== marketFilter.cat) return false;
    if (q && !(p.name + p.desc).toLowerCase().includes(q)) return false;
    return true;
  });
  if (!list.length) {
    grid.innerHTML = `<div class="empty-state"><span class="empty-ic">${icon('search', 26)}</span><b>没有找到匹配的插件</b><span>换个关键词试试</span></div>`;
    return;
  }
  grid.innerHTML = list.map(pluginCardHTML).join('');
  bindInstallButtons(grid);
  grid.querySelectorAll('[data-open-plugin]').forEach(el => {
    el.addEventListener('click', () => navigate({ name: 'plugin', id: el.getAttribute('data-open-plugin') }));
  });
  grid.querySelectorAll('[data-uninstall]').forEach(el => {
    el.addEventListener('click', () => uninstallPlugin(el.getAttribute('data-uninstall')));
  });
}
function pluginCardHTML(p) {
  const installed = state.installed.includes(p.id);
  const soon = p.status === 'soon';
  let foot;
  if (soon) {
    foot = `<span class="soon-tag">规划中</span><button class="btn btn-disabled btn-sm" type="button" disabled>即将上线</button>`;
  } else if (installed) {
    foot = `<span class="installed-tag">${icon('check', 14)} 已安装</span>
      <span class="card-actions">
        <button class="btn btn-soft btn-sm" data-open-plugin="${p.id}" type="button">打开</button>
        <button class="icon-btn" data-uninstall="${p.id}" title="卸载" type="button">${icon('trash', 15)}</button>
      </span>`;
  } else {
    foot = `<span class="cat-tag">${p.catLabel || catName(p.cat)}</span>
      <button class="btn btn-primary btn-sm" data-install="${p.id}" type="button">${icon('plus', 15)} 安装</button>`;
  }
  return `
  <article class="pcard ${soon ? 'soon' : ''}">
    <div class="pcard-top">
      <span class="ptile lg" style="--pc:${p.color}">${icon(p.icon, 24)}</span>
      <div class="pcard-title">
        <h3>${esc(p.name)} <span class="ver">v${p.version}</span></h3>
        <span class="pcard-meta">${p.size === '—' ? '敬请期待' : p.size}</span>
      </div>
    </div>
    <p class="pcard-desc">${esc(p.desc)}</p>
    <div class="pcard-foot">${foot}</div>
  </article>`;
}
function bindInstallButtons(root) {
  root.querySelectorAll('[data-install]').forEach(el => {
    el.addEventListener('click', () => {
      const id = el.getAttribute('data-install');
      if (el.dataset.busy) return;
      el.dataset.busy = '1';
      el.innerHTML = '<span class="spinner"></span> 安装中';
      setTimeout(() => installPlugin(id), 420);
    });
  });
}

/* ---------- plugin host ---------- */
function renderPluginView(stage) {
  const p = pluginById(route.id);
  if (!p) { stage.innerHTML = `<div class="empty-state"><b>插件不存在</b></div>`; return; }
  if (!state.installed.includes(p.id)) {
    stage.innerHTML = `
      <div class="view">
        <div class="locked-card">
          <span class="ptile xl" style="--pc:${p.color}">${icon(p.icon, 30)}</span>
          <h2>${esc(p.name)} 还没有安装</h2>
          <p>${esc(p.desc)}</p>
          <button class="btn btn-primary" data-install="${p.id}" type="button">${icon('plus', 16)} 安装插件</button>
        </div>
      </div>`;
    bindInstallButtons(stage);
    return;
  }
  stage.innerHTML = `
    <div class="view plugin-view">
      <header class="p-head">
        <span class="ptile xl" style="--pc:${p.color}">${icon(p.icon, 28)}</span>
        <div class="p-head-txt">
          <h1>${esc(p.name)}</h1>
          <p>${esc(p.desc)}</p>
        </div>
        <span class="p-head-tag">v${p.version} · ${catName(p.cat)}</span>
      </header>
      <div class="p-body" id="pluginBody"></div>
    </div>`;
  const body = document.getElementById('pluginBody');
  const mount = PLUGIN_MOUNTS[p.id];
  if (mount) mount(body, p);
  else body.innerHTML = `<div class="empty-state"><b>演示视图建设中</b></div>`;
}

/* ---------- plugin: image viewer ---------- */
function mountImage(root) {
  const list = NS.images.map(x => Object.assign({}, x));
  let idx = 0, zoom = 1, rot = 0;

  root.innerHTML = `
    <div class="panel imv">
      <div class="toolbar">
        <div class="tb-group">
          <button class="icon-btn" data-act="prev" title="上一张" type="button">${icon('left', 18)}</button>
          <button class="icon-btn" data-act="next" title="下一张" type="button">${icon('right', 18)}</button>
        </div>
        <div class="tb-group">
          <button class="icon-btn" data-act="zoomOut" title="缩小" type="button">${icon('zoomOut', 18)}</button>
          <span class="zoom-val" id="imvZoom">100%</span>
          <button class="icon-btn" data-act="zoomIn" title="放大" type="button">${icon('zoomIn', 18)}</button>
          <button class="icon-btn" data-act="rotate" title="旋转" type="button">${icon('rotate', 18)}</button>
          <button class="icon-btn text" data-act="fit" type="button">适应</button>
        </div>
        <div class="tb-spacer"></div>
        <span class="demo-tag">示例图库</span>
        <label class="btn btn-soft btn-sm">${icon('upload', 15)} 打开本地图片<input type="file" accept="image/*" hidden id="imvFile"></label>
      </div>
      <div class="imv-stage" id="imvStage"><img id="imvImg" alt="" draggable="false" /></div>
      <div class="imv-meta">
        <span id="imvName" class="strong"></span>
        <span id="imvDim"></span>
        <span id="imvSize"></span>
        <span class="imv-count" id="imvCount"></span>
      </div>
      <div class="imv-thumbs" id="imvThumbs"></div>
    </div>`;

  const img = document.getElementById('imvImg');
  function paint() {
    const cur = list[idx];
    img.src = cur.src;
    img.alt = cur.label || cur.name;
    img.style.transform = `rotate(${rot}deg) scale(${zoom})`;
    document.getElementById('imvZoom').textContent = Math.round(zoom * 100) + '%';
    document.getElementById('imvName').textContent = cur.name;
    document.getElementById('imvDim').textContent = `${cur.w} × ${cur.h}`;
    document.getElementById('imvSize').textContent = cur.size;
    document.getElementById('imvCount').textContent = `${idx + 1} / ${list.length}`;
    document.getElementById('imvThumbs').innerHTML = list.map((it, i) =>
      `<button class="imv-thumb ${i === idx ? 'active' : ''}" data-thumb="${i}" type="button" title="${esc(it.label || it.name)}"><img src="${it.src}" alt="" /></button>`).join('');
  }
  function step(delta) { idx = (idx + delta + list.length) % list.length; zoom = 1; rot = 0; paint(); }

  root.querySelector('.toolbar').addEventListener('click', e => {
    const btn = e.target.closest('[data-act]');
    if (!btn) return;
    const act = btn.getAttribute('data-act');
    if (act === 'prev') step(-1);
    else if (act === 'next') step(1);
    else if (act === 'zoomIn') { zoom = Math.min(4, +(zoom + 0.25).toFixed(2)); paint(); }
    else if (act === 'zoomOut') { zoom = Math.max(0.25, +(zoom - 0.25).toFixed(2)); paint(); }
    else if (act === 'rotate') { rot = (rot + 90) % 360; paint(); }
    else if (act === 'fit') { zoom = 1; rot = 0; paint(); }
  });
  document.getElementById('imvThumbs').addEventListener('click', e => {
    const t = e.target.closest('[data-thumb]');
    if (!t) return;
    idx = +t.getAttribute('data-thumb'); zoom = 1; rot = 0; paint();
  });
  img.addEventListener('dblclick', () => { zoom = zoom > 1 ? 1 : 2; paint(); });
  document.getElementById('imvFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    const url = URL.createObjectURL(f);
    onCleanup(() => URL.revokeObjectURL(url));
    const probe = new Image();
    probe.onload = () => {
      list.push({ name: f.name, label: f.name, src: url, w: probe.naturalWidth, h: probe.naturalHeight, size: fmtSize(f.size / 1048576) });
      idx = list.length - 1; zoom = 1; rot = 0; paint();
      toast('已打开本地图片：' + f.name);
    };
    probe.src = url;
  });

  paint();
}

/* ---------- plugin: office viewer ---------- */
function mountOffice(root) {
  let tab = 'doc';
  let slide = 0;
  let localDoc = null;
  const slides = [
    { title: 'OneSoft 轻量化办公方案', sub: '一个入口，装下所有小工具', bullets: ['按需安装的插件化架构', '查看 / 编辑 / 播放 / 解压一体', '本地优先，不强制上云'], theme: 'a' },
    { title: '为什么是现在', sub: '软件越来越重，需求却越来越碎', bullets: ['单个小需求对应一整套软件', '80% 的时间只用到 10% 的功能', '电脑越来越臃肿，启动越来越慢'], theme: 'b' },
    { title: '产品原则', sub: '轻、快、可拔插', bullets: ['用不到的不装', '装上的都能用', '卸载后不留痕'], theme: 'c' }
  ];
  const sheetRows = [
    ['任务', '负责人', '状态', '进度', '截止'],
    ['插件市场首页', '林溪', '已完成', '100%', '12-08'],
    ['图像查看器交互', '周野', '进行中', '72%', '12-18'],
    ['文本编辑器保存', '林溪', '进行中', '55%', '12-20'],
    ['压缩包预览沙盒', '陈默', '待开始', '0%', '12-24'],
    ['全局搜索入口', '周野', '已完成', '100%', '12-12']
  ];

  root.innerHTML = `
    <div class="office">
      <aside class="office-tabs">
        <button class="office-tab ${tab === 'doc' ? 'active' : ''}" data-tab="doc" type="button">${icon('doc', 17)} 文字</button>
        <button class="office-tab ${tab === 'sheet' ? 'active' : ''}" data-tab="sheet" type="button">${icon('grid', 17)} 表格</button>
        <button class="office-tab ${tab === 'deck' ? 'active' : ''}" data-tab="deck" type="button">${icon('video', 17)} 演示</button>
        <div class="office-tab-spacer"></div>
        <label class="office-open">${icon('upload', 15)} 打开本地文本<input type="file" accept=".txt,.md,.csv,.json,.xml" hidden id="officeFile"></label>
        <span class="demo-tag">样例文档</span>
      </aside>
      <section class="office-body" id="officeBody"></section>
    </div>`;

  function paint() {
    root.querySelectorAll('.office-tab').forEach(b => b.classList.toggle('active', b.getAttribute('data-tab') === tab));
    const body = document.getElementById('officeBody');
    if (tab === 'doc') {
      if (localDoc) {
        body.innerHTML = `<div class="paper"><div class="paper-top"><span class="demo-tag">本地文件</span><span>${esc(localDoc.name)}</span></div><pre class="paper-pre">${esc(localDoc.text)}</pre></div>`;
      } else {
        body.innerHTML = `
        <div class="paper">
          <div class="paper-top"><span class="demo-tag">示例 · 文字文档</span><span>约 1 页 · 420 字</span></div>
          <h1>OneSoft 轻量化办公方案说明</h1>
          <p class="paper-meta">文档编号 OS-2026-001 · 版本 v0.1 · 2026-12-16</p>
          <h2>一、背景</h2>
          <p>日常办公里，我们常常只是为了看一份文档、改一段文字，就不得不安装一整套体积庞大的办公套件。软件越装越多，电脑越来越臃肿，真正用到的功能却屈指可数。</p>
          <h2>二、方案</h2>
          <p>OneSoft 将高频小工具拆分为独立插件：查看、播放、编辑、解压、下载与搜索各司其职，共用一个轻量入口。用户按需安装，用完即卸。</p>
          <ul>
            <li>统一入口：工作台集中管理所有已安装插件</li>
            <li>插件市场：一键安装、卸载，不占多余空间</li>
            <li>本地优先：文档解析与转换在本地完成</li>
          </ul>
          <h2>三、预期收益</h2>
          <table class="paper-table">
            <thead><tr><th>指标</th><th>现状</th><th>目标</th></tr></thead>
            <tbody>
              <tr><td>常驻软件数量</td><td>9 个</td><td>1 个入口 + 按需插件</td></tr>
              <tr><td>装完即用时间</td><td>约 25 分钟</td><td>小于 1 分钟</td></tr>
              <tr><td>磁盘占用</td><td>约 2.6 GB</td><td>按需安装，可低至 40 MB</td></tr>
            </tbody>
          </table>
        </div>`;
      }
    } else if (tab === 'sheet') {
      body.innerHTML = `
      <div class="sheet-wrap">
        <div class="sheet-top"><span class="demo-tag">示例 · 电子表格</span><span>产品迭代排期.xlsx</span></div>
        <div class="sheet-scroll">
          <table class="sheet">
            <thead><tr><th class="corner"></th>${['A', 'B', 'C', 'D', 'E'].map(c => `<th>${c}</th>`).join('')}</tr></thead>
            <tbody>${sheetRows.map((row, r) => `<tr><th class="row-num">${r + 1}</th>${row.map((cell, c) => `<td class="${r === 0 ? 'head-cell' : ''} ${c === 2 && r > 0 ? 'status-cell' : ''}">${esc(cell)}</td>`).join('')}</tr>`).join('')}</tbody>
          </table>
        </div>
      </div>`;
    } else {
      const s = slides[slide];
      body.innerHTML = `
      <div class="deck-wrap">
        <div class="deck-top"><span class="demo-tag">示例 · 演示文稿</span><span>${slide + 1} / ${slides.length}</span></div>
        <div class="slide theme-${s.theme}">
          <span class="slide-kicker">ONEOFT · 产品方案</span>
          <h1>${esc(s.title)}</h1>
          <p class="slide-sub">${esc(s.sub)}</p>
          <ul>${s.bullets.map(b => `<li>${esc(b)}</li>`).join('')}</ul>
        </div>
        <div class="deck-ctrl">
          <button class="icon-btn" data-slide="-1" type="button">${icon('left', 18)}</button>
          <div class="dots">${slides.map((_, i) => `<span class="dot ${i === slide ? 'active' : ''}"></span>`).join('')}</div>
          <button class="icon-btn" data-slide="1" type="button">${icon('right', 18)}</button>
        </div>
      </div>`;
    }
  }

  root.querySelector('.office-tabs').addEventListener('click', e => {
    const btn = e.target.closest('[data-tab]');
    if (!btn) return;
    tab = btn.getAttribute('data-tab');
    paint();
  });
  root.querySelector('.office-body').addEventListener('click', e => {
    const btn = e.target.closest('[data-slide]');
    if (!btn) return;
    slide = (slide + +btn.getAttribute('data-slide') + slides.length) % slides.length;
    paint();
  });
  document.getElementById('officeFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    const reader = new FileReader();
    reader.onload = () => { localDoc = { name: f.name, text: String(reader.result).slice(0, 20000) }; tab = 'doc'; paint(); toast('已打开本地文本：' + f.name); };
    reader.readAsText(f);
  });

  paint();
}

/* ---------- plugin: video ---------- */
function mountVideo(root) {
  root.innerHTML = `
    <div class="panel media-panel">
      <div class="vp" id="vpWrap">
        <video id="vpVideo" playsinline preload="metadata"></video>
        <div class="vp-overlay" id="vpOverlay">
          <button class="vp-big" data-vp="toggle" type="button">${icon('play', 30)}</button>
          <p class="vp-msg" id="vpMsg">正在加载示例视频…</p>
        </div>
        <div class="vp-controls">
          <button class="vp-btn" data-vp="toggle" type="button" id="vpPlay">${icon('play', 18)}</button>
          <span class="vp-time" id="vpCur">0:00</span>
          <input class="vp-seek" id="vpSeek" type="range" min="0" max="1000" value="0" />
          <span class="vp-time" id="vpDur">0:00</span>
          <button class="vp-btn" data-vp="speed" type="button" id="vpSpeed">1×</button>
          <button class="vp-btn" data-vp="mute" type="button" id="vpMute">${icon('volume', 18)}</button>
          <button class="vp-btn" data-vp="full" type="button">${icon('maximize', 17)}</button>
        </div>
      </div>
      <div class="media-foot">
        <span class="demo-tag">演示片源：CodePen 公共示例视频</span>
        <label class="btn btn-soft btn-sm">${icon('upload', 15)} 打开本地视频<input type="file" accept="video/*" hidden id="vpFile"></label>
      </div>
    </div>`;

  const video = document.getElementById('vpVideo');
  const overlay = document.getElementById('vpOverlay');
  const msg = document.getElementById('vpMsg');
  const seek = document.getElementById('vpSeek');
  const cur = document.getElementById('vpCur');
  const dur = document.getElementById('vpDur');
  const playBtn = document.getElementById('vpPlay');
  const speedBtn = document.getElementById('vpSpeed');
  const speeds = [1, 1.25, 1.5, 2];
  let speedIdx = 0;
  let localUrl = null;

  function fmtTime(t) {
    if (!isFinite(t)) return '0:00';
    const m = Math.floor(t / 60), s = Math.floor(t % 60);
    return m + ':' + String(s).padStart(2, '0');
  }
  function syncPlayIcon() { playBtn.innerHTML = icon(video.paused ? 'play' : 'pause', 18); }
  function togglePlay() {
    if (video.paused) video.play().catch(() => { });
    else video.pause();
  }
  video.addEventListener('loadeddata', () => { overlay.classList.add('hidden'); syncPlayIcon(); });
  video.addEventListener('error', () => {
    overlay.classList.remove('hidden');
    msg.textContent = '示例片源加载失败（可能是离线或网络受限），点下方「打开本地视频」即可播放。';
    setTimeout(() => { overlay.classList.remove('hidden'); }, 50);
  });
  video.addEventListener('play', () => { overlay.classList.add('hidden'); syncPlayIcon(); });
  video.addEventListener('pause', () => { syncPlayIcon(); });
  video.addEventListener('timeupdate', () => {
    cur.textContent = fmtTime(video.currentTime);
    if (isFinite(video.duration) && video.duration > 0) seek.value = String(Math.round(video.currentTime / video.duration * 1000));
  });
  video.addEventListener('loadedmetadata', () => { dur.textContent = fmtTime(video.duration); });

  root.querySelector('.vp').addEventListener('click', e => {
    const btn = e.target.closest('[data-vp]');
    if (!btn) return;
    const act = btn.getAttribute('data-vp');
    if (act === 'toggle') togglePlay();
    else if (act === 'speed') {
      speedIdx = (speedIdx + 1) % speeds.length;
      video.playbackRate = speeds[speedIdx];
      speedBtn.textContent = speeds[speedIdx] + '×';
    } else if (act === 'mute') { video.muted = !video.muted; }
    else if (act === 'full') {
      const wrap = document.getElementById('vpWrap');
      if (document.fullscreenElement) document.exitFullscreen();
      else if (wrap.requestFullscreen) wrap.requestFullscreen();
    }
  });
  seek.addEventListener('input', () => {
    if (isFinite(video.duration)) video.currentTime = video.duration * (+seek.value / 1000);
  });
  document.getElementById('vpFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    if (localUrl) URL.revokeObjectURL(localUrl);
    localUrl = URL.createObjectURL(f);
    onCleanup(() => { if (localUrl) URL.revokeObjectURL(localUrl); });
    overlay.classList.add('hidden');
    video.src = localUrl;
    video.play().catch(() => { });
    toast('已打开本地视频：' + f.name);
  });

  onCleanup(() => { try { video.pause(); } catch (e) { } });
  video.src = SAMPLE_VIDEO;
}

/* ---------- plugin: archive ---------- */
function mountArchive(root) {
  const arc = NS.archive;
  let selected = 1;
  let phase = 'idle'; // idle | extracting | done
  let pct = 0;
  let timer = null;
  onCleanup(() => { if (timer) clearInterval(timer); });

  root.innerHTML = `
    <div class="panel archive">
      <div class="archive-head">
        <div class="archive-title">
          <span class="ptile" style="--pc:#0ea5a4">${icon('zip', 22)}</span>
          <div><b>${esc(arc.name)}</b><span>6 个文件 · 24.8 MB → 解压后 38.6 MB · 压缩率 36%</span></div>
        </div>
        <div class="archive-actions">
          <span class="demo-tag">沙盒演示</span>
          <button class="btn btn-primary btn-sm" id="arcExtract" type="button">${icon('box', 15)} 解压全部</button>
        </div>
      </div>
      <div class="archive-progress" id="arcProgress"><div class="arc-bar"><i id="arcFill"></i></div><span id="arcPct">0%</span></div>
      <div class="archive-cols">
        <div class="arc-list" id="arcList"></div>
        <div class="arc-preview" id="arcPreview"></div>
      </div>
    </div>`;

  function paintList() {
    document.getElementById('arcList').innerHTML = arc.entries.map((en, i) => `
      <button class="arc-row ${i === selected ? 'active' : ''} ${en.type === 'dir' ? 'dir' : ''}" data-i="${i}" type="button">
        <span class="arc-ic">${icon(en.type === 'dir' ? 'folder' : 'file', 17)}</span>
        <span class="arc-name">${esc(en.name)}</span>
        <span class="arc-size">${en.size}</span>
        ${phase === 'done' && en.type === 'file' ? `<span class="arc-ok">${icon('check', 14)}</span>` : ''}
      </button>`).join('');
  }
  function paintPreview() {
    const en = arc.entries[selected];
    const box = document.getElementById('arcPreview');
    if (!en) { box.innerHTML = ''; return; }
    let body;
    if (en.type === 'dir') body = `<div class="empty-mini">${icon('folder', 28)}<span>文件夹 · ${esc(en.name)}</span></div>`;
    else if (en.preview) body = `<pre class="arc-text">${esc(en.preview)}</pre>`;
    else if (en.kind === 'img') body = `<div class="empty-mini">${icon('image', 28)}<span>图片文件，解压后可预览</span></div>`;
    else body = `<div class="empty-mini">${icon('file', 28)}<span>${en.name.endsWith('.fig') ? '设计稿源文件，解压后用设计工具打开' : '二进制文件，解压后可用对应插件打开'}</span></div>`;
    box.innerHTML = `<div class="arc-preview-head"><b>${esc(en.name)}</b><span>${en.size}</span></div>${body}`;
  }
  function startExtract() {
    if (phase === 'extracting') return;
    if (phase === 'done') {
      downloadBlob('demo-bundle-sandbox.txt', '这是 OneSoft 压缩解压插件的沙盒演示文件。\n真实版本会导出解压后的完整目录。\n');
      toast('已保存演示说明文件');
      return;
    }
    phase = 'extracting'; pct = 0;
    const prog = document.getElementById('arcProgress');
    prog.classList.add('show');
    timer = setInterval(() => {
      pct = Math.min(100, pct + 7 + Math.random() * 9);
      document.getElementById('arcFill').style.width = pct + '%';
      document.getElementById('arcPct').textContent = Math.round(pct) + '%';
      if (pct >= 100) {
        clearInterval(timer); timer = null;
        phase = 'done';
        document.getElementById('arcExtract').innerHTML = `${icon('download', 15)} 保存演示包`;
        paintList(); paintPreview();
        toast('已解压 5 个文件（沙盒演示）');
      }
    }, 140);
  }

  root.querySelector('.archive').addEventListener('click', e => {
    const row = e.target.closest('[data-i]');
    if (row) { selected = +row.getAttribute('data-i'); paintList(); paintPreview(); return; }
    if (e.target.closest('#arcExtract')) startExtract();
  });
  paintList();
  paintPreview();
}

function downloadBlob(filename, text, mime = 'text/plain;charset=utf-8') {
  const blob = new Blob([text], { type: mime });
  downloadBlobRaw(filename, blob);
}
function downloadBlobRaw(filename, blob) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url; a.download = filename;
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/* ---------- plugin: downloader ---------- */
function mountDownloader(root) {
  let seq = 3;
  const tasks = [
    { id: 1, name: '2026 产品手册.pdf', size: 18.4, done: 18.4, status: 'done' },
    { id: 2, name: 'onesoft-demo-pack.zip', size: 42, done: 26, status: 'active' },
    { id: 3, name: 'design-assets.tar.gz', size: 64, done: 18, status: 'paused' }
  ];
  const SPEED = 2.4; // MB/s 演示速度

  root.innerHTML = `
    <div class="dl">
      <div class="panel dl-new">
        <div class="dl-new-row">
          ${icon('download', 18)}
          <input id="dlUrl" type="text" placeholder="粘贴下载链接，或输入文件名，如 https://example.com/report.pdf" />
          <button class="btn btn-primary btn-sm" id="dlAdd" type="button">${icon('plus', 15)} 开始下载</button>
        </div>
        <span class="hint">演示模式：任务进度为模拟数据，「另存为」会真实生成一个本地文件。</span>
      </div>
      <div class="dl-stats" id="dlStats"></div>
      <div class="panel dl-list" id="dlList"></div>
    </div>`;

  function statusText(t) {
    if (t.status === 'done') return '已完成';
    if (t.status === 'paused') return '已暂停';
    return `${SPEED} MB/s`;
  }
  function paintStats() {
    const active = tasks.filter(t => t.status === 'active').length;
    const done = tasks.filter(t => t.status === 'done').length;
    document.getElementById('dlStats').innerHTML = `<span><b>${tasks.length}</b> 个任务</span><span><b>${active}</b> 个下载中</span><span><b>${done}</b> 个已完成</span>`;
  }
  function paintList() {
    const box = document.getElementById('dlList');
    if (!tasks.length) { box.innerHTML = `<div class="empty-state"><span class="empty-ic">${icon('download', 24)}</span><b>还没有下载任务</b><span>在上方粘贴链接开始一个</span></div>`; return; }
    box.innerHTML = tasks.map(t => {
      const pct = Math.min(100, t.done / t.size * 100);
      const acts = [];
      if (t.status === 'active') acts.push(`<button class="icon-btn" data-act="pause" data-id="${t.id}" title="暂停" type="button">${icon('pause', 15)}</button>`);
      if (t.status === 'paused') acts.push(`<button class="icon-btn" data-act="resume" data-id="${t.id}" title="继续" type="button">${icon('play', 15)}</button>`);
      if (t.status === 'done') acts.push(`<button class="btn btn-soft btn-sm" data-act="save" data-id="${t.id}" type="button">${icon('download', 14)} 另存为</button>`);
      acts.push(`<button class="icon-btn" data-act="remove" data-id="${t.id}" title="移除" type="button">${icon('x', 15)}</button>`);
      return `
      <div class="dl-row status-${t.status}">
        <span class="dl-ic" style="--pc:${fileColor(t.name)}">${icon(fileIcon(t.name), 18)}</span>
        <div class="dl-main">
          <div class="dl-top"><b>${esc(t.name)}</b><span>${t.done.toFixed(1)} / ${t.size.toFixed(1)} MB</span></div>
          <div class="dl-bar ${t.status === 'done' ? 'done' : ''}"><i style="width:${pct}%"></i></div>
          <div class="dl-bottom"><span>${statusText(t)}</span><span>${Math.round(pct)}%</span></div>
        </div>
        <div class="dl-acts">${acts.join('')}</div>
      </div>`;
    }).join('');
  }
  function paint() { paintStats(); paintList(); }

  const timer = setInterval(() => {
    let changed = false;
    tasks.forEach(t => {
      if (t.status !== 'active') return;
      t.done = Math.min(t.size, t.done + SPEED * 0.25);
      if (t.done >= t.size) { t.status = 'done'; toast('下载完成：' + t.name); }
      changed = true;
    });
    if (changed) paint();
  }, 250);
  onCleanup(() => clearInterval(timer));

  document.getElementById('dlAdd').addEventListener('click', addTask);
  document.getElementById('dlUrl').addEventListener('keydown', e => { if (e.key === 'Enter') addTask(); });
  function addTask() {
    const input = document.getElementById('dlUrl');
    const raw = input.value.trim();
    if (!raw) { input.focus(); return; }
    let name = raw;
    try {
      const u = new URL(raw);
      name = decodeURIComponent(u.pathname.split('/').filter(Boolean).pop() || u.hostname) || 'download.bin';
    } catch (e) {
      name = raw.replace(/[\\/:*?"<>|]/g, '_');
    }
    tasks.unshift({ id: ++seq, name, size: +(8 + Math.random() * 22).toFixed(1), done: 0, status: 'active' });
    input.value = '';
    paint();
    toast('已添加下载任务：' + name);
  }
  document.getElementById('dlList').addEventListener('click', e => {
    const btn = e.target.closest('[data-act]');
    if (!btn) return;
    const id = +btn.getAttribute('data-id');
    const t = tasks.find(x => x.id === id);
    if (!t) return;
    const act = btn.getAttribute('data-act');
    if (act === 'pause') t.status = 'paused';
    else if (act === 'resume') t.status = t.done >= t.size ? 'done' : 'active';
    else if (act === 'remove') tasks.splice(tasks.indexOf(t), 1);
    else if (act === 'save') {
      downloadBlob(t.name.endsWith('.pdf') || t.name.endsWith('.zip') ? t.name + '.notes.txt' : t.name + '.txt',
        `OneSoft 下载演示文件\n任务：${t.name}\n大小：${t.size} MB\n生成时间：${new Date().toLocaleString()}\n`);
      toast('已保存演示文件到本地');
    }
    paint();
  });

  paint();
}
function fileIcon(name) {
  const n = name.toLowerCase();
  if (/\.(zip|rar|7z|gz|tar)$/.test(n)) return 'zip';
  if (/\.(mp4|mov|mkv|webm)$/.test(n)) return 'video';
  if (/\.(mp3|wav|flac)$/.test(n)) return 'music';
  if (/\.(png|jpe?g|gif|webp|svg)$/.test(n)) return 'image';
  if (n.endsWith('.pdf')) return 'pdf';
  return 'doc';
}
function fileColor(name) {
  return { zip: '#0ea5a4', video: '#8b5cf6', music: '#14b8a6', image: '#ec4899', pdf: '#ef4444' }[fileIcon(name)] || '#4f7cff';
}

/* ---------- plugin: text editor ---------- */
function mountEditor(root) {
  root.innerHTML = `
    <div class="editor-wrap">
      <div class="editor-bar">
        <span class="file-chip">${icon('pen', 14)} notes.md</span>
        <span class="editor-tip">自动保存在浏览器 localStorage，可随时下载为文件</span>
        <div class="tb-spacer"></div>
        <button class="btn btn-soft btn-sm" id="edClear" type="button">${icon('trash', 14)} 清空</button>
        <button class="btn btn-soft btn-sm" id="edDownload" type="button">${icon('download', 14)} 下载 .md</button>
        <button class="btn btn-primary btn-sm" id="edSave" type="button">${icon('save', 14)} 保存</button>
      </div>
      <div class="editor-pane">
        <div class="gutter" id="edGutter"></div>
        <textarea id="edArea" spellcheck="false"></textarea>
      </div>
      <div class="editor-status" id="edStatus"></div>
    </div>`;

  const area = document.getElementById('edArea');
  const gutter = document.getElementById('edGutter');
  area.value = state.editorText;

  function sync() {
    const lines = area.value.split('\n').length;
    gutter.innerHTML = Array.from({ length: lines }, (_, i) => `<span>${i + 1}</span>`).join('');
    const chars = area.value.length;
    const words = area.value.trim() ? area.value.trim().split(/\s+/).filter(Boolean).length : 0;
    document.getElementById('edStatus').innerHTML = `<span>行 ${lines}</span><span>字符 ${chars}</span><span>词 ${words}</span><span>UTF-8</span><span>Markdown</span>`;
  }
  area.addEventListener('input', sync);
  area.addEventListener('scroll', () => { gutter.scrollTop = area.scrollTop; });
  area.addEventListener('keydown', e => {
    if (e.key === 'Tab') {
      e.preventDefault();
      const start = area.selectionStart, end = area.selectionEnd;
      area.setRangeText('  ', start, end, 'end');
      sync();
    }
  });
  document.getElementById('edSave').addEventListener('click', () => {
    state.editorText = area.value; saveState();
    toast('已保存到本机浏览器');
  });
  document.getElementById('edDownload').addEventListener('click', () => {
    downloadBlob('notes.md', area.value, 'text/markdown;charset=utf-8');
    toast('已下载 notes.md');
  });
  document.getElementById('edClear').addEventListener('click', () => {
    if (!confirm('确定清空当前文本？清空后可直接重新输入。')) return;
    area.value = ''; sync(); area.focus();
  });
  sync();
}

/* ---------- plugin: search ---------- */
function buildSearchEntries() {
  const entries = [];
  installedPlugins().forEach(p => entries.push({
    type: 'app', typeLabel: '应用', title: p.name, sub: '已安装应用 · 点击打开', icon: p.icon, color: p.color,
    run: () => navigate({ name: 'plugin', id: p.id })
  }));
  NS.plugins.filter(p => p.status === 'ready' && !state.installed.includes(p.id)).forEach(p => entries.push({
    type: 'plugin', typeLabel: '插件市场', title: '安装 ' + p.name, sub: p.desc, icon: p.icon, color: p.color,
    run: () => { installPlugin(p.id); navigate({ name: 'plugin', id: p.id }); }
  }));
  entries.push({ type: 'cmd', typeLabel: '命令', title: '回到工作台', sub: '打开 OneSoft 首页', icon: 'home', color: '#4f7cff', run: () => navigate({ name: 'home' }) });
  entries.push({ type: 'cmd', typeLabel: '命令', title: '逛插件市场', sub: '安装 / 卸载插件', icon: 'store', color: '#7c5cff', run: () => navigate({ name: 'market' }) });
  if (state.installed.includes('editor')) entries.push({ type: 'cmd', typeLabel: '命令', title: '打开文本编辑器', sub: '继续写 notes.md', icon: 'pen', color: '#f59e0b', run: () => navigate({ name: 'plugin', id: 'editor' }) });
  NS.images.forEach(im => entries.push({
    type: 'file', typeLabel: '示例文件', title: im.name, sub: im.label + ' · ' + im.w + '×' + im.h, icon: 'image', color: '#4f7cff',
    run: () => state.installed.includes('image') ? navigate({ name: 'plugin', id: 'image' }) : navigate({ name: 'market' })
  }));
  return entries;
}
function searchEntries(query) {
  const q = query.trim().toLowerCase();
  const all = buildSearchEntries();
  if (!q) return all.filter(e => e.type !== 'file').slice(0, 10);
  return all.filter(e => (e.title + ' ' + e.sub + ' ' + e.typeLabel).toLowerCase().includes(q)).slice(0, 12);
}
function resultRowHTML(e, i, active) {
  return `<button class="result-row ${active ? 'active' : ''}" data-ri="${i}" type="button">
    <span class="ptile sm" style="--pc:${e.color}">${icon(e.icon, 16)}</span>
    <span class="result-txt"><b>${esc(e.title)}</b><span>${esc(e.sub)}</span></span>
    <span class="result-type">${e.typeLabel}</span>
  </button>`;
}
function mountSearch(root) {
  root.innerHTML = `
    <div class="search-view">
      <div class="search-hero">
        <span class="eyebrow">${icon('search', 14)} 软件搜索</span>
        <h2>一个框，搜全桌面</h2>
        <p>应用、插件、命令、示例文件，输入关键词即搜即达。在任何页面按 <kbd>Ctrl</kbd> <kbd>K</kbd> 也能呼出。</p>
        <div class="search-box">
          ${icon('search', 18)}
          <input id="svInput" type="text" placeholder="试试搜「视频」「编辑器」「压缩」…" autocomplete="off" spellcheck="false" />
          <kbd>Enter</kbd>
        </div>
      </div>
      <div class="sv-section-title" id="svTitle">推荐直达</div>
      <div class="sv-results" id="svResults"></div>
    </div>`;

  const input = document.getElementById('svInput');
  let results = [];
  function paint() {
    results = searchEntries(input.value);
    const box = document.getElementById('svResults');
    document.getElementById('svTitle').textContent = input.value.trim() ? `找到 ${results.length} 条结果` : '推荐直达';
    if (!results.length) {
      box.innerHTML = `<div class="empty-state"><span class="empty-ic">${icon('search', 24)}</span><b>没有找到相关内容</b><span>换个关键词试试，或去插件市场看看</span></div>`;
      return;
    }
    box.innerHTML = results.map((e, i) => resultRowHTML(e, i, false)).join('');
  }
  input.addEventListener('input', paint);
  input.addEventListener('keydown', e => {
    if (e.key === 'Enter' && results[0]) results[0].run();
  });
  document.getElementById('svResults').addEventListener('click', e => {
    const row = e.target.closest('[data-ri]');
    if (!row) return;
    const item = results[+row.getAttribute('data-ri')];
    if (item) item.run();
  });
  paint();
  setTimeout(() => input.focus(), 30);
}

/* ---------- command palette ---------- */
let palette = { items: [], active: 0 };
function openPalette() {
  const overlay = document.getElementById('paletteOverlay');
  overlay.classList.remove('hidden');
  const input = document.getElementById('paletteInput');
  input.value = '';
  palette.active = 0;
  paintPalette();
  setTimeout(() => input.focus(), 20);
}
function closePalette() {
  document.getElementById('paletteOverlay').classList.add('hidden');
}
function paintPalette() {
  const input = document.getElementById('paletteInput');
  palette.items = searchEntries(input.value);
  if (palette.active >= palette.items.length) palette.active = 0;
  const box = document.getElementById('paletteResults');
  if (!palette.items.length) {
    box.innerHTML = `<div class="palette-empty">没有找到匹配项</div>`;
    return;
  }
  box.innerHTML = palette.items.map((e, i) => resultRowHTML(e, i, i === palette.active)).join('');
}
function initPalette() {
  const overlay = document.getElementById('paletteOverlay');
  const input = document.getElementById('paletteInput');
  document.getElementById('railSearch').addEventListener('click', openPalette);
  document.getElementById('topbarSearch').addEventListener('click', openPalette);
  overlay.addEventListener('click', e => { if (e.target === overlay) closePalette(); });
  input.addEventListener('input', () => { palette.active = 0; paintPalette(); });
  input.addEventListener('keydown', e => {
    if (e.key === 'ArrowDown') { e.preventDefault(); palette.active = (palette.active + 1) % Math.max(1, palette.items.length); paintPalette(); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); palette.active = (palette.active - 1 + palette.items.length) % Math.max(1, palette.items.length); paintPalette(); }
    else if (e.key === 'Enter') { const item = palette.items[palette.active]; if (item) { closePalette(); item.run(); } }
    else if (e.key === 'Escape') closePalette();
  });
  document.getElementById('paletteResults').addEventListener('click', e => {
    const row = e.target.closest('[data-ri]');
    if (!row) return;
    const item = palette.items[+row.getAttribute('data-ri')];
    if (item) { closePalette(); item.run(); }
  });
  document.addEventListener('keydown', e => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (overlay.classList.contains('hidden')) openPalette(); else closePalette();
    } else if (e.key === 'Escape' && !overlay.classList.contains('hidden')) {
      closePalette();
    }
  });
}

/* ---------- plugin: image convert ---------- */
function mountConvert(root) {
  let srcUrl = NS.images[0].src;
  let srcName = 'morning-mist.svg';
  root.innerHTML = `
    <div class="tool-cols">
      <div class="panel">
        <div class="panel-title">源图片</div>
        <div class="conv-preview"><img id="cvImg" alt="" /></div>
        <div class="row-between">
          <span class="hint" id="cvInfo"></span>
          <label class="btn btn-soft btn-sm">${icon('upload', 15)} 选择图片<input type="file" accept="image/*" hidden id="cvFile" /></label>
        </div>
      </div>
      <div class="panel">
        <div class="panel-title">输出设置</div>
        <label class="field"><span>目标格式</span>
          <select id="cvFmt">
            <option value="image/png">PNG（无损）</option>
            <option value="image/jpeg">JPEG（体积小）</option>
            <option value="image/webp">WebP（更小）</option>
          </select>
        </label>
        <label class="field" id="cvQRow"><span>画质 <b id="cvQVal">92</b></span><input id="cvQ" type="range" min="20" max="100" value="92" /></label>
        <button class="btn btn-primary" id="cvGo" type="button">${icon('swap', 16)} 转换并下载</button>
        <div class="hint">${icon('bolt', 13)} 全程在浏览器本地完成，不上传文件。</div>
        <div class="conv-result" id="cvResult"></div>
      </div>
    </div>`;

  const img = document.getElementById('cvImg');
  function setSource(url, name) {
    srcUrl = url; srcName = name;
    img.src = url;
    document.getElementById('cvInfo').textContent = '当前：' + name;
  }
  setSource(srcUrl, srcName);
  document.getElementById('cvFmt').addEventListener('change', e => {
    document.getElementById('cvQRow').style.opacity = e.target.value === 'image/png' ? '0.4' : '1';
    document.getElementById('cvQRow').style.pointerEvents = e.target.value === 'image/png' ? 'none' : 'auto';
  });
  document.getElementById('cvQ').addEventListener('input', e => { document.getElementById('cvQVal').textContent = e.target.value; });
  document.getElementById('cvFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    const url = URL.createObjectURL(f);
    onCleanup(() => URL.revokeObjectURL(url));
    const probe = new Image();
    probe.onload = () => {
      setSource(url, f.name);
      img.dataset.w = probe.naturalWidth; img.dataset.h = probe.naturalHeight;
    };
    probe.src = url;
  });
  img.addEventListener('load', () => {
    if (!img.dataset.w) { img.dataset.w = img.naturalWidth; img.dataset.h = img.naturalHeight; }
  });
  document.getElementById('cvGo').addEventListener('click', () => {
    const fmt = document.getElementById('cvFmt').value;
    const q = +document.getElementById('cvQ').value / 100;
    const ext = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/webp': 'webp' }[fmt];
    const canvas = document.createElement('canvas');
    canvas.width = img.naturalWidth || 1200;
    canvas.height = img.naturalHeight || 800;
    canvas.getContext('2d').drawImage(img, 0, 0, canvas.width, canvas.height);
    canvas.toBlob(blob => {
      if (!blob) { toast('当前浏览器不支持该格式', 'warn'); return; }
      const base = srcName.replace(/\.[^.]+$/, '');
      downloadBlobRaw(base + '.' + ext, blob);
      const kb = (blob.size / 1024).toFixed(1);
      document.getElementById('cvResult').innerHTML = `<span class="ok-tag">${icon('check', 13)} 已转换</span> ${esc(base + '.' + ext)} · ${kb} KB`;
      toast('已转换并下载：' + base + '.' + ext);
    }, fmt, q);
  });
}

/* ---------- plugin: hash ---------- */
function mountHash(root) {
  root.innerHTML = `
    <div class="panel hash-panel">
      <div class="hash-pick">
        <span class="ptile lg" style="--pc:#64748b">${icon('hash', 24)}</span>
        <div><b>选择一个文件计算校验值</b><span class="hint">文件只在本机读取，不会上传。</span></div>
        <label class="btn btn-primary btn-sm">${icon('upload', 15)} 选择文件<input type="file" hidden id="hsFile" /></label>
      </div>
      <div class="hash-body" id="hsBody">
        <div class="empty-mini">${icon('hash', 28)}<span>选择文件后自动计算 SHA-256 / SHA-512</span></div>
      </div>
    </div>`;

  document.getElementById('hsFile').addEventListener('change', async e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    const body = document.getElementById('hsBody');
    body.innerHTML = `<div class="empty-mini"><span class="spinner dark"></span><span>正在计算 ${esc(f.name)} …</span></div>`;
    try {
      const buf = await f.arrayBuffer();
      const hex = async alg => Array.from(new Uint8Array(await crypto.subtle.digest(alg, buf))).map(b => b.toString(16).padStart(2, '0')).join('');
      const [sha256, sha512] = await Promise.all([hex('SHA-256'), hex('SHA-512')]);
      body.innerHTML = `
        <div class="hash-file">${icon('file', 16)} <b>${esc(f.name)}</b> <span>${fmtSize(f.size / 1048576)}</span></div>
        <div class="hash-block"><label>SHA-256</label><code>${sha256}</code></div>
        <div class="hash-block"><label>SHA-512</label><code>${sha512}</code></div>
        <div class="hash-compare">
          <input id="hsExpected" type="text" placeholder="粘贴期望的校验值进行比对…" autocomplete="off" />
          <span id="hsVerdict"></span>
        </div>`;
      const exp = document.getElementById('hsExpected');
      const verdict = document.getElementById('hsVerdict');
      exp.addEventListener('input', () => {
        const v = exp.value.trim().toLowerCase();
        if (!v) { verdict.innerHTML = ''; return; }
        if (sha256 === v || sha512 === v) verdict.innerHTML = `<span class="ok-tag">${icon('check', 13)} 一致</span>`;
        else if (v.length > 16 && verdict.dataset.full !== v) verdict.innerHTML = `<span class="bad-tag">${icon('x', 13)} 不一致</span>`;
      });
      exp.dataset.full = '1';
    } catch (err) {
      body.innerHTML = `<div class="empty-mini"><span>计算失败：${esc(err && err.message || '浏览器不支持')}</span></div>`;
    }
  });
}

/* ---------- plugin: audio ---------- */
function mountAudio(root) {
  root.innerHTML = `
    <div class="panel media-panel audio-panel">
      <div class="audio-stage" id="auStage">
        <canvas id="auCanvas"></canvas>
        <div class="audio-empty" id="auEmpty">
          <span class="ptile xl" style="--pc:#14b8a6">${icon('music', 28)}</span>
          <b>选择一首本地音频开始播放</b>
          <span class="hint">支持 mp3 / wav / m4a / ogg / flac，文件不会上传</span>
          <label class="btn btn-primary btn-sm">${icon('upload', 15)} 选择音频文件<input type="file" accept="audio/*" hidden id="auFile" /></label>
        </div>
      </div>
      <div class="audio-bar">
        <button class="vp-btn" id="auPlay" type="button" disabled>${icon('play', 18)}</button>
        <input class="vp-seek" id="auSeek" type="range" min="0" max="1000" value="0" disabled />
        <span class="vp-time" id="auTime">0:00 / 0:00</span>
        <span class="audio-name" id="auName"></span>
      </div>
    </div>`;

  const audio = new Audio();
  let ctx = null, analyser = null, raf = null, srcUrl = null;
  const canvas = document.getElementById('auCanvas');
  const cctx = canvas.getContext('2d');
  const empty = document.getElementById('auEmpty');
  const playBtn = document.getElementById('auPlay');
  const seek = document.getElementById('auSeek');
  const timeEl = document.getElementById('auTime');

  function draw() {
    raf = requestAnimationFrame(draw);
    const w = canvas.width = canvas.clientWidth * (window.devicePixelRatio || 1);
    const h = canvas.height = canvas.clientHeight * (window.devicePixelRatio || 1);
    cctx.clearRect(0, 0, w, h);
    if (!analyser) return;
    const data = new Uint8Array(analyser.frequencyBinCount);
    analyser.getByteFrequencyData(data);
    const bars = 48;
    const gap = w / bars;
    for (let i = 0; i < bars; i++) {
      const v = data[Math.floor(i / bars * data.length)] / 255;
      const bh = Math.max(4, v * h * 0.86);
      const grad = cctx.createLinearGradient(0, h - bh, 0, h);
      grad.addColorStop(0, '#2dd4bf');
      grad.addColorStop(1, 'rgba(20,184,166,.25)');
      cctx.fillStyle = grad;
      const bw = Math.max(2, gap * 0.55);
      cctx.beginPath();
      if (cctx.roundRect) cctx.roundRect(i * gap + (gap - bw) / 2, h - bh, bw, bh, bw / 2);
      else cctx.rect(i * gap + (gap - bw) / 2, h - bh, bw, bh);
      cctx.fill();
    }
  }
  draw();

  function fmt(t) { if (!isFinite(t)) return '0:00'; return Math.floor(t / 60) + ':' + String(Math.floor(t % 60)).padStart(2, '0'); }
  audio.addEventListener('timeupdate', () => {
    timeEl.textContent = `${fmt(audio.currentTime)} / ${fmt(audio.duration)}`;
    if (isFinite(audio.duration) && audio.duration > 0) seek.value = String(Math.round(audio.currentTime / audio.duration * 1000));
  });
  audio.addEventListener('ended', () => { playBtn.innerHTML = icon('play', 18); });
  audio.addEventListener('pause', () => { playBtn.innerHTML = icon('play', 18); });
  audio.addEventListener('play', () => { playBtn.innerHTML = icon('pause', 18); });

  document.getElementById('auFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    if (srcUrl) URL.revokeObjectURL(srcUrl);
    srcUrl = URL.createObjectURL(f);
    empty.classList.add('hidden');
    audio.src = srcUrl;
    document.getElementById('auName').textContent = f.name;
    playBtn.disabled = false; seek.disabled = false;
    if (!ctx) {
      try {
        ctx = new (window.AudioContext || window.webkitAudioContext)();
        const src = ctx.createMediaElementSource(audio);
        analyser = ctx.createAnalyser();
        analyser.fftSize = 128;
        src.connect(analyser); analyser.connect(ctx.destination);
      } catch (err) { /* visualizer unavailable */ }
    }
    audio.play().catch(() => { });
    toast('已打开本地音频：' + f.name);
  });
  playBtn.addEventListener('click', () => {
    if (!audio.src) return;
    if (audio.paused) audio.play().catch(() => { }); else audio.pause();
  });
  seek.addEventListener('input', () => { if (isFinite(audio.duration)) audio.currentTime = audio.duration * (+seek.value / 1000); });

  onCleanup(() => {
    cancelAnimationFrame(raf);
    audio.pause();
    if (srcUrl) URL.revokeObjectURL(srcUrl);
    if (ctx) ctx.close().catch(() => { });
  });
}

/* ---------- plugin: whiteboard ---------- */
function mountBoard(root) {
  root.innerHTML = `
    <div class="panel board-panel">
      <div class="toolbar">
        <div class="tb-group colors" id="bdColors">
          ${['#111827', '#4f7cff', '#ff7849', '#14b8a6', '#ec4899'].map((c, i) => `<button class="swatch ${i === 0 ? 'active' : ''}" data-color="${c}" style="background:${c}" type="button" title="颜色"></button>`).join('')}
        </div>
        <div class="tb-group">
          <span class="hint">笔刷</span>
          <input id="bdSize" type="range" min="2" max="26" value="6" />
        </div>
        <button class="icon-btn text" id="bdEraser" type="button">橡皮</button>
        <div class="tb-spacer"></div>
        <button class="icon-btn" id="bdClear" type="button" title="清空">${icon('trash', 17)}</button>
        <button class="btn btn-primary btn-sm" id="bdSave" type="button">${icon('download', 14)} 导出 PNG</button>
      </div>
      <canvas id="bdCanvas" width="1000" height="600"></canvas>
    </div>`;

  const canvas = document.getElementById('bdCanvas');
  const ctx = canvas.getContext('2d');
  ctx.fillStyle = '#ffffff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  ctx.lineCap = 'round'; ctx.lineJoin = 'round';

  let color = '#111827';
  let size = 6;
  let eraser = false;
  let drawing = false;
  let last = null;

  function pos(e) {
    const r = canvas.getBoundingClientRect();
    return { x: (e.clientX - r.left) * (canvas.width / r.width), y: (e.clientY - r.top) * (canvas.height / r.height) };
  }
  canvas.addEventListener('pointerdown', e => {
    drawing = true;
    canvas.setPointerCapture(e.pointerId);
    last = pos(e);
    ctx.strokeStyle = eraser ? '#ffffff' : color;
    ctx.lineWidth = eraser ? size * 2.4 : size;
    ctx.beginPath();
    ctx.arc(last.x, last.y, ctx.lineWidth / 2, 0, Math.PI * 2);
    ctx.fillStyle = ctx.strokeStyle;
    ctx.fill();
  });
  canvas.addEventListener('pointermove', e => {
    if (!drawing) return;
    const p = pos(e);
    ctx.beginPath();
    ctx.moveTo(last.x, last.y);
    ctx.lineTo(p.x, p.y);
    ctx.stroke();
    last = p;
  });
  canvas.addEventListener('pointerup', () => { drawing = false; });
  canvas.addEventListener('pointercancel', () => { drawing = false; });

  root.querySelector('.toolbar').addEventListener('click', e => {
    const sw = e.target.closest('[data-color]');
    if (sw) {
      color = sw.getAttribute('data-color');
      eraser = false;
      root.querySelectorAll('.swatch').forEach(s => s.classList.toggle('active', s === sw));
      document.getElementById('bdEraser').classList.remove('active');
    }
  });
  document.getElementById('bdColors').addEventListener('click', e => {
    const sw = e.target.closest('[data-color]');
    if (!sw) return;
    root.querySelectorAll('.swatch').forEach(s => s.classList.toggle('active', s === sw));
  });
  document.getElementById('bdSize').addEventListener('input', e => { size = +e.target.value; });
  document.getElementById('bdEraser').addEventListener('click', e => {
    eraser = !eraser;
    e.currentTarget.classList.toggle('active', eraser);
  });
  document.getElementById('bdClear').addEventListener('click', () => {
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    toast('白板已清空');
  });
  document.getElementById('bdSave').addEventListener('click', () => {
    canvas.toBlob(blob => { if (blob) { downloadBlobRaw('whiteboard-' + Date.now() + '.png', blob); toast('已导出白板 PNG'); } }, 'image/png');
  });
}

/* ---------- plugin: pdf ---------- */
function mountPdf(root) {
  root.innerHTML = `
    <div class="panel pdf-panel">
      <div class="pdf-empty" id="pdfEmpty">
        <span class="ptile xl" style="--pc:#ef4444">${icon('pdf', 28)}</span>
        <b>选择一个本地 PDF 文件</b>
        <span class="hint">由浏览器内置 PDF 引擎直接渲染，不上传文件</span>
        <label class="btn btn-primary btn-sm">${icon('upload', 15)} 选择 PDF<input type="file" accept="application/pdf,.pdf" hidden id="pdfFile" /></label>
      </div>
      <iframe class="pdf-frame hidden" id="pdfFrame" title="PDF 预览"></iframe>
    </div>`;
  let url = null;
  onCleanup(() => { if (url) URL.revokeObjectURL(url); });
  document.getElementById('pdfFile').addEventListener('change', e => {
    const f = e.target.files && e.target.files[0];
    if (!f) return;
    if (url) URL.revokeObjectURL(url);
    url = URL.createObjectURL(new Blob([f], { type: 'application/pdf' }));
    const frame = document.getElementById('pdfFrame');
    frame.src = url;
    frame.classList.remove('hidden');
    document.getElementById('pdfEmpty').classList.add('hidden');
    toast('已打开 PDF：' + f.name);
  });
}

/* ---------- plugin declaration / SDK view ---------- */
let devSelected = 'image';

function jsonHTML(obj) {
  const json = JSON.stringify(obj, null, 2);
  return esc(json).replace(/&quot;((?:[^&]|&(?!quot;))*?)&quot;(\s*:)?/g, (m, s, colon) =>
    colon ? `<span class="jk">&quot;${s}&quot;</span>${colon}` : `<span class="jv">&quot;${s}&quot;</span>`);
}

function renderDev(stage) {
  const ready = NS.plugins.filter(p => p.status === 'ready');
  if (!ready.some(p => p.id === devSelected)) devSelected = ready[0].id;
  stage.innerHTML = `
    <div class="view dev-view">
      <header class="market-head">
        <div>
          <h1>插件声明 · SDK</h1>
          <p>插件加入的第一步就是申明：功能注册（命令 / 菜单）、能力权限、声明式界面配置与设置项。</p>
        </div>
        <span class="demo-tag">manifest_version 0.1</span>
      </header>
      <div class="dev-cols">
        <aside class="panel dev-list" id="devList"></aside>
        <section class="dev-detail" id="devDetail"></section>
      </div>
    </div>`;
  paintDev();
}
function paintDev() {
  const listBox = document.getElementById('devList');
  if (!listBox) return;
  const ready = NS.plugins.filter(p => p.status === 'ready');
  listBox.innerHTML = `<div class="dev-list-title">可安装插件 · ${ready.length}</div>` + ready.map(p => {
    const m = NS.manifests[p.id];
    const comp = m.views && m.views[0] ? m.views[0].ui.type : '—';
    return `<button class="dev-item ${p.id === devSelected ? 'active' : ''}" data-dev="${p.id}" type="button">
      <span class="ptile sm" style="--pc:${p.color}">${icon(p.icon, 15)}</span>
      <span class="dev-item-txt"><b>${esc(p.name)}</b><code>${esc(comp)}</code></span>
    </button>`;
  }).join('');
  listBox.querySelectorAll('[data-dev]').forEach(btn => {
    btn.addEventListener('click', () => { devSelected = btn.getAttribute('data-dev'); paintDev(); });
  });

  const p = NS.manifests[devSelected];
  const detail = document.getElementById('devDetail');
  const cmdRows = p.commands.length
    ? p.commands.map(c => `<div class="reg-row"><code>${esc(c.id)}</code><span>${esc(c.title)}</span>${c.shortcut ? `<kbd>${esc(c.shortcut)}</kbd>` : ''}</div>`).join('')
    : `<div class="reg-empty">暂未注册命令</div>`;
  const menuRows = p.menus.length
    ? p.menus.map(mm => `<div class="reg-row"><code>${esc(mm.location)}</code><span>→ ${esc(mm.command)}</span><span class="reg-sub">${esc(mm.label || '')}</span></div>`).join('')
    : `<div class="reg-empty">暂未贡献菜单入口</div>`;
  const permChips = p.permissions.length
    ? p.permissions.map(x => `<span class="perm-chip">${esc(x)}</span>`).join('')
    : `<span class="reg-empty">无额外权限</span>`;
  const view = p.views && p.views[0];
  const settingRows = p.settings.length
    ? `<div class="reg-rows">${p.settings.map(s => `<div class="reg-row"><code>${esc(s.key)}</code><span>${esc(s.label)}</span><span class="reg-sub">${esc(String(s.type))} · 默认 ${esc(String(s.default))}</span></div>`).join('')}</div>`
    : `<div class="reg-empty">未声明设置项</div>`;
  const isDeclarative = p.id === 'focus';

  detail.innerHTML = `
    <div class="panel dev-head">
      <span class="ptile xl" style="--pc:${p.color}">${icon(p.icon, 28)}</span>
      <div class="dev-head-txt">
        <h2>${esc(p.name)} <span class="ver">v${p.version}</span></h2>
        <p>${esc(p.description)}</p>
      </div>
      <div class="dev-stats">
        <span><b>${p.commands.length}</b>命令</span>
        <span><b>${p.permissions.length}</b>权限</span>
        <span><b>${p.views.length}</b>视图</span>
      </div>
    </div>

    <div class="dev-grid">
      <div class="panel">
        <div class="panel-title">① 功能注册 · 命令</div>
        <div class="reg-rows">${cmdRows}</div>
      </div>
      <div class="panel">
        <div class="panel-title">② 菜单 / 入口贡献</div>
        <div class="reg-rows">${menuRows}</div>
      </div>
      <div class="panel">
        <div class="panel-title">③ 能力与权限声明</div>
        <div class="perm-wrap">${permChips}</div>
        <div class="hint" style="margin-top:10px">${icon('bolt', 13)} 宿主在安装时展示权限，运行时按声明放行能力。</div>
      </div>
      <div class="panel">
        <div class="panel-title">④ 设置项声明</div>
        ${settingRows}
      </div>
    </div>

    <div class="panel">
      <div class="panel-title">⑤ 界面配置 · 声明式 ui</div>
      ${isDeclarative
        ? `<div class="decl-note">${icon('spark', 14)} 这是纯声明式插件：宿主内置的 <code>stack / text / timer / row / badge / progress</code> 组件直接按下面的配置渲染，不需要插件写任何界面代码。</div>`
        : `<div class="decl-note">${icon('box', 14)} 视图交由宿主内置组件 <code>${esc(view ? view.ui.type : '—')}</code> 渲染，props 即该组件的配置项。</div>`}
      <pre class="code-block">${jsonHTML(view ? view.ui : {})}</pre>
    </div>

    <div class="panel">
      <div class="panel-title">⑥ 完整 manifest（插件唯一入口声明文件）</div>
      <pre class="code-block tall">${jsonHTML(p)}</pre>
    </div>`;
}

/* ---------- plugin: focus（纯声明式插件示例） ---------- */
function renderDeclarative(host, node, ctx) {
  let el;
  const children = () => (node.children || []).forEach(ch => el.appendChild(renderDeclarative(host, ch, ctx)));
  if (node.type === 'stack') {
    el = document.createElement('div');
    el.className = 'decl-stack';
    if (node.gap) el.style.gap = node.gap + 'px';
    children();
  } else if (node.type === 'row') {
    el = document.createElement('div');
    el.className = 'decl-row';
    if (node.gap) el.style.gap = node.gap + 'px';
    children();
  } else if (node.type === 'text') {
    el = document.createElement(node.style === 'h2' ? 'h2' : 'p');
    el.className = node.style === 'h2' ? 'decl-h2' : (node.style === 'muted' ? 'decl-muted' : 'decl-text');
    el.textContent = node.text || '';
  } else if (node.type === 'badge') {
    el = document.createElement('span');
    el.className = 'decl-badge';
    el.innerHTML = `${icon('check', 12)} ${esc(node.text || '')}`;
  } else if (node.type === 'progress') {
    el = document.createElement('div');
    el.className = 'decl-progress';
    el.innerHTML = `<div class="decl-progress-top"><span>${esc(node.label || '')}</span><b>${Math.round((node.value || 0) * 100)}%</b></div><div class="decl-bar"><i style="width:${(node.value || 0) * 100}%"></i></div>`;
    ctx.controls = ctx.controls || {};
    ctx.controls[node.id] = {
      set(v) {
        el.querySelector('b').textContent = Math.round(v * 100) + '%';
        el.querySelector('.decl-bar i').style.width = (v * 100) + '%';
      }
    };
  } else if (node.type === 'timer') {
    el = mountDeclTimer(host, node, ctx);
  } else {
    el = document.createElement('div');
    el.textContent = '[未支持的声明式组件: ' + node.type + ']';
  }
  return el;
}
function mountDeclTimer(host, node, ctx) {
  const m = ctx.manifest;
  const cmdTitle = id => { const c = m.commands.find(x => x.id === id); return c ? c.title : id; };
  const settingsDefault = key => { const s = m.settings.find(x => x.key === key); return s ? s.default : 25; };
  const workSec = settingsDefault(node.work_setting || 'work_minutes') * 60;
  const restSec = settingsDefault(node.rest_setting || 'break_minutes') * 60;
  const st = { phase: 'work', remain: workSec, running: false, timer: null };

  const el = document.createElement('div');
  el.className = 'decl-timer';
  el.innerHTML = `
    <div class="dt-ring">
      <span class="dt-phase">专注</span>
      <span class="dt-time">25:00</span>
    </div>
    <div class="dt-btns">
      <button class="btn btn-primary btn-sm" data-cmd="start" type="button">${icon('play', 14)} ${esc(cmdTitle(node.bind.start))}</button>
      <button class="btn btn-soft btn-sm" data-cmd="pause" type="button">${icon('pause', 14)} ${esc(cmdTitle(node.bind.pause))}</button>
      <button class="btn btn-ghost btn-sm" data-cmd="reset" type="button">${esc(cmdTitle(node.bind.reset))}</button>
    </div>`;

  const timeEl = el.querySelector('.dt-time');
  const phaseEl = el.querySelector('.dt-phase');
  function total() { return st.phase === 'work' ? workSec : restSec; }
  function paint() {
    const mm = String(Math.floor(st.remain / 60)).padStart(2, '0');
    const ss = String(st.remain % 60).padStart(2, '0');
    timeEl.textContent = mm + ':' + ss;
    phaseEl.textContent = st.phase === 'work' ? '专注' : '休息';
    el.classList.toggle('rest', st.phase === 'rest');
  }
  function setProgress() {
    if (ctx.controls && ctx.controls['cycle']) {
      ctx.controls['cycle'].set(1 - st.remain / Math.max(1, total()));
    }
  }
  function stop() { if (st.timer) { clearInterval(st.timer); st.timer = null; } st.running = false; }
  function tick() {
    st.remain -= 1;
    if (st.remain <= 0) {
      const wasWork = st.phase === 'work';
      st.phase = wasWork ? 'rest' : 'work';
      st.remain = total();
      stop();
      toast(wasWork ? '专注结束，休息一下' : '休息结束，继续专注');
    }
    paint(); setProgress();
  }
  el.querySelector('.dt-btns').addEventListener('click', e => {
    const btn = e.target.closest('[data-cmd]');
    if (!btn) return;
    const act = btn.getAttribute('data-cmd');
    if (act === 'start') {
      if (!st.running) { st.running = true; st.timer = setInterval(tick, 1000); }
    } else if (act === 'pause') {
      if (st.running) { stop(); }
    } else if (act === 'reset') {
      stop(); st.phase = 'work'; st.remain = workSec;
    }
    paint(); setProgress();
  });
  onCleanup(stop);
  paint();
  return el;
}
function mountFocus(root, p) {
  const m = NS.manifests.focus;
  const ui = m.views[0].ui;
  const ctx = { manifest: m, settings: {} };
  // 先构造进度控制器，供 timer 同步
  root.innerHTML = `
    <div class="focus-wrap">
      <div class="panel decl-preview">
        <div class="decl-head"><span class="demo-tag">声明式渲染预览</span><span class="hint">${icon('spark', 13)} 宿主按 manifest.ui 直接渲染</span></div>
        <div class="decl-host" id="declHost"></div>
      </div>
      <div class="panel">
        <div class="panel-title">界面声明 · manifest.ui</div>
        <pre class="code-block">${jsonHTML(ui)}</pre>
      </div>
    </div>`;
  const host = document.getElementById('declHost');
  host.appendChild(renderDeclarative(host, ui, ctx));
}

const PLUGIN_MOUNTS = {
  image: mountImage,
  office: mountOffice,
  video: mountVideo,
  archive: mountArchive,
  download: mountDownloader,
  editor: mountEditor,
  search: mountSearch,
  convert: mountConvert,
  audio: mountAudio,
  board: mountBoard,
  hash: mountHash,
  pdf: mountPdf,
  focus: mountFocus
};

/* ---------- boot ---------- */
render();
initPalette();
