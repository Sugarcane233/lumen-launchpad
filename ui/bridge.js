(function () {
  'use strict';

  // Real app: Tauri v2 injects window.__TAURI__ (withGlobalTauri = true).
  // Browser preview: preview/mock.js provides window.__LUMEN_MOCK_BRIDGE__ before this script.
  const T = window.__TAURI__;
  if (!T || !T.core || typeof T.core.invoke !== 'function') {
    if (window.__LUMEN_MOCK_BRIDGE__) window.lumen = window.__LUMEN_MOCK_BRIDGE__;
    return;
  }

  const invoke = T.core.invoke;
  const listen = T.event.listen;

  window.lumen = {
    getApps: () => invoke('get_apps'),
    getLayout: () => invoke('get_layout'),
    getSurfaceMode: () => invoke('get_surface_mode'),
    setGlassSurface: (enabled) => invoke('set_glass_surface', { enabled }),
    refreshGlassFrame: () => invoke('refresh_glass_frame'),
    saveLayout: (layout) => invoke('save_layout', { layout }),
    launch: (appId) => invoke('launch', { appId }),
    revealApp: (appId) => invoke('reveal_app', { appId }),
    runAsAdmin: (appId) => invoke('run_as_admin', { appId }),
    getSystemTheme: () => invoke('get_system_theme'),
    setTheme: (theme) => invoke('set_theme', { theme }),
    hide: () => invoke('hide'),
    refresh: () => invoke('refresh'),
    quit: () => invoke('quit'),
    onApps: (cb) => listen('lp:apps', (e) => cb(e.payload)),
    onLayout: (cb) => listen('lp:layout', (e) => cb(e.payload)),
    onBackdrop: (cb) => listen('lp:backdrop', (e) => cb(e.payload)),
    onTheme: (cb) => listen('lp:theme', (e) => cb(e.payload)),
    onVisibility: (cb) => listen('lp:visibility', (e) => cb(e.payload))
  };
})();
