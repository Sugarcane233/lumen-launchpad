(function () {
  'use strict';

  const PER_PAGE = 28;
  const COLS = 7;

  const $ = (id) => document.getElementById(id);
  const el = {
    body: document.body,
    stage: $('stage'),
    viewport: $('viewport'),
    track: $('track'),
    empty: $('empty'),
    emptyTitle: $('emptyTitle'),
    loading: $('loading'),
    search: $('searchInput'),
    searchWrap: document.querySelector('.search'),
    clockTime: $('clockTime'),
    clockDate: $('clockDate'),
    backdrop: $('backdropImg'),
    stageBackdrop: $('stageBackdropImg'),
    stageBackdropB: $('stageBackdropImgB'),
    folderOverlay: $('folderOverlay'),
    folderPanel: $('folderPanel'),
    folderName: $('folderName'),
    folderNameInput: $('folderNameInput'),
    folderGrid: $('folderGrid'),
    folderEmpty: $('folderEmpty'),
    btnRenameFolder: $('btnRenameFolder'),
    btnDeleteFolder: $('btnDeleteFolder'),
    btnCloseFolder: $('btnCloseFolder'),
    btnAddToFolder: $('btnAddToFolder'),
    btnAddApp: $('btnAddApp'),
    btnNewFolder: $('btnNewFolder'),
    homeTools: $('homeTools'),
    toast: $('toast'),
    pickerOverlay: $('pickerOverlay'),
    pickerTitle: $('pickerTitle'),
    pickerInput: $('pickerInput'),
    pickerResults: $('pickerResults'),
    pickerEmpty: $('pickerEmpty'),
    btnClosePicker: $('btnClosePicker'),
    btnSettings: $('btnSettings'),
    settingsOverlay: $('settingsOverlay'),
    settingsPanel: $('settingsPanel'),
    btnCloseSettings: $('btnCloseSettings'),
    settingsCurrent: $('settingsCurrent'),
    themeGrid: $('themeGrid'),
    glassTuning: $('glassTuning'),
    btnGlassReset: $('btnGlassReset'),
    glassFrost: $('glassFrost'),
    glassFrostVal: $('glassFrostVal'),
    glassRefraction: $('glassRefraction'),
    glassRefractionVal: $('glassRefractionVal'),
    glassTint: $('glassTint'),
    glassTintVal: $('glassTintVal'),
    glassSaturation: $('glassSaturation'),
    glassSaturationVal: $('glassSaturationVal'),
    contextMenu: $('contextMenu')
  };

  const state = {
    apps: [],             // 全部应用，仅搜索 / 添加面板使用
    appIndex: new Map(),
    layout: { showAllApps: false, items: [] },
    filtered: [],
    page: 0,
    pageCount: 0,
    selected: -1,
    query: '',
    searchMode: false,
    launching: false,
    folderOpenId: null,
    picker: null,         // { target: 'root' | folderId, matches: [], index }
    drag: null,           // { scope: 'root' | 'folder', index, folderId? }
    renaming: false,
    settingsOpen: false,
    toastTimer: null,
    themeId: 'midnight',
    appliedTheme: null,
    contextMenu: null,
    glassLook: { frost: 24, tint: 34, refraction: 67, saturation: 62 }
  };

  const nameCollator = new Intl.Collator('zh-Hans-CN', { numeric: true, sensitivity: 'base' });
  const searchKeyCache = new Map();
  const RECENT_KEY = 'lumen.recent.v1';
  const THEME_KEY = 'lumen.theme.preset.v1';
  const LEGACY_THEME_KEY = 'lumen.theme.v1';
  // v3: dark smoked glass matching lumen-bar-native's approved look (frost 24 /
  // tint 34 on the dark material). Drops the earlier light/clear saved looks.
  const GLASS_LOOK_KEY = 'lumen.glass.look.v3';
  const DEFAULT_GLASS_LOOK = { frost: 24, tint: 34, refraction: 67, saturation: 62 };
  const GLASS_LOOK_FIELDS = [
    { key: 'frost', input: 'glassFrost', out: 'glassFrostVal' },
    { key: 'refraction', input: 'glassRefraction', out: 'glassRefractionVal' },
    { key: 'tint', input: 'glassTint', out: 'glassTintVal' },
    { key: 'saturation', input: 'glassSaturation', out: 'glassSaturationVal' }
  ];
  let uidSeq = 0;

  /* ─────────────── pinyin search keys ─────────────── */
  function pinyinOf(text, pattern) {
    try {
      if (window.pinyinPro && typeof window.pinyinPro.pinyin === 'function') {
        const opts = { toneType: 'none', type: 'array' };
        if (pattern) opts.pattern = pattern;
        const parts = window.pinyinPro.pinyin(text, opts);
        if (Array.isArray(parts)) return parts.join('');
      }
    } catch (_) { /* fall through */ }
    return '';
  }

  function searchKeyFor(app) {
    if (searchKeyCache.has(app.appId)) return searchKeyCache.get(app.appId);
    const lower = app.name.toLocaleLowerCase();
    const full = pinyinOf(app.name, null).toLowerCase();
    const initials = pinyinOf(app.name, 'first').toLowerCase();
    const key = [lower, full, initials].filter(Boolean).join(' ');
    searchKeyCache.set(app.appId, key);
    return key;
  }

  function hueFor(name) {
    let h = 0;
    for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) % 360;
    return 205 + (h % 95);
  }

  /* ─────────────── helpers ─────────────── */
  function runtimeFolderId() {
    return 'f_' + Date.now().toString(36) + '_' + (++uidSeq).toString(36);
  }

  function cloneLayout() {
    return JSON.parse(JSON.stringify(state.layout));
  }

  function normalizeApp(a) {
    return { type: 'app', name: String(a.name || ''), appId: String(a.appId || ''), icon: a.icon || null };
  }

  function normalizeLayout(layout) {
    if (!layout || !Array.isArray(layout.items)) return { showAllApps: false, items: [] };
    const items = [];
    for (const it of layout.items) {
      if (!it) continue;
      if (it.type === 'folder') {
        items.push({
          type: 'folder',
          id: it.id ? String(it.id) : runtimeFolderId(),
          name: it.name || '文件夹',
          items: (Array.isArray(it.items) ? it.items : []).filter((a) => a && a.appId).map(normalizeApp)
        });
      } else if (it.appId) {
        items.push(normalizeApp(it));
      }
    }
    return { showAllApps: !!layout.showAllApps, items };
  }

  function currentFolder() {
    if (!state.folderOpenId) return null;
    return state.layout.items.find((it) => it.type === 'folder' && it.id === state.folderOpenId) || null;
  }

  function iconFor(item) {
    if (!item) return null;
    if (item.type === 'app' || item.appId) {
      const fresh = state.appIndex.get(item.appId);
      if (fresh && fresh.icon) return fresh.icon;
    }
    return item.icon || null;
  }

  function showToast(message, ms = 2000, kind = 'info') {
    if (!el.toast) return;
    clearTimeout(state.toastTimer);
    el.toast.textContent = message;
    el.toast.classList.toggle('error', kind === 'error');
    el.toast.hidden = false;
    state.toastTimer = setTimeout(() => { el.toast.hidden = true; }, ms);
  }

  /* ─────────────── appearance: six themes, persisted locally ─────────────── */
  const THEMES = Object.freeze([
    { id: 'midnight', name: '午夜蓝', scheme: 'dark' },
    { id: 'glass', name: '液态玻璃', scheme: 'dark' },
    { id: 'aurora', name: '极光', scheme: 'dark' },
    { id: 'dusk', name: '暮霞', scheme: 'dark' },
    { id: 'frost', name: '霜白', scheme: 'light' },
    { id: 'noir', name: '黑金', scheme: 'dark' }
  ]);
  const DEFAULT_THEME = 'midnight';
  let liquidSurfaceSeq = 0;

  function themeById(id) {
    return THEMES.find((theme) => theme.id === id) || THEMES[0];
  }

  function readSavedTheme() {
    try {
      const saved = localStorage.getItem(THEME_KEY);
      if (THEMES.some((theme) => theme.id === saved)) return saved;
      const legacy = localStorage.getItem(LEGACY_THEME_KEY);
      if (legacy === 'light') return 'frost';
    } catch (_) {}
    return DEFAULT_THEME;
  }

  /* ─────────────── liquid-glass tuning ─────────────── */
  function readGlassLook() {
    try {
      const raw = localStorage.getItem(GLASS_LOOK_KEY);
      if (raw) {
        const parsed = JSON.parse(raw);
        const look = {};
        for (const f of GLASS_LOOK_FIELDS) {
          const v = Number(parsed[f.key]);
          look[f.key] = Number.isFinite(v) ? Math.max(0, Math.min(100, Math.round(v))) : DEFAULT_GLASS_LOOK[f.key];
        }
        return look;
      }
    } catch (_) {}
    return { ...DEFAULT_GLASS_LOOK };
  }

  let glassLookRaf = 0;
  function pushGlassLook() {
    if (typeof window.lumen.setGlassLook !== 'function') return;
    const look = state.glassLook;
    try {
      const p = window.lumen.setGlassLook({ frost: look.frost, tint: look.tint, refraction: look.refraction, saturation: look.saturation });
      if (p && typeof p.catch === 'function') p.catch(() => {});
    } catch (_) {}
  }
  function scheduleGlassLook() {
    if (glassLookRaf) return;
    glassLookRaf = requestAnimationFrame(() => { glassLookRaf = 0; pushGlassLook(); });
  }
  function saveGlassLook() {
    try { localStorage.setItem(GLASS_LOOK_KEY, JSON.stringify(state.glassLook)); } catch (_) {}
  }
  function syncGlassTuningUI() {
    for (const f of GLASS_LOOK_FIELDS) {
      const input = el[f.input];
      const out = el[f.out];
      if (input) input.value = String(state.glassLook[f.key]);
      if (out) out.textContent = String(state.glassLook[f.key]);
    }
  }
  function buildGlassTuning() {
    if (!el.glassTuning) return;
    for (const f of GLASS_LOOK_FIELDS) {
      const input = el[f.input];
      const out = el[f.out];
      if (!input) continue;
      input.addEventListener('input', () => {
        const v = Math.max(0, Math.min(100, Math.round(Number(input.value) || 0)));
        state.glassLook[f.key] = v;
        if (out) out.textContent = String(v);
        saveGlassLook();
        scheduleGlassLook();
      });
    }
    if (el.btnGlassReset) el.btnGlassReset.addEventListener('click', () => {
      state.glassLook = { ...DEFAULT_GLASS_LOOK };
      syncGlassTuningUI();
      saveGlassLook();
      pushGlassLook();
    });
    syncGlassTuningUI();
  }

  function syncGlassSurface(enabled) {
    const html = document.documentElement;
    if (typeof window.lumen.setGlassSurface !== 'function') return;
    const seq = ++liquidSurfaceSeq;
    try {
      Promise.resolve(window.lumen.setGlassSurface(enabled)).then((ok) => {
        if (seq !== liquidSurfaceSeq) return;
        const active = Boolean(ok) && enabled;
        html.classList.toggle('native-liquid', active);
        html.dataset.surface = active ? 'native-liquid' : 'css';
        if (active) pushGlassLook();
      }).catch(() => {
        if (seq !== liquidSurfaceSeq) return;
        html.classList.remove('native-liquid');
        html.dataset.surface = 'css';
      });
    } catch (_) {}
  }

  function applyTheme() {
    const theme = themeById(state.themeId);
    state.themeId = theme.id;
    const html = document.documentElement;
    html.dataset.theme = theme.scheme;
    html.dataset.themePreset = theme.id;
    html.classList.toggle('theme-custom', theme.id !== 'midnight' && theme.id !== 'frost');
    const colorScheme = document.querySelector('meta[name="color-scheme"]');
    if (colorScheme) colorScheme.content = theme.scheme;
    delete html.dataset.themePref;
    if (el.settingsCurrent) el.settingsCurrent.textContent = `当前：${theme.name}`;
    if (el.themeGrid) {
      for (const card of el.themeGrid.querySelectorAll('.theme-card')) {
        const active = card.dataset.themeCard === theme.id;
        card.classList.toggle('is-active', active);
        card.setAttribute('aria-checked', active ? 'true' : 'false');
        card.tabIndex = active ? 0 : -1;
      }
    }
    if (el.btnSettings) el.btnSettings.title = `外观设置 · ${theme.name}`;
    if (state.appliedTheme !== theme.scheme && typeof window.lumen.setTheme === 'function') {
      state.appliedTheme = theme.scheme;
      try {
        const pending = window.lumen.setTheme(theme.scheme);
        if (pending && typeof pending.catch === 'function') pending.catch(() => {});
      } catch (_) {}
    }
    syncGlassSurface(theme.id === 'glass');
    if (el.glassTuning) {
      el.glassTuning.hidden = theme.id !== 'glass';
      if (theme.id === 'glass') syncGlassTuningUI();
    }
  }

  function setTheme(id) {
    const theme = themeById(id);
    const changed = state.themeId !== theme.id;
    state.themeId = theme.id;
    try { localStorage.setItem(THEME_KEY, theme.id); } catch (_) {}
    applyTheme();
    return changed;
  }

  function buildThemeGallery() {
    const grid = el.themeGrid;
    if (!grid) return;
    grid.innerHTML = '';
    for (const theme of THEMES) {
      const card = document.createElement('button');
      card.type = 'button';
      card.className = 'theme-card';
      card.dataset.themeCard = theme.id;
      card.setAttribute('role', 'radio');
      card.setAttribute('aria-label', theme.name);

      const preview = document.createElement('span');
      preview.className = 'tp-preview';
      preview.setAttribute('aria-hidden', 'true');
      const panel = document.createElement('span');
      panel.className = 'tp-panel';
      const head = document.createElement('span');
      head.className = 'tp-head';
      const search = document.createElement('span');
      search.className = 'tp-search';
      const clock = document.createElement('span');
      clock.className = 'tp-clock';
      head.append(search, clock);
      const tiles = document.createElement('span');
      tiles.className = 'tp-tiles';
      for (let i = 0; i < 6; i++) tiles.appendChild(document.createElement('i'));
      panel.append(head, tiles);
      preview.appendChild(panel);

      const meta = document.createElement('span');
      meta.className = 'tp-meta';
      const name = document.createElement('span');
      name.className = 'tp-name';
      name.textContent = theme.name;
      const tick = document.createElement('span');
      tick.className = 'tp-tick';
      tick.setAttribute('aria-hidden', 'true');
      tick.innerHTML = '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12.5 4.2 4.2L19 7"/></svg>';
      meta.append(name, tick);
      card.append(preview, meta);
      card.addEventListener('click', () => setTheme(theme.id));
      grid.appendChild(card);
    }
  }

  function moveThemeFocus(step) {
    if (!el.themeGrid) return;
    const cards = [...el.themeGrid.querySelectorAll('.theme-card')];
    if (!cards.length) return;
    const current = cards.findIndex((card) => card.classList.contains('is-active'));
    const from = current >= 0 ? current : 0;
    const next = (from + step + cards.length) % cards.length;
    setTheme(cards[next].dataset.themeCard);
    cards[next].focus({ preventScroll: true });
  }

  function openSettings() {
    if (!el.settingsOverlay) return;
    closeContextMenu();
    closePicker();
    closeFolder();
    state.settingsOpen = true;
    el.settingsOverlay.hidden = false;
    el.btnSettings.setAttribute('aria-expanded', 'true');
    requestAnimationFrame(() => {
      const active = el.themeGrid && el.themeGrid.querySelector('.theme-card.is-active');
      if (active) active.focus({ preventScroll: true });
    });
  }

  function closeSettings(restoreFocus = true) {
    if (!el.settingsOverlay) return;
    const wasOpen = state.settingsOpen;
    state.settingsOpen = false;
    el.settingsOverlay.hidden = true;
    el.btnSettings.setAttribute('aria-expanded', 'false');
    if (restoreFocus && wasOpen) el.btnSettings.focus({ preventScroll: true });
  }

  /* ─────────────── apps & layout ─────────────── */
  function setApps(apps) {
    if (!Array.isArray(apps)) return;
    const deduped = [];
    const seen = new Set();
    for (const a of apps) {
      if (!a || !a.name || !a.appId) continue;
      const id = String(a.appId);
      if (seen.has(id)) continue;
      seen.add(id);
      deduped.push({ type: 'app', name: String(a.name), appId: id, icon: a.icon || null, target: a.target || null });
    }
    deduped.sort((a, b) => nameCollator.compare(a.name, b.name));
    state.apps = deduped;
    state.appIndex = new Map(deduped.map((a) => [a.appId, a]));
    searchKeyCache.clear();
    applyFilter();
    if (state.folderOpenId && currentFolder()) renderFolder();
    if (state.picker) refreshPicker();
  }

  // External layout.json edits only (hot reload). Our own saves use the canonical return value directly.
  function setLayout(layout) {
    if (!layout || !Array.isArray(layout.items)) return;
    state.layout = normalizeLayout(layout);
    closeFolder();
    closePicker();
    applyFilter();
  }

  function baseItems() {
    return state.layout.showAllApps ? state.apps.slice() : state.layout.items.slice();
  }

  function getFiltered() {
    const q = state.query.trim().toLowerCase();
    if (!q) return baseItems();
    const tokens = q.split(/\s+/).filter(Boolean);
    return state.apps.filter((app) => {
      const key = searchKeyFor(app);
      return tokens.every((t) => key.includes(t));
    });
  }

  function applyFilter() {
    state.query = el.search.value || '';
    state.searchMode = state.query.trim().length > 0;
    el.stage.classList.toggle('searching', state.searchMode);
    el.searchWrap.classList.toggle('is-empty', state.query.length === 0);
    state.filtered = getFiltered();
    state.page = 0;
    state.selected = -1;
    renderAll();
  }

  /* ─────────────── rendering ─────────────── */
  function makeTile(item, index, scope) {
    const tile = document.createElement('div');
    tile.className = 'tile' + (item.type === 'folder' ? ' folder' : '');
    tile.dataset.index = String(index);
    tile.dataset.scope = scope;
    tile.setAttribute('role', 'button');
    tile.setAttribute('aria-label', item.name);

    const icon = document.createElement('span');
    icon.className = 'icon';
    if (item.type === 'folder') {
      icon.appendChild(makeFolderIcon(item));
    } else {
      const src = iconFor(item);
      if (src) {
        const img = document.createElement('img');
        img.alt = '';
        img.draggable = false;
        img.decoding = 'async';
        img.src = src;
        img.addEventListener('error', () => {
          img.remove();
          icon.appendChild(makeFallback(item.name));
        }, { once: true });
        icon.appendChild(img);
      } else {
        icon.appendChild(makeFallback(item.name));
      }
    }

    const label = document.createElement('span');
    label.className = 'label';
    label.textContent = item.name;
    tile.appendChild(icon);
    tile.appendChild(label);

    // Hover “×”：主页根级应用 → 从主页移除；文件夹内应用 → 移出文件夹。
    if (item.type === 'app' && (scope === 'root' || scope === 'folder')) {
      const action = document.createElement('button');
      action.type = 'button';
      action.className = 'tile-action';
      action.dataset.action = 'remove';
      action.dataset.scope = scope;
      action.draggable = false;
      action.title = scope === 'root' ? '从主页移除（仍可在搜索里找到）' : '移出文件夹';
      action.setAttribute('aria-label', action.title);
      action.innerHTML = '<svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2.3" stroke-linecap="round"><path d="M6 6l12 12M18 6 6 18"/></svg>';
      tile.appendChild(action);
    }

    if (scope === 'root' || scope === 'folder') {
      tile.draggable = true;
      tile.addEventListener('dragstart', (ev) => onDragStart(ev, scope, index, tile));
      tile.addEventListener('dragend', clearDragVisuals);
      tile.addEventListener('dragover', (ev) => onDragOverTile(ev, scope, index, item, tile));
      tile.addEventListener('dragleave', (ev) => {
        if (!ev.relatedTarget || !tile.contains(ev.relatedTarget)) {
          tile.classList.remove('drop-target', 'drop-before', 'drop-after');
        }
      });
      tile.addEventListener('drop', (ev) => onDropOnTile(ev, scope, index, item, tile));
    }
    return tile;
  }

  function makeFolderIcon(folder) {
    const box = document.createElement('span');
    box.className = 'folder-icon';
    const kids = (folder.items || []).slice(0, 9);
    for (let i = 0; i < 9; i++) {
      const kid = kids[i];
      const src = kid ? iconFor(kid) : null;
      if (src) {
        const img = document.createElement('img');
        img.alt = '';
        img.draggable = false;
        img.decoding = 'async';
        img.src = src;
        img.addEventListener('error', () => {
          img.replaceWith(Object.assign(document.createElement('span'), { className: 'mini-empty' }));
        }, { once: true });
        box.appendChild(img);
      } else {
        const blank = document.createElement('span');
        blank.className = 'mini-empty';
        box.appendChild(blank);
      }
    }
    return box;
  }

  function makeFallback(name) {
    const span = document.createElement('span');
    span.className = 'fallback';
    span.style.setProperty('--hue', String(hueFor(name)));
    span.textContent = Array.from(name.trim())[0] || '?';
    return span;
  }

  function renderAll() {
    const frag = document.createDocumentFragment();
    el.track.innerHTML = '';
    el.track.style.transform = 'translate3d(0,0,0)';

    if (!state.filtered.length) {
      el.empty.hidden = false;
      el.emptyTitle.textContent = state.searchMode ? `没有找到「${state.query.trim()}」` : '主页还是空的';
      el.loading.hidden = true;
      return;
    }
    el.empty.hidden = true;
    el.loading.hidden = true;

    if (state.searchMode) {
      const page = document.createElement('div');
      page.className = 'page search-page';
      const grid = document.createElement('div');
      grid.className = 'tiles';
      state.filtered.forEach((item, i) => grid.appendChild(makeTile(item, i, 'search')));
      page.appendChild(grid);
      frag.appendChild(page);
      el.track.appendChild(frag);
      state.pageCount = 1;
      state.page = 0;
      updateSelection(false);
      return;
    }

    state.pageCount = Math.max(1, Math.ceil(state.filtered.length / PER_PAGE));
    if (state.page >= state.pageCount) state.page = state.pageCount - 1;
    for (let p = 0; p < state.pageCount; p++) {
      const page = document.createElement('div');
      page.className = 'page';
      const grid = document.createElement('div');
      grid.className = 'tiles layout-grid';
      const slice = state.filtered.slice(p * PER_PAGE, (p + 1) * PER_PAGE);
      slice.forEach((item, i) => grid.appendChild(makeTile(item, p * PER_PAGE + i, 'root')));
      page.appendChild(grid);
      frag.appendChild(page);
    }
    el.track.appendChild(frag);
    applyPageTransform();
    updateSelection(false);
  }

  function applyPageTransform() {
    if (state.searchMode) {
      el.track.style.transform = 'translate3d(0,0,0)';
      return;
    }
    el.track.style.transform = `translate3d(${-state.page * 100}%,0,0)`;
  }

  function goToPage(page) {
    if (state.searchMode) return;
    const clamped = Math.max(0, Math.min(state.pageCount - 1, page));
    if (clamped === state.page) return;
    state.page = clamped;
    state.selected = -1;
    applyPageTransform();
  }

  function updateSelection(scroll) {
    const prev = el.track.querySelector('.tile.selected');
    if (prev) prev.classList.remove('selected');
    if (state.selected < 0 || state.selected >= state.filtered.length) return;
    const tile = el.track.querySelector(`.tile[data-index="${state.selected}"]`);
    if (!tile) return;
    tile.classList.add('selected');
    if (scroll) tile.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  function selectIndex(index, { scroll = true } = {}) {
    if (!state.filtered.length) return;
    const last = state.filtered.length - 1;
    let next = index;
    if (next < 0) next = last;
    if (next > last) next = 0;
    state.selected = next;
    if (!state.searchMode) {
      const wantedPage = Math.floor(next / PER_PAGE);
      if (wantedPage !== state.page) {
        state.page = wantedPage;
        applyPageTransform();
      }
    }
    updateSelection(scroll);
  }

  function moveSelection(delta) {
    if (!state.filtered.length) return;
    if (state.selected < 0) {
      selectIndex(state.searchMode ? 0 : state.page * PER_PAGE);
      return;
    }
    selectIndex(state.selected + delta);
  }

  /* ─────────────── persistence ─────────────── */
  function outgoingLayout() {
    return {
      showAllApps: !!state.layout.showAllApps,
      items: state.layout.items.map((it) => {
        if (it.type === 'folder') {
          return {
            type: 'folder', id: it.id, name: it.name,
            items: it.items.map((a) => ({ type: 'app', appId: a.appId, name: a.name }))
          };
        }
        return { type: 'app', appId: it.appId, name: it.name };
      })
    };
  }

  function refreshView() {
    applyFilter();
    if (state.folderOpenId) {
      if (currentFolder()) renderFolder();
      else closeFolder();
    }
  }

  // Optimistic UI, canonical Rust sanitize/write, rollback to snapshot on any failure.
  async function applyMutation(mutator) {
    const snapshotLayout = JSON.stringify(state.layout);
    const snapshotFolder = state.folderOpenId;
    try {
      mutator();
      refreshView();
      const canonical = await window.lumen.saveLayout(outgoingLayout());
      state.layout = normalizeLayout(canonical);
      if (state.folderOpenId && !currentFolder()) state.folderOpenId = null;
      refreshView();
      return true;
    } catch (err) {
      state.layout = JSON.parse(snapshotLayout);
      state.folderOpenId = snapshotFolder;
      refreshView();
      showToast('保存失败：' + (err && err.message ? err.message : err), 3400, 'error');
      return false;
    }
  }

  function removeRootApp(index) {
    const item = state.layout.items[index];
    if (!item || item.type !== 'app') return;
    applyMutation(() => { state.layout.items.splice(index, 1); }).then((ok) => {
      if (ok) showToast(`已从主页移除「${item.name}」，搜索里仍能找到`, 2000);
    });
  }

  function removeFolderItem(folderId, index) {
    const folder = state.layout.items.find((it) => it.type === 'folder' && it.id === folderId);
    const item = folder && folder.items[index];
    if (!item) return;
    applyMutation(() => {
      const f = state.layout.items.find((it) => it.type === 'folder' && it.id === folderId);
      if (f) f.items.splice(index, 1);
    }).then((ok) => { if (ok) showToast(`已移出「${item.name}」`, 1700); });
  }

  function renameFolderCommit(raw) {
    const folder = currentFolder();
    if (!folder) return;
    const next = String(raw || '').trim().slice(0, 32);
    if (!next || next === folder.name) { renderFolder(); return; }
    applyMutation(() => {
      const f = state.layout.items.find((it) => it.type === 'folder' && it.id === state.folderOpenId);
      if (f) f.name = next;
    });
  }

  function deleteCurrentFolder() {
    const folder = currentFolder();
    if (!folder) return;
    const id = folder.id;
    const index = state.layout.items.findIndex((it) => it.type === 'folder' && it.id === id);
    if (index < 0) return;
    const freed = folder.items.length;
    const name = folder.name;
    closeFolder();
    applyMutation(() => {
      const items = state.layout.items;
      const at = items.findIndex((it) => it.type === 'folder' && it.id === id);
      if (at < 0) return;
      const f = items[at];
      const restored = f.items.map((a) => normalizeApp(a));
      items.splice(at, 1, ...restored);
    }).then((ok) => {
      if (ok) showToast(freed ? `已删除文件夹「${name}」，${freed} 个应用移回主页` : `已删除空文件夹「${name}」`, 2200);
    });
  }

  async function createFolder() {
    const names = new Set(state.layout.items.filter((it) => it.type === 'folder').map((it) => it.name));
    let name = '新建文件夹';
    let n = 2;
    while (names.has(name)) { name = `新建文件夹 ${n++}`; }
    const id = runtimeFolderId();
    const ok = await applyMutation(() => {
      state.layout.items.push({ type: 'folder', id, name, items: [] });
    });
    if (!ok) return;
    const created = state.layout.items.find((it) => it.type === 'folder' && it.id === id);
    if (created) {
      openFolder(created);
      startRename();
    }
  }

  /* ─────────────── folder panel ─────────────── */
  function openFolder(item) {
    if (!item || !item.id) return;
    closePicker();
    state.folderOpenId = item.id;
    state.renaming = false;
    el.folderOverlay.classList.remove('drop-out');
    renderFolder();
    el.folderOverlay.hidden = false;
  }

  function renderFolder() {
    const folder = currentFolder();
    if (!folder) return;
    if (!state.renaming) {
      el.folderName.textContent = folder.name;
      el.folderName.hidden = false;
      el.folderNameInput.hidden = true;
    }
    el.folderGrid.innerHTML = '';
    folder.items.forEach((a, i) => el.folderGrid.appendChild(makeTile(a, i, 'folder')));
    const empty = folder.items.length === 0;
    el.folderGrid.hidden = empty;
    el.folderEmpty.hidden = !empty;
  }

  function closeFolder() {
    state.folderOpenId = null;
    state.renaming = false;
    if (!el.folderOverlay) return;
    el.folderOverlay.hidden = true;
    el.folderOverlay.classList.remove('drop-out');
    if (el.folderName) { el.folderName.hidden = false; el.folderNameInput.hidden = true; }
  }

  function startRename() {
    const folder = currentFolder();
    if (!folder) return;
    state.renaming = true;
    el.folderName.hidden = true;
    el.folderNameInput.hidden = false;
    el.folderNameInput.value = folder.name;
    el.folderNameInput.focus();
    el.folderNameInput.select();
  }

  function finishRename(commit) {
    if (!state.renaming) return;
    const raw = el.folderNameInput.value;
    state.renaming = false;
    el.folderNameInput.hidden = true;
    el.folderName.hidden = false;
    if (commit) renameFolderCommit(raw);
    else renderFolder();
  }

  /* ─────────────── picker (add app) ─────────────── */
  function appLocation(appId) {
    for (const it of state.layout.items) {
      if (it.type === 'app' && it.appId === appId) return '主页';
      if (it.type === 'folder' && it.items.some((a) => a.appId === appId)) return '「' + it.name + '」';
    }
    return '未放入主页';
  }

  function pickerAvailableApps() {
    if (!state.picker) return [];
    const target = state.picker.target;
    let present;
    if (target === 'root') {
      present = new Set(state.layout.items.filter((it) => it.type === 'app').map((it) => it.appId));
    } else {
      const folder = state.layout.items.find((it) => it.type === 'folder' && it.id === target);
      if (!folder) return [];
      present = new Set(folder.items.map((a) => a.appId));
    }
    return state.apps.filter((app) => !present.has(app.appId));
  }

  function openPicker(target) {
    if (target !== 'root') {
      const folder = state.layout.items.find((it) => it.type === 'folder' && it.id === target);
      if (!folder) return;
      el.pickerTitle.textContent = `添加到「${folder.name}」`;
    } else {
      el.pickerTitle.textContent = '添加到主页';
    }
    state.picker = { target, matches: [], index: 0 };
    el.pickerInput.value = '';
    el.pickerResults.innerHTML = '';
    el.pickerOverlay.hidden = false;
    refreshPicker();
    setTimeout(() => { el.pickerInput.focus(); el.pickerInput.select(); }, 30);
  }

  function closePicker() {
    state.picker = null;
    if (el.pickerOverlay) el.pickerOverlay.hidden = true;
  }

  function refreshPicker() {
    if (!state.picker) return;
    const q = el.pickerInput.value.trim().toLowerCase();
    const tokens = q.split(/\s+/).filter(Boolean);
    const available = pickerAvailableApps();
    const matches = tokens.length ? available.filter((app) => {
      const key = searchKeyFor(app);
      return tokens.every((t) => key.includes(t));
    }) : available;
    state.picker.matches = matches;
    state.picker.index = matches.length ? Math.min(state.picker.index, matches.length - 1) : 0;
    el.pickerResults.innerHTML = '';
    matches.forEach((app, i) => {
      const row = document.createElement('button');
      row.type = 'button';
      row.className = 'picker-item';
      row.dataset.idx = String(i);
      const src = iconFor(app);
      if (src) {
        const img = document.createElement('img');
        img.alt = '';
        img.draggable = false;
        img.src = src;
        img.addEventListener('error', () => { img.replaceWith(makePickerFallback(app.name)); }, { once: true });
        row.appendChild(img);
      } else {
        row.appendChild(makePickerFallback(app.name));
      }
      const name = document.createElement('span');
      name.className = 'pi-name';
      name.textContent = app.name;
      const loc = document.createElement('span');
      loc.className = 'pi-loc';
      loc.textContent = appLocation(app.appId);
      const plus = document.createElement('span');
      plus.className = 'pi-plus';
      plus.textContent = '+';
      row.appendChild(name);
      row.appendChild(loc);
      row.appendChild(plus);
      row.addEventListener('click', () => choosePicker(app.appId));
      el.pickerResults.appendChild(row);
    });
    el.pickerEmpty.hidden = matches.length > 0;
    el.pickerResults.hidden = matches.length === 0;
    updatePickerSelection(false);
  }

  function makePickerFallback(name) {
    const span = document.createElement('span');
    span.className = 'pi-fallback';
    span.style.setProperty('--hue', String(hueFor(name)));
    span.textContent = Array.from(String(name).trim())[0] || '?';
    return span;
  }

  function updatePickerSelection(scroll) {
    if (!state.picker) return;
    el.pickerResults.querySelectorAll('.picker-item.selected').forEach((n) => n.classList.remove('selected'));
    const row = el.pickerResults.querySelector(`.picker-item[data-idx="${state.picker.index}"]`);
    if (!row) return;
    row.classList.add('selected');
    if (scroll) row.scrollIntoView({ block: 'nearest' });
  }

  function movePicker(delta) {
    if (!state.picker || !state.picker.matches.length) return;
    const n = state.picker.matches.length;
    state.picker.index = (state.picker.index + delta + n) % n;
    updatePickerSelection(true);
  }

  function choosePicker(appId) {
    if (!state.picker) return;
    const target = state.picker.target;
    closePicker();
    pickerAdd(target, appId);
  }

  function pickerAdd(target, appId) {
    if (!appId) return;
    if (target === 'root') {
      if (state.layout.items.some((it) => it.type === 'app' && it.appId === appId)) return;
      applyMutation(() => {
        const app = state.appIndex.get(appId);
        if (!app) return;
        state.layout.items.push(normalizeApp(app));
      }).then((ok) => {
        if (ok) showToast(`已添加到主页：「${(state.appIndex.get(appId) || {}).name || appId}」`, 1800);
      });
      return;
    }
    const folder = state.layout.items.find((it) => it.type === 'folder' && it.id === target);
    if (!folder || folder.items.some((a) => a.appId === appId)) return;
    const folderName = folder.name;
    applyMutation(() => {
      const f = state.layout.items.find((it) => it.type === 'folder' && it.id === target);
      const app = state.appIndex.get(appId);
      if (!f || !app) return;
      if (!f.items.some((a) => a.appId === appId)) f.items.push(normalizeApp(app));
    }).then((ok) => {
      if (ok) showToast(`已添加到「${folderName}」`, 1700);
    });
  }

  /* ─────────────── drag & drop editing ─────────────── */
  function clearDropIndicators() {
    document.querySelectorAll('.tile.drop-target, .tile.drop-before, .tile.drop-after').forEach((t) => {
      t.classList.remove('drop-target', 'drop-before', 'drop-after');
    });
    el.folderOverlay.classList.remove('drop-out');
  }

  function clearDragVisuals() {
    clearDropIndicators();
    document.querySelectorAll('.tile.dragging').forEach((t) => t.classList.remove('dragging'));
    state.drag = null;
  }

  function onDragStart(ev, scope, index, tile) {
    if (state.renaming || state.picker || state.searchMode) { ev.preventDefault(); return; }
    state.drag = { scope, index, folderId: scope === 'folder' ? state.folderOpenId : null };
    ev.dataTransfer.effectAllowed = 'move';
    try { ev.dataTransfer.setData('text/plain', JSON.stringify(state.drag)); } catch (_) {}
    tile.classList.add('dragging');
  }

  function onDragOverTile(ev, scope, index, item, tile) {
    const drag = state.drag;
    if (!drag) return;
    let pos = null;
    if (drag.scope === 'root' && scope === 'root') {
      const src = state.layout.items[drag.index];
      if (!src || drag.index === index) return;
      if (src.type === 'app' && item.type === 'folder') pos = 'into';
      else {
        const rect = tile.getBoundingClientRect();
        pos = ev.clientX < rect.left + rect.width / 2 ? 'before' : 'after';
      }
    } else if (drag.scope === 'folder' && scope === 'folder' && drag.folderId === state.folderOpenId) {
      if (drag.index === index) return;
      const rect = tile.getBoundingClientRect();
      pos = ev.clientX < rect.left + rect.width / 2 ? 'before' : 'after';
    } else {
      return;
    }
    ev.preventDefault();
    ev.stopPropagation();
    ev.dataTransfer.dropEffect = 'move';
    clearDropIndicators();
    const cls = pos === 'into' ? 'drop-target' : pos === 'before' ? 'drop-before' : 'drop-after';
    tile.classList.add(cls);
    tile.dataset.dropPos = pos;
  }

  function onDropOnTile(ev, scope, index, item, tile) {
    const drag = state.drag;
    if (!drag) return;
    ev.preventDefault();
    ev.stopPropagation();
    const pos = tile.dataset.dropPos || 'after';
    clearDragVisuals();
    if (drag.scope === 'root' && scope === 'root') {
      if (pos === 'into') moveRootAppIntoFolder(drag.index, index);
      else moveRootItem(drag.index, index, pos);
    } else if (drag.scope === 'folder' && scope === 'folder' && drag.folderId === state.folderOpenId) {
      moveFolderItem(drag.folderId, drag.index, index, pos);
    }
  }

  function itemKey(it) {
    return it.type === 'folder' ? 'f:' + it.id : 'a:' + it.appId;
  }

  function moveRootItem(sourceIndex, targetIndex, pos) {
    if (sourceIndex === targetIndex) return;
    const items = state.layout.items;
    if (!items[sourceIndex] || !items[targetIndex]) return;
    if (pos !== 'before' && pos !== 'after') return;
    const targetKey = itemKey(items[targetIndex]);
    applyMutation(() => {
      const list = state.layout.items;
      const [moved] = list.splice(sourceIndex, 1);
      const at = list.findIndex((it) => itemKey(it) === targetKey);
      if (at < 0) { list.splice(sourceIndex, 0, moved); return; }
      list.splice(pos === 'before' ? at : at + 1, 0, moved);
    });
  }

  function moveRootAppIntoFolder(sourceIndex, targetIndex) {
    const src = state.layout.items[sourceIndex];
    const target = state.layout.items[targetIndex];
    if (!src || !target || src.type !== 'app' || target.type !== 'folder') return;
    const folderId = target.id;
    const folderName = target.name;
    applyMutation(() => {
      const list = state.layout.items;
      const [moved] = list.splice(sourceIndex, 1);
      const folder = list.find((it) => it.type === 'folder' && it.id === folderId);
      if (!folder || moved.type !== 'app') return;
      if (!folder.items.some((a) => a.appId === moved.appId)) folder.items.push(normalizeApp(moved));
    }).then((ok) => {
      if (ok) showToast(`已把「${src.name}」放进「${folderName}」`, 1900);
    });
  }

  function moveFolderItem(folderId, sourceIndex, targetIndex, pos) {
    if (sourceIndex === targetIndex) return;
    const folder = currentFolder();
    if (!folder || folder.id !== folderId) return;
    const target = folder.items[targetIndex];
    if (!target) return;
    const targetKey = target.appId;
    applyMutation(() => {
      const f = state.layout.items.find((it) => it.type === 'folder' && it.id === folderId);
      if (!f) return;
      const [moved] = f.items.splice(sourceIndex, 1);
      const at = f.items.findIndex((a) => a.appId === targetKey);
      if (at < 0) { f.items.splice(sourceIndex, 0, moved); return; }
      f.items.splice(pos === 'before' ? at : at + 1, 0, moved);
    });
  }

  function moveFolderItemToRoot(folderId, index) {
    const folder = currentFolder();
    const item = folder && folder.items[index];
    if (!item) return;
    const name = item.name;
    applyMutation(() => {
      const f = state.layout.items.find((it) => it.type === 'folder' && it.id === folderId);
      if (!f || !f.items[index]) return;
      const [moved] = f.items.splice(index, 1);
      state.layout.items.push(normalizeApp(moved));
    }).then((ok) => { if (ok) showToast(`已把「${name}」移回主页`, 1900); });
  }

  /* ─────────────── launching ─────────────── */
  function launch(item, tile) {
    if (!item || !item.appId || state.launching) return;
    state.launching = true;
    if (tile) tile.classList.add('launching');
    rememberRecent(item.appId);
    setTimeout(() => { window.lumen.launch(item.appId); }, 90);
    setTimeout(() => { state.launching = false; }, 520);
  }

  function rememberRecent(appId) {
    try {
      const list = JSON.parse(localStorage.getItem(RECENT_KEY) || '[]');
      const next = [appId, ...list.filter((x) => x !== appId)].slice(0, 24);
      localStorage.setItem(RECENT_KEY, JSON.stringify(next));
    } catch (_) {}
  }

  /* ─────────────── context menu ─────────────── */
  function closeContextMenu() {
    if (!el.contextMenu || el.contextMenu.hidden) return;
    el.contextMenu.hidden = true;
    el.contextMenu.innerHTML = '';
    state.contextMenu = null;
  }

  function addMenuEntry(label, handler, detail) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.setAttribute('role', 'menuitem');
    btn.textContent = label;
    if (detail) {
      const hint = document.createElement('span');
      hint.className = 'menu-detail';
      hint.textContent = detail;
      btn.appendChild(hint);
    }
    btn.addEventListener('click', (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      closeContextMenu();
      Promise.resolve().then(handler).catch((err) => showToast(String(err && err.message || err), 2600, 'error'));
    });
    el.contextMenu.appendChild(btn);
    return btn;
  }

  function addMenuSeparator() {
    const sep = document.createElement('div');
    sep.className = 'menu-sep';
    sep.setAttribute('role', 'separator');
    el.contextMenu.appendChild(sep);
  }

  async function copyText(text) {
    try {
      if (navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(text);
        return true;
      }
    } catch (_) {}
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.cssText = 'position:fixed;left:-9999px;top:0;opacity:0';
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand('copy');
      ta.remove();
      return ok;
    } catch (_) { return false; }
  }

  function placeContextMenu(ev) {
    el.contextMenu.hidden = false;
    el.contextMenu.style.left = '0px';
    el.contextMenu.style.top = '0px';
    const w = el.contextMenu.offsetWidth;
    const h = el.contextMenu.offsetHeight;
    const pad = 8;
    const x = Math.max(pad, Math.min(ev.clientX, window.innerWidth - w - pad));
    const y = Math.max(pad, Math.min(ev.clientY, window.innerHeight - h - pad));
    el.contextMenu.style.left = x + 'px';
    el.contextMenu.style.top = y + 'px';
    const first = el.contextMenu.querySelector('button:not(:disabled)');
    if (first) first.focus({ preventScroll: true });
  }

  function openAppContextMenu(ev, item, scope, index, folderId) {
    ev.preventDefault();
    ev.stopPropagation();
    closeContextMenu();
    const fresh = state.appIndex.get(item.appId) || item;
    const target = fresh.target || item.target || null;
    state.contextMenu = { type: 'app', appId: item.appId, scope, index, folderId: folderId || null };

    addMenuEntry('打开', () => launch(item));
    const locate = addMenuEntry('打开文件所在位置', async () => {
      try { await window.lumen.revealApp(item.appId); }
      catch (err) { showToast(String(err || '找不到该应用的位置'), 2600, 'error'); }
    });
    if (!target || typeof window.lumen.revealApp !== 'function') locate.disabled = true;

    const admin = addMenuEntry('以管理员身份运行', async () => {
      try { await window.lumen.runAsAdmin(item.appId); }
      catch (err) { showToast(String(err || '无法以管理员身份运行'), 2600, 'error'); }
    });
    if (!target || !/\.(exe|bat|cmd)$/i.test(target) || typeof window.lumen.runAsAdmin !== 'function') admin.disabled = true;

    if (target) {
      addMenuEntry('复制应用路径', async () => {
        const ok = await copyText(target);
        showToast(ok ? '已复制应用路径' : '复制失败', 1600, ok ? 'info' : 'error');
      });
    }
    if (scope === 'root' || scope === 'folder') {
      addMenuSeparator();
      addMenuEntry(scope === 'root' ? '从主页移除' : '移出文件夹', () => {
        if (scope === 'root') removeRootApp(index);
        else removeFolderItem(folderId, index);
      });
    }
    placeContextMenu(ev);
  }

  function openFolderContextMenu(ev, folder, index) {
    ev.preventDefault();
    ev.stopPropagation();
    closeContextMenu();
    state.contextMenu = { type: 'folder', id: folder.id };
    addMenuEntry('打开文件夹', () => openFolder(folder));
    addMenuEntry('重命名…', () => { openFolder(folder); startRename(); });
    addMenuSeparator();
    addMenuEntry('解散文件夹（应用移回主页）', () => { openFolder(folder); deleteCurrentFolder(); });
    placeContextMenu(ev);
  }

  /* ─────────────── events: search / tiles ─────────────── */
  el.search.addEventListener('input', () => {
    if (state.folderOpenId) closeFolder();
    applyFilter();
  });

  function removeButtonClick(ev, scope, folderId) {
    const action = ev.target.closest('.tile-action');
    if (!action) return false;
    ev.preventDefault();
    ev.stopPropagation();
    const tile = action.closest('.tile');
    const idx = Number(tile.dataset.index);
    if (action.dataset.scope === 'root') removeRootApp(idx);
    else if (action.dataset.scope === 'folder') removeFolderItem(folderId, idx);
    return true;
  }

  el.track.addEventListener('click', (ev) => {
    if (removeButtonClick(ev, 'root', null)) return;
    const tile = ev.target.closest('.tile');
    if (!tile) return;
    const idx = Number(tile.dataset.index);
    const item = state.filtered[idx];
    if (!item) return;
    if (item.type === 'folder') { openFolder(item); return; }
    state.selected = idx;
    launch(item, tile);
  });

  el.folderGrid.addEventListener('click', (ev) => {
    if (removeButtonClick(ev, 'folder', state.folderOpenId)) return;
    const tile = ev.target.closest('.tile');
    const folder = currentFolder();
    if (!tile || !folder) return;
    const item = folder.items[Number(tile.dataset.index)];
    if (item) launch(item, tile);
  });

  el.track.addEventListener('contextmenu', (ev) => {
    const tile = ev.target.closest('.tile');
    if (!tile) return;
    const idx = Number(tile.dataset.index);
    const item = state.filtered[idx];
    if (!item) return;
    if (item.type === 'folder') openFolderContextMenu(ev, item, idx);
    else openAppContextMenu(ev, item, tile.dataset.scope || 'root', idx, null);
  });
  el.folderGrid.addEventListener('contextmenu', (ev) => {
    const tile = ev.target.closest('.tile');
    const folder = currentFolder();
    if (!tile || !folder) return;
    const idx = Number(tile.dataset.index);
    const item = folder.items[idx];
    if (item) openAppContextMenu(ev, item, 'folder', idx, folder.id);
  });
  el.contextMenu.addEventListener('contextmenu', (ev) => ev.preventDefault());
  el.contextMenu.addEventListener('click', (ev) => ev.stopPropagation());
  window.addEventListener('contextmenu', (ev) => ev.preventDefault());
  document.addEventListener('pointerdown', (ev) => {
    if (state.contextMenu && !ev.target.closest('#contextMenu')) closeContextMenu();
  }, true);
  window.addEventListener('resize', closeContextMenu);

  el.btnSettings.addEventListener('click', (ev) => {
    ev.stopPropagation();
    if (state.settingsOpen) closeSettings();
    else openSettings();
  });
  el.btnCloseSettings.addEventListener('click', () => closeSettings());
  el.settingsOverlay.addEventListener('mousedown', (ev) => {
    if (ev.target === el.settingsOverlay) closeSettings();
  });
  el.btnAddApp.addEventListener('click', () => openPicker('root'));
  el.btnNewFolder.addEventListener('click', () => { createFolder(); });
  el.btnAddToFolder.addEventListener('click', () => { if (state.folderOpenId) openPicker(state.folderOpenId); });
  el.btnRenameFolder.addEventListener('click', startRename);
  el.btnCloseFolder.addEventListener('click', closeFolder);
  el.btnDeleteFolder.addEventListener('click', deleteCurrentFolder);
  el.folderName.addEventListener('dblclick', startRename);
  el.btnClosePicker.addEventListener('click', closePicker);

  el.folderNameInput.addEventListener('keydown', (ev) => {
    if (ev.key === 'Enter') { ev.preventDefault(); ev.stopPropagation(); finishRename(true); }
    else if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); finishRename(false); }
  });
  el.folderNameInput.addEventListener('blur', () => finishRename(true));

  el.pickerInput.addEventListener('input', refreshPicker);
  el.pickerInput.addEventListener('keydown', (ev) => {
    if (!state.picker) return;
    if (ev.key === 'ArrowDown') { ev.preventDefault(); ev.stopPropagation(); movePicker(1); }
    else if (ev.key === 'ArrowUp') { ev.preventDefault(); ev.stopPropagation(); movePicker(-1); }
    else if (ev.key === 'Enter') {
      ev.preventDefault(); ev.stopPropagation();
      const app = state.picker.matches[state.picker.index];
      if (app) choosePicker(app.appId);
    } else if (ev.key === 'Escape') { ev.preventDefault(); ev.stopPropagation(); closePicker(); }
  });
  el.pickerOverlay.addEventListener('mousedown', (ev) => { if (ev.target === el.pickerOverlay) closePicker(); });

  // Drag a folder item outside the panel → back to home screen.
  el.folderOverlay.addEventListener('dragover', (ev) => {
    const drag = state.drag;
    if (!drag || drag.scope !== 'folder' || ev.target !== el.folderOverlay) return;
    ev.preventDefault();
    ev.dataTransfer.dropEffect = 'move';
    clearDropIndicators();
    el.folderOverlay.classList.add('drop-out');
  });
  el.folderOverlay.addEventListener('drop', (ev) => {
    const drag = state.drag;
    if (!drag || drag.scope !== 'folder' || ev.target !== el.folderOverlay) return;
    ev.preventDefault();
    const folderId = drag.folderId;
    const index = drag.index;
    clearDragVisuals();
    moveFolderItemToRoot(folderId, index);
  });
  document.addEventListener('dragend', clearDragVisuals);

  // Clicking outside the glass panel hides the drawer immediately on press.
  document.addEventListener('pointerdown', (ev) => {
    if (ev.button !== 0) return;
    if (ev.target.closest('#contextMenu')) return;
    if (!ev.target.closest('.stage')) {
      ev.preventDefault();
      closeContextMenu();
      closePicker();
      closeFolder();
      closeSettings(false);
      window.lumen.hide();
    }
  });

  el.folderOverlay.addEventListener('click', (ev) => {
    if (ev.target === el.folderOverlay) closeFolder();
  });

  document.addEventListener('keydown', (ev) => {
    const key = ev.key;
    const target = ev.target;
    const onButton = target && typeof target.closest === 'function' && target.closest('button');
    if (onButton && (key === 'Enter' || key === ' ')) return;

    if (state.settingsOpen) {
      if (key === 'Escape') {
        ev.preventDefault();
        ev.stopPropagation();
        closeSettings();
      } else if (key === 'ArrowRight' || key === 'ArrowDown') {
        ev.preventDefault();
        moveThemeFocus(1);
      } else if (key === 'ArrowLeft' || key === 'ArrowUp') {
        ev.preventDefault();
        moveThemeFocus(-1);
      } else if (key === 'Home') {
        ev.preventDefault();
        setTheme(THEMES[0].id);
        el.themeGrid.querySelector('.theme-card').focus({ preventScroll: true });
      } else if (key === 'End') {
        ev.preventDefault();
        setTheme(THEMES[THEMES.length - 1].id);
        el.themeGrid.querySelector('.theme-card:last-child').focus({ preventScroll: true });
      } else if (key === 'Tab') {
        const focusable = [...el.settingsPanel.querySelectorAll('button:not(:disabled)')];
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        const active = document.activeElement;
        if (!focusable.length) return;
        if (ev.shiftKey && (active === first || !el.settingsPanel.contains(active))) {
          ev.preventDefault();
          last.focus();
        } else if (!ev.shiftKey && (active === last || !el.settingsPanel.contains(active))) {
          ev.preventDefault();
          first.focus();
        }
      }
      return;
    }

    if (state.picker) {
      if (key === 'Escape') { ev.preventDefault(); closePicker(); }
      else if (key === 'ArrowDown') { ev.preventDefault(); movePicker(1); }
      else if (key === 'ArrowUp') { ev.preventDefault(); movePicker(-1); }
      else if (key === 'Enter') {
        ev.preventDefault();
        const app = state.picker.matches[state.picker.index];
        if (app) choosePicker(app.appId);
      }
      return;
    }
    if (state.contextMenu) {
      if (key === 'Escape') { ev.preventDefault(); closeContextMenu(); return; }
      if (key === 'ArrowDown' || key === 'ArrowUp') {
        ev.preventDefault();
        const items = [...el.contextMenu.querySelectorAll('button:not(:disabled)')];
        if (items.length) {
          const at = items.indexOf(document.activeElement);
          const next = key === 'ArrowDown' ? (at + 1) % items.length : (at <= 0 ? items.length - 1 : at - 1);
          items[next].focus();
        }
        return;
      }
    }
    if (state.renaming) return;

    if (key === 'Escape') {
      ev.preventDefault();
      // Esc is the close button: it ends the app, it does not peel back one layer at a time.
      window.lumen.hide();
      return;
    }
    if (state.folderOpenId) return;
    if (key === 'Enter') {
      ev.preventDefault();
      let picked = null;
      if (state.selected >= 0) picked = state.filtered[state.selected];
      else if (state.searchMode) picked = state.filtered[0];
      if (!picked) return;
      if (picked.type === 'folder') { openFolder(picked); return; }
      launch(picked, el.track.querySelector(`.tile[data-index="${state.selected}"]`));
      return;
    }
    if (key === 'ArrowRight') {
      ev.preventDefault();
      if (state.selected < 0 && !state.searchMode) selectIndex(state.page * PER_PAGE);
      else moveSelection(1);
      return;
    }
    if (key === 'ArrowLeft') {
      ev.preventDefault();
      if (state.selected < 0 && !state.searchMode) selectIndex(state.page * PER_PAGE + PER_PAGE - 1);
      else moveSelection(-1);
      return;
    }
    if (key === 'ArrowDown') { ev.preventDefault(); moveSelection(COLS); return; }
    if (key === 'ArrowUp') { ev.preventDefault(); moveSelection(-COLS); return; }
    if (key === 'PageDown') { ev.preventDefault(); if (!state.searchMode) goToPage(state.page + 1); return; }
    if (key === 'PageUp') { ev.preventDefault(); if (!state.searchMode) goToPage(state.page - 1); return; }
    if ((ev.ctrlKey || ev.metaKey) && key.toLowerCase() === 'f') {
      ev.preventDefault();
      el.search.focus();
      el.search.select();
      return;
    }
    if (!ev.ctrlKey && !ev.altKey && !ev.metaKey && key.length === 1 && document.activeElement !== el.search && target !== el.folderNameInput) {
      el.search.focus();
    }
  });

  let wheelLock = 0;
  window.addEventListener('wheel', (ev) => {
    if (state.folderOpenId || state.picker || state.renaming || state.settingsOpen || state.searchMode || state.pageCount <= 1) return;
    const delta = Math.abs(ev.deltaX) > Math.abs(ev.deltaY) ? ev.deltaX : ev.deltaY;
    if (Math.abs(delta) < 14) return;
    const now = Date.now();
    if (now < wheelLock) return;
    wheelLock = now + 420;
    goToPage(state.page + (delta > 0 ? 1 : -1));
  }, { passive: true });

  window.addEventListener('mousemove', (ev) => {
    // Native blur renders behind the window itself; the spotlight variables are dead weight there.
    if (document.documentElement.classList.contains('native-blur')) return;
    const r = el.stage.getBoundingClientRect();
    if (!r.width || !r.height) return;
    el.stage.style.setProperty('--mx', (((ev.clientX - r.left) / r.width) * 100).toFixed(1) + '%');
    el.stage.style.setProperty('--my', (((ev.clientY - r.top) / r.height) * 100).toFixed(1) + '%');
  });

  /* ─────────────── visibility, clock, backdrop ─────────────── */
  let clockTimer = null;
  let backdropToken = 0;
  let backdropFront = 'A';
  function syncGlassClip() {
    const sw = el.stage.offsetWidth || 0;
    const sh = el.stage.offsetHeight || 0;
    if (!sw || !sh) return;
    const winW = window.innerWidth;
    const winH = window.innerHeight;
    const cs = getComputedStyle(el.stage);
    const bl = parseFloat(cs.borderLeftWidth) || 0;
    const bt = parseFloat(cs.borderTopWidth) || 0;
    const radius = parseFloat(cs.borderRadius) || 34;
    const style = document.documentElement.style;
    style.setProperty('--lg-win-w', winW + 'px');
    style.setProperty('--lg-win-h', winH + 'px');
    style.setProperty('--lg-top', Math.max(0, (winH - sh) / 2).toFixed(2) + 'px');
    style.setProperty('--lg-right', Math.max(0, (winW - sw) / 2).toFixed(2) + 'px');
    style.setProperty('--lg-off-x', (-((winW - sw) / 2) - bl).toFixed(2) + 'px');
    style.setProperty('--lg-off-y', (-((winH - sh) / 2) - bt).toFixed(2) + 'px');
    style.setProperty('--lg-radius', radius.toFixed(1) + 'px');
  }
  window.addEventListener('resize', syncGlassClip);
  function updateClock() {
    const now = new Date();
    const hh = String(now.getHours()).padStart(2, '0');
    const mm = String(now.getMinutes()).padStart(2, '0');
    el.clockTime.textContent = `${hh}:${mm}`;
    const weekdays = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
    el.clockDate.textContent = `${now.getMonth() + 1}月${now.getDate()}日 · ${weekdays[now.getDay()]}`;
  }

  window.lumen.onVisibility((visible) => {
    closeContextMenu();
    closeSettings(false);
    if (visible) {
      closePicker();
      closeFolder();
      clearDragVisuals();
      el.search.value = '';
      state.query = '';
      state.searchMode = false;
      state.selected = -1;
      state.page = 0;
      state.launching = false;
      el.stage.classList.remove('searching');
      el.searchWrap.classList.add('is-empty');
      applyFilter();
      updateClock();
      clearInterval(clockTimer);
      clockTimer = setInterval(updateClock, 10000);
      // Zero-tint native GPU blur is already composited by DWM: reveal immediately.
      el.body.classList.add('visible');
      syncGlassClip();
      requestAnimationFrame(() => { el.search.focus({ preventScroll: true }); });
    } else {
      el.body.classList.remove('visible');
      clearInterval(clockTimer);
      clockTimer = null;
    }
  });

  if (typeof window.lumen.onBackdrop === 'function') {
    window.lumen.onBackdrop((payload) => {
      const url = typeof payload === 'string' ? payload : (payload && payload.url);
      const gen = (payload && typeof payload.gen === 'number') ? payload.gen : 0;
      if (!url) return;
      const token = ++backdropToken;
      const ack = () => {
        if (gen && typeof window.lumen.backdropAck === 'function') {
          try { window.lumen.backdropAck(gen); } catch (_) {}
        }
      };
      const front = backdropFront === 'A' ? el.stageBackdrop : el.stageBackdropB;
      const back = backdropFront === 'A' ? el.stageBackdropB : el.stageBackdrop;
      const target = back || front;
      if (!target) { ack(); return; }
      const swap = () => {
        if (token !== backdropToken) { ack(); return; }
        target.classList.add('loaded');
        if (back) {
          back.style.zIndex = '2';
          if (front) front.style.zIndex = '1';
          backdropFront = backdropFront === 'A' ? 'B' : 'A';
        }
        const root = document.documentElement;
        if (!root.classList.contains('capture-glass')) {
          root.classList.add('capture-glass');
          syncGlassClip();
        }
        ack();
      };
      target.onload = swap;
      target.onerror = ack;
      target.src = url;
    });
  }

  if (typeof window.lumen.onApps === 'function') window.lumen.onApps((apps) => setApps(apps));
  if (typeof window.lumen.onLayout === 'function') window.lumen.onLayout((layout) => setLayout(layout));
  buildThemeGallery();
  state.themeId = readSavedTheme();
  state.glassLook = readGlassLook();
  buildGlassTuning();
  applyTheme();

  if (typeof window.lumen.setGlassSurface !== 'function' && typeof window.lumen.getSurfaceMode === 'function') {
    window.lumen.getSurfaceMode().then((mode) => {
      document.documentElement.classList.toggle('native-liquid', mode === 'native-liquid');
      document.documentElement.dataset.surface = mode;
    }).catch(() => {});
  }

  updateClock();
  window.lumen.getApps().then((apps) => setApps(apps)).catch(() => {});
  window.lumen.getLayout().then((layout) => setLayout(layout)).catch(() => {});
})();
