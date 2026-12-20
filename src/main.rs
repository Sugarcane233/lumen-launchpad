// Lumen Launchpad — Rust / Tauri 2 backend.
// Owns: frameless acrylic window, tray, global hotkey, layout persistence + safe writes,
// app enumeration (PowerShell extractor) and icon cache. The UI is plain HTML/CSS/JS in ../ui.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WindowEvent};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const SCRIPT_BYTES: &[u8] = include_bytes!("../scripts/enumerate-apps.ps1");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
// No explicit AppUserModelID: the dock groups task windows by the process's explicit id
// when one is set, and then the taskbar pin never matches the window (see setup below).
#[cfg(target_os = "windows")]
const FOCUS_RETRY_DELAYS_MS: &[u64] = &[25, 80, 160, 220];
/// Windows refuses SetForegroundWindow from a freshly launched process while the shell
/// still owns the foreground, so a cold start can emit Focused(false) within a few ms of
/// show(). Only that narrow bounce is a race; any later blur is a real "clicked outside"
/// and must minimize with zero added delay.
const STARTUP_RACE_MS: u64 = 120;
const FOCUS_SETTLE_MS: u64 = 200;
const FOREGROUND_RETRY_LIMIT_MS: u64 = 250;

static QUITTING: AtomicBool = AtomicBool::new(false);
static SHOWN_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static LAST_BLUR_HIDE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static SHOW_GEN: AtomicU64 = AtomicU64::new(0);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
/// True while the drawer is on screen (visible and not parked as minimized).
static PANEL_SHOWN: AtomicBool = AtomicBool::new(false);
/// True while the drawer is parked off-screen: closed to the eye, but still a live, visible
/// task window so RustyFiles' dock keeps it "running" and a click is an instant Raise.
static PARKED: AtomicBool = AtomicBool::new(false);
// rf-glass pane day/night, kept in sync with the active CSS theme scheme. The
// engine's dark material is near-clear (low tint, 0.80 luma) so a dark theme
// reads as smoked glass over the wallpaper instead of a bright light pane.
static GLASS_DARK: AtomicBool = AtomicBool::new(true);
/// Process start instant; the parked-watchdog ignores Raise signals for a short grace so the
/// foreground a fresh launch naturally holds cannot summon the --hidden drawer by itself.
static PROCESS_START: OnceLock<Instant> = OnceLock::new();

fn past_startup_grace() -> bool {
    PROCESS_START.get().map(|t| t.elapsed() >= Duration::from_millis(1000)).unwrap_or(true)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn log_line(message: impl AsRef<str>) {
    let path = std::env::temp_dir().join("lumen-rs.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", now_secs(), message.as_ref());
    }
}

// rf-glass reports through the `log` crate; route it into lumen-rs.log so a
// failed attach (shader compile, capture permission, DComp) is diagnosable.
#[cfg(target_os = "windows")]
struct GlassLogger;
#[cfg(target_os = "windows")]
impl log::Log for GlassLogger {
    fn enabled(&self, _metadata: &log::Metadata) -> bool { true }
    fn log(&self, record: &log::Record) { log_line(format!("rf-glass: {}", record.args())); }
    fn flush(&self) {}
}
#[cfg(target_os = "windows")]
static GLASS_LOGGER: GlassLogger = GlassLogger;

fn shown_ago() -> Option<Duration> {
    SHOWN_AT.get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|guard| *guard)
        .map(|t| t.elapsed())
}

/// Re-assert the foreground while the shell finishes its own click handling. One
/// SetForegroundWindow at startup loses to RustyFiles' ShellExecuteExW return and the
/// dock's redraw, which is exactly when the focus-loss handler used to kill the drawer.
fn spawn_foreground_retry(app: AppHandle, gen: u64) {
    #[cfg(not(target_os = "windows"))]
    let _ = (app, gen);
    #[cfg(target_os = "windows")]
    thread::spawn(move || {
        let mut waited = 0u64;
        for &ms in FOCUS_RETRY_DELAYS_MS {
            let step = ms.saturating_sub(waited);
            if step > 0 {
                thread::sleep(Duration::from_millis(step));
            }
            waited = ms;
            if QUITTING.load(Ordering::SeqCst)
                || !PANEL_SHOWN.load(Ordering::SeqCst)
                || SHOW_GEN.load(Ordering::SeqCst) != gen
            {
                return;
            }
            // Never steal the foreground back from a window the user switched to.
            if shown_ago()
                .map(|d| d.as_millis() as u64 > FOREGROUND_RETRY_LIMIT_MS)
                .unwrap_or(true)
            {
                return;
            }
            let Some(w) = app.get_webview_window("main") else { return };
            if w.is_focused().unwrap_or(false) {
                log_line(format!("foreground settled after {ms}ms"));
                return;
            }
            if !panel_on_screen(&w) {
                return;
            }
            force_foreground(&w);
        }
    });
}

fn data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("LumenLaunchpad");
    }
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into())).join("LumenLaunchpad")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppRec {
    name: String,
    app_id: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    icon_from: Option<String>,
    #[serde(default)]
    target: Option<String>,
}

#[derive(Deserialize)]
struct AppsFile {
    apps: Vec<AppRec>,
}

struct Inner {
    data_dir: PathBuf,
    apps: Vec<AppRec>,
    icon_cache: HashMap<String, Option<String>>,
    layout_raw: Value,
    last_seen_layout: String,
    native_glass: bool,
}

struct AppState {
    inner: Mutex<Inner>,
    refreshing: AtomicBool,
}

fn read_apps(dir: &Path) -> Vec<AppRec> {
    let path = dir.join("apps.json");
    match fs::read_to_string(&path) {
        Ok(raw) => match serde_json::from_str::<AppsFile>(&raw) {
            Ok(file) => file.apps,
            Err(err) => {
                log_line(format!("apps.json parse failed: {err}"));
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

fn icon_url(inner: &mut Inner, rel: &str) -> Option<String> {
    if let Some(cached) = inner.icon_cache.get(rel) {
        return cached.clone();
    }
    let abs = inner.data_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let url = fs::read(&abs).ok().filter(|b| !b.is_empty()).map(|bytes| {
        format!("data:image/png;base64,{}", B64.encode(bytes))
    });
    inner.icon_cache.insert(rel.to_string(), url.clone());
    url
}

fn public_apps(inner: &mut Inner) -> Vec<Value> {
    let apps = inner.apps.clone();
    let mut out = Vec::with_capacity(apps.len());
    for app in apps {
        if app.name.trim().is_empty() || app.app_id.trim().is_empty() {
            continue;
        }
        let icon = app.icon.as_deref().and_then(|rel| icon_url(inner, rel));
        out.push(json!({ "name": app.name, "appId": app.app_id, "icon": icon, "target": app.target }));
    }
    out
}

fn find_app<'a>(apps: &'a [AppRec], app_id: &str) -> Option<&'a AppRec> {
    apps.iter().find(|a| a.app_id.eq_ignore_ascii_case(app_id))
}

fn public_layout(inner: &mut Inner) -> Value {
    let raw = inner.layout_raw.clone();
    let show_all = raw.get("showAllApps").and_then(Value::as_bool).unwrap_or(false);
    let items = raw.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    let apps_snapshot = inner.apps.clone();
    let mut out_items = Vec::new();
    for item in &items {
        match item.get("type").and_then(Value::as_str) {
            Some("folder") => {
                let mut kids = Vec::new();
                for kid in item.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
                    let Some(app_id) = kid.get("appId").and_then(Value::as_str) else { continue };
                    let known = find_app(&apps_snapshot, app_id);
                    let rel = known.and_then(|a| a.icon.clone())
                        .or_else(|| kid.get("icon").and_then(Value::as_str).map(str::to_string));
                    let icon = rel.as_deref().and_then(|r| icon_url(inner, r));
                    let name = known.map(|a| a.name.clone())
                        .or_else(|| kid.get("name").and_then(Value::as_str).map(str::to_string))
                        .unwrap_or_else(|| app_id.to_string());
                    kids.push(json!({ "type": "app", "name": name, "appId": app_id, "icon": icon }));
                }
                let mut folder = json!({
                    "type": "folder",
                    "name": item.get("name").and_then(Value::as_str).unwrap_or("文件夹"),
                    "items": kids,
                });
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    folder["id"] = json!(id);
                }
                out_items.push(folder);
            }
            Some("app") => {
                let Some(app_id) = item.get("appId").and_then(Value::as_str) else { continue };
                let known = find_app(&apps_snapshot, app_id);
                let rel = known.and_then(|a| a.icon.clone())
                    .or_else(|| item.get("icon").and_then(Value::as_str).map(str::to_string));
                let icon = rel.as_deref().and_then(|r| icon_url(inner, r));
                let name = known.map(|a| a.name.clone())
                    .or_else(|| item.get("name").and_then(Value::as_str).map(str::to_string))
                    .unwrap_or_else(|| app_id.to_string());
                out_items.push(json!({ "type": "app", "name": name, "appId": app_id, "icon": icon }))
            }
            _ => {}
        }
    }
    json!({ "showAllApps": show_all, "items": out_items })
}

fn clean_name(input: Option<&str>, fallback: &str, max_chars: usize) -> String {
    let trimmed = input.unwrap_or("").trim().trim_matches(|c: char| c.is_control());
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    trimmed.chars().take(max_chars).collect()
}

fn new_folder_id() -> String {
    format!("f{:x}{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0), NEXT_ID.fetch_add(1, Ordering::Relaxed))
}

// Canonicalize anything the UI sends before touching disk. Unknown apps, duplicates, bad types
// and oversized names are dropped; icons always come from the Rust-side library, never from IPC.
fn sanitize_layout(input: &Value, apps: &[AppRec]) -> Value {
    let show_all = input.get("showAllApps").and_then(Value::as_bool).unwrap_or(false);
    let mut out = Vec::new();
    // An app may be pinned in more than one folder (the imported Seelen layout already does this);
    // uniqueness is enforced per container only, never globally.
    let make_app = |app_id: &str| -> Option<Value> {
        find_app(apps, app_id).map(|app| json!({ "type": "app", "name": app.name, "appId": app.app_id, "icon": app.icon }))
    };
    for item in input.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
        match item.get("type").and_then(Value::as_str) {
            Some("folder") => {
                let mut kids: Vec<Value> = Vec::new();
                let mut in_folder: HashSet<String> = HashSet::new();
                for kid in item.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
                    if kid.get("type").and_then(Value::as_str).unwrap_or("app") != "app" {
                        continue;
                    }
                    let Some(app_id) = kid.get("appId").and_then(Value::as_str) else { continue };
                    let key = app_id.to_ascii_lowercase();
                    if in_folder.contains(&key) {
                        continue;
                    }
                    if let Some(entry) = make_app(app_id) {
                        in_folder.insert(key);
                        kids.push(entry);
                    }
                }
                let existing_id = item.get("id").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
                let id = existing_id.map(str::to_string).unwrap_or_else(new_folder_id);
                out.push(json!({
                    "type": "folder",
                    "id": id,
                    "name": clean_name(item.get("name").and_then(Value::as_str), "文件夹", 32),
                    "items": kids,
                }));
            }
            Some("app") => {
                if let Some(app_id) = item.get("appId").and_then(Value::as_str) {
                    if let Some(entry) = make_app(app_id) {
                        out.push(entry);
                    }
                }
            }
            _ => {}
        }
    }
    json!({
        "version": 1,
        "updatedAt": now_secs(),
        "showAllApps": show_all,
        "items": out,
    })
}

#[tauri::command]
fn get_apps(state: State<'_, AppState>) -> Vec<Value> {
    match state.inner.lock() {
        Ok(mut inner) => public_apps(&mut inner),
        Err(_) => Vec::new(),
    }
}

#[tauri::command]
fn get_layout(state: State<'_, AppState>) -> Value {
    match state.inner.lock() {
        Ok(mut inner) => public_layout(&mut inner),
        Err(_) => json!({ "showAllApps": false, "items": [] }),
    }
}

#[tauri::command]
fn get_surface_mode(state: State<'_, AppState>) -> String {
    match state.inner.lock() {
        Ok(inner) if inner.native_glass => "native-liquid".into(),
        _ => "css".into(),
    }
}

#[tauri::command]
fn set_glass_surface(enabled: bool, app: AppHandle, state: State<'_, AppState>) -> bool {
    let Some(win) = app.get_webview_window("main") else { return false };
    #[cfg(target_os = "windows")]
    {
        if enabled {
            // The HWND itself is the panel: DWM's Acrylic backdrop and a GDI region both
            // follow its bounds. Keep the surrounding desktop sharp and clickable.
            fit_window_to_preset(&win, true);
            apply_liquid_region(&win, true);
            strip_native_caption(&win);
            let mut ok = set_native_backdrop(&win, true);
            if ok {
                // attach_with only means "starting"; wait briefly for the engine's
                // first presented frame. A failed engine leaves the window fully
                // transparent, so fall back to the CSS surface instead.
                let hwnd = win.hwnd().map(|h| h.0 as isize).unwrap_or(0);
                for _ in 0..60 {
                    match rf_glass::state(hwnd) {
                        rf_glass::GlassState::Running => break,
                        rf_glass::GlassState::Failed(reason) => {
                            log_line(format!("native-backdrop: rf-glass failed: {reason}"));
                            ok = false;
                            break;
                        }
                        _ => thread::sleep(Duration::from_millis(50)),
                    }
                }
            }
            if ok {
                if let Ok(mut inner) = state.inner.lock() {
                    inner.native_glass = true;
                }
            } else {
                set_native_backdrop(&win, false);
                apply_liquid_region(&win, false);
                fit_window_to_preset(&win, false);
            }
            return ok;
        }
        set_native_backdrop(&win, false);
        apply_liquid_region(&win, false);
        fit_window_to_preset(&win, false);
        strip_native_caption(&win);
        if let Ok(mut inner) = state.inner.lock() {
            inner.native_glass = false;
        }
        return true;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (enabled, win, state);
        false
    }
}

/// Live tuning of the liquid-glass optics (settings sliders). Process-wide: the
/// engine redraws every attached glass window on the next frame. Each value is
/// 0..=100; the engine clamps and treats NaN as the shipped default.
#[tauri::command]
fn set_glass_look(frost: f32, tint: f32, refraction: f32, saturation: f32) -> bool {
    #[cfg(target_os = "windows")]
    {
        let params = rf_glass::LookParams { frost, tint, refraction, saturation }.clamped();
        rf_glass::set_look(params);
        log_line(format!("glass-look: frost={:.0} tint={:.0} refraction={:.0} saturation={:.0}", params.frost, params.tint, params.refraction, params.saturation));
        true
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (frost, tint, refraction, saturation);
        false
    }
}

#[tauri::command]
fn save_layout(state: State<'_, AppState>, layout: Value) -> Result<Value, String> {
    let mut inner = state.inner.lock().map_err(|_| "state poisoned".to_string())?;
    let clean = sanitize_layout(&layout, &inner.apps);
    let pretty = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    let dir = inner.data_dir.clone();
    let target = dir.join("layout.json");
    if target.exists() {
        let _ = fs::copy(&target, dir.join("layout.json.bak"));
    }
    let tmp = dir.join("layout.json.tmp");
    fs::write(&tmp, pretty.as_bytes()).map_err(|e| format!("写入临时布局失败: {e}"))?;
    fs::rename(&tmp, &target).map_err(|e| format!("替换布局失败: {e}"))?;
    inner.layout_raw = clean;
    inner.last_seen_layout = pretty;
    let public = public_layout(&mut inner);
    log_line(format!("layout saved: {} top-level items", public["items"].as_array().map(|a| a.len()).unwrap_or(0)));
    Ok(public)
}

#[tauri::command]
fn launch(app: AppHandle, app_id: String) {
    let target = app_id.trim();
    if target.is_empty() {
        return;
    }
    hide_window(&app);
    // Three shapes exist in the app library:
    //   * AUMID / package id            -> shell:AppsFolder\<id>   (explorer)
    //   * shell item id {GUID}\App.exe  -> shell:AppsFolder\<id>   (explorer)
    //   * plain filesystem path D:\...  -> ShellExecute semantics  (cmd /c start)
    // The old Electron build sent everything through shell:AppsFolder, which silently failed for
    // plain paths and .bat launchers, so split them here.
    let lower = target.to_ascii_lowercase();
    let is_fs_path = target.len() > 2
        && target.as_bytes()[1] == b':'
        && (lower.ends_with(".exe") || lower.ends_with(".bat") || lower.ends_with(".cmd") || lower.ends_with(".lnk"));
    let result = if is_fs_path {
        Command::new("cmd")
            .args(["/c", "start", "", target])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    } else {
        Command::new("explorer.exe")
            .arg(format!("shell:AppsFolder\\{target}"))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    };
    match result {
        Ok(_) => log_line(format!("launch requested: {target} (fs_path={is_fs_path})")),
        Err(err) => log_line(format!("launch failed for {target}: {err}")),
    }
}

fn app_target(state: &State<'_, AppState>, app_id: &str) -> Option<PathBuf> {
    let inner = state.inner.lock().ok()?;
    let app = find_app(&inner.apps, app_id)?;
    let target = app.target.as_deref()?.trim();
    if target.is_empty() {
        return None;
    }
    let path = PathBuf::from(target);
    if path.exists() { Some(path) } else { None }
}

// Right-click "open file location": select the real executable (or .bat/.cmd launcher) in Explorer.
#[tauri::command]
fn reveal_app(state: State<'_, AppState>, app_id: String) -> Result<(), String> {
    let path = app_target(&state, &app_id).ok_or_else(|| "没有找到这个应用的本地文件位置".to_string())?;
    let arg = format!("/select,{}", path.to_string_lossy());
    Command::new("explorer.exe")
        .arg(arg)
        .spawn()
        .map_err(|e| format!("打开资源管理器失败: {e}"))?;
    log_line(format!("reveal requested: {}", path.display()));
    Ok(())
}

#[cfg(target_os = "windows")]
fn shell_execute_runas(path: &Path) -> bool {
    use std::ffi::c_void;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(hwnd: isize, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let verb = wide("runas");
    let file = wide(&path.to_string_lossy());
    let dir = path.parent().map(|p| wide(&p.to_string_lossy()));
    let result = unsafe {
        let _ = std::mem::size_of::<c_void>();
        ShellExecuteW(0, verb.as_ptr(), file.as_ptr(), std::ptr::null(), dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()), 1)
    };
    result > 32
}

#[tauri::command]
fn run_as_admin(state: State<'_, AppState>, app_id: String) -> Result<(), String> {
    let path = app_target(&state, &app_id).ok_or_else(|| "这个应用没有可直接以管理员身份运行的程序文件".to_string())?;
    #[cfg(target_os = "windows")]
    {
        if shell_execute_runas(&path) {
            log_line(format!("runas requested: {}", path.display()));
            return Ok(());
        }
        return Err("未获得管理员授权，或该程序不支持提权运行".to_string());
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("仅 Windows 支持".to_string())
    }
}

#[cfg(target_os = "windows")]
fn system_theme() -> String {
    use std::ffi::c_void;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(hkey: isize, subkey: *const u16, value: *const u16, flags: u32, rtype: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
    }
    let sub: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect();
    let name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut light: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(0x8000_0001u32 as i32 as isize, sub.as_ptr(), name.as_ptr(), 0x10, std::ptr::null_mut(), (&mut light as *mut u32).cast::<c_void>(), &mut size)
    };
    if rc == 0 && light == 0 { "dark".to_string() } else { "light".to_string() }
}

#[cfg(not(target_os = "windows"))]
fn system_theme() -> String { "light".to_string() }

#[tauri::command]
fn get_system_theme() -> String { system_theme() }

#[tauri::command]
fn set_theme(app: AppHandle, theme: String) {
    let dark = theme == "dark";
    GLASS_DARK.store(dark, Ordering::Relaxed);
    if let Some(win) = app.get_webview_window("main") {
        let t = if dark { tauri::Theme::Dark } else { tauri::Theme::Light };
        let _ = win.set_theme(Some(t));
        // Flip the live rf-glass pane too, so switching theme re-tints the
        // engine backdrop without a detach/reattach cycle.
        #[cfg(target_os = "windows")]
        {
            let native = app.state::<AppState>().inner.lock().map(|i| i.native_glass).unwrap_or(false);
            if native {
                if let Ok(h) = win.hwnd() {
                    rf_glass::set_dark(h.0 as isize, dark);
                    log_line(format!("native-backdrop: set_dark -> {dark}"));
                }
            }
        }
    }
}

static LAST_SYS_THEME: OnceLock<Mutex<String>> = OnceLock::new();

fn spawn_theme_watcher(app: AppHandle) {
    let slot = LAST_SYS_THEME.get_or_init(|| Mutex::new(system_theme()));
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(750));
        let cur = system_theme();
        let changed = match slot.lock() {
            Ok(mut last) => { if *last != cur { *last = cur.clone(); true } else { false } }
            Err(_) => false,
        };
        if changed {
            log_line(format!("system theme changed: {cur}"));
            let _ = app.emit("lp:theme", cur);
        }
    });
}

#[tauri::command]
fn hide(app: AppHandle) {
    hide_window(&app);
}

#[tauri::command]
fn refresh(app: AppHandle) {
    spawn_refresh(app, true);
}

#[tauri::command]
fn quit(app: AppHandle) {
    exit_immediately(&app);
}

// Explicit quit (tray "退出 Lumen" / `quit` command): destroy the window through the normal
// teardown so the shell task list sees it leave before the process ends, then finish the event
// loop and release the single-instance lock.
fn exit_immediately(app: &AppHandle) {
    QUITTING.store(true, Ordering::SeqCst);
    log_line("quit: exiting normally");
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.destroy();
    }
    app.exit(0);
}

fn spawn_refresh(app: AppHandle, force: bool) {
    let state = app.state::<AppState>();
    if state.refreshing.swap(true, Ordering::SeqCst) {
        return;
    }
    let dir = match state.inner.lock() {
        Ok(inner) => inner.data_dir.clone(),
        Err(_) => {
            state.refreshing.store(false, Ordering::SeqCst);
            return;
        }
    };
    thread::spawn(move || {
        let ps = std::env::var("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe"))
            .unwrap_or_else(|_| PathBuf::from("powershell.exe"));
        let script = dir.join("enumerate-apps.ps1");
        let mut cmd = Command::new(ps);
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .arg("-OutDir")
            .arg(&dir);
        if force {
            cmd.arg("-Force");
        }
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        match cmd.output() {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                log_line(format!("enumerate exit={} stdout={} stderr={}", output.status.code().unwrap_or(-1), stdout.trim(), stderr.chars().take(600).collect::<String>().trim()));
                if output.status.success() {
                    let apps = read_apps(&dir);
                    if !apps.is_empty() {
                        if let Ok(mut inner) = app.state::<AppState>().inner.lock() {
                            inner.apps = apps;
                            inner.icon_cache.clear();
                            let payload = public_apps(&mut inner);
                            drop(inner);
                            let _ = app.emit("lp:apps", payload);
                        }
                    }
                }
            }
            Err(err) => log_line(format!("enumerate spawn failed: {err}")),
        }
        app.state::<AppState>().refreshing.store(false, Ordering::SeqCst);
    });
}

fn spawn_layout_watcher(app: AppHandle) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(450));
        let state = app.state::<AppState>();
        let (dir, seen) = match state.inner.lock() {
            Ok(inner) => (inner.data_dir.clone(), inner.last_seen_layout.clone()),
            Err(_) => continue,
        };
        let Ok(raw) = fs::read_to_string(dir.join("layout.json")) else { continue };
        if raw == seen {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
            if let Ok(mut inner) = state.inner.lock() {
                inner.last_seen_layout = raw;
            }
            log_line("layout.json changed on disk but is not valid JSON; ignored");
            continue;
        };
        if !parsed.get("items").map(Value::is_array).unwrap_or(false) {
            continue;
        }
        if parsed.get("items").is_some() && parsed["items"].is_array() {
            if let Ok(mut inner) = state.inner.lock() {
                inner.layout_raw = parsed;
                inner.last_seen_layout = raw;
                let payload = public_layout(&mut inner);
                drop(inner);
                let _ = app.emit("lp:layout", payload);
                log_line("layout hot-reloaded from disk");
            }
        }
    });
}

// ── Show / hide ─────────────────────────────────────────────────────────────────
// Closed means minimized, never exited. The drawer is a resident task window for the whole
// process life, so its HWND stays valid: RustyFiles' `click_action` always takes the
// Raise/Minimize branch and `launch::activate` restores it with SW_RESTORE in one frame.
// Killing the process used to leave a dead HWND in the dock's task list; until the dock's
// watch swept that ghost, every click resolved to activate() on a dead window (a silent
// no-op) while its pending start feedback kept the dot flashing for seconds.

fn panel_on_screen(win: &tauri::WebviewWindow) -> bool {
    win.is_visible().unwrap_or(false) && !win.is_minimized().unwrap_or(false) && !PARKED.load(Ordering::SeqCst)
}

// Closing parks the drawer OFF-SCREEN instead of minimizing or hiding it. The window keeps
// WS_VISIBLE + WS_EX_APPWINDOW, so RustyFiles' EnumWindows task list still lists it as a
// running app and a dock click is `Raise` -> `bring_to_front` (never `Start`, so the dot
// never flashes). A truly hidden window (WS_VISIBLE off) drops out of that list: the dock
// spawns a second instance whose single-instance forward exits at once -> 5s flashing dot.
// The Explorer taskbar button is removed separately via ITaskbarList::DeleteTab (the dock
// does not use ITaskbarList), so the drawer vanishes completely while staying dock-live.
#[cfg(target_os = "windows")]
const PARK_X: i32 = -32000;
#[cfg(target_os = "windows")]
const PARK_Y: i32 = -32000;

#[cfg(target_os = "windows")]
fn park_offscreen(win: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    // SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW (keep z-order change: send to bottom).
    const FLAGS: u32 = 0x0001 | 0x0010 | 0x0080;
    // HWND_BOTTOM: park at the very bottom of the Z order. The dock's bring_to_front
    // fallback (when Windows refuses the foreground) raises the window to the TOP of the
    // Z order with SWP_NOMOVE — it never moves it back on-screen. Parking at the bottom
    // makes "top of Z" a clean, false-positive-free signal that a Raise happened.
    const HWND_BOTTOM: isize = 1;
    let Ok(h) = win.hwnd() else { return };
    unsafe { SetWindowPos(h.0 as isize, HWND_BOTTOM, PARK_X, PARK_Y, 0, 0, FLAGS); }
}

// True when no window sits above this one in the Z order (it is the top window). The dock's
// bring_to_front fallback ends with BringWindowToTop / SetWindowPos(HWND_TOPMOST), which puts
// the parked drawer here even when the foreground was refused. Combined with the foreground
// check this catches every Raise outcome.
#[cfg(target_os = "windows")]
fn window_is_top_of_z(win: &tauri::WebviewWindow) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindow(hwnd: isize, cmd: u32) -> isize;
    }
    const GW_HWNDPREV: u32 = 3;
    let Ok(h) = win.hwnd() else { return false };
    unsafe { GetWindow(h.0 as isize, GW_HWNDPREV) == 0 }
}

#[cfg(not(target_os = "windows"))]
fn window_is_top_of_z(_win: &tauri::WebviewWindow) -> bool {
    false
}

// Add/remove the Explorer taskbar button without touching WS_VISIBLE. The dock's task list
// is EnumWindows-based (tasklist::style_is_task), independent of ITaskbarList, so deleting
// the tab hides the drawer from the taskbar while the dock still tracks it as running.
#[cfg(target_os = "windows")]
fn taskbar_tab(win: &tauri::WebviewWindow, present: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
    let Ok(h) = win.hwnd() else { return };
    let hwnd = HWND(h.0 as *mut core::ffi::c_void);
    unsafe {
        // S_OK and S_FALSE both take a reference we must release; RPC_E_CHANGED_MODE takes none.
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Ok(list) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
            let _ = list.HrInit();
            let _ = if present { list.AddTab(hwnd) } else { list.DeleteTab(hwnd) };
        }
        if initialized { CoUninitialize(); }
    }
}

#[cfg(not(target_os = "windows"))]
fn taskbar_tab(_win: &tauri::WebviewWindow, _present: bool) {}

// True only when this HWND is the actual foreground window. The parked drawer is shown
// no-activate, so startup resize/focus settling must NOT be mistaken for a dock Raise:
// only a genuine foreground activation (dock bring_to_front, Alt+Tab) may snap it back.
#[cfg(target_os = "windows")]
fn window_is_foreground(win: &tauri::WebviewWindow) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
    }
    let Ok(h) = win.hwnd() else { return false };
    unsafe { GetForegroundWindow() == h.0 as isize }
}

#[cfg(not(target_os = "windows"))]
fn window_is_foreground(win: &tauri::WebviewWindow) -> bool {
    win.is_focused().unwrap_or(false)
}

// --hidden autostart: become a visible task window (so the dock lists the resident app),
// then park off-screen and drop the taskbar button. No minimize gesture, no flash on click.
#[cfg(target_os = "windows")]
fn start_minimized(win: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
    }
    const SW_SHOWNOACTIVATE: i32 = 4;
    let Ok(h) = win.hwnd() else { return };
    unsafe { ShowWindowAsync(h.0 as isize, SW_SHOWNOACTIVATE); }
    let _ = win.set_always_on_top(false);
    park_offscreen(win);
    taskbar_tab(win, false);
    PARKED.store(true, Ordering::SeqCst);
}

// Per-window only: drop the minimize/restore transitions for the drawer so parking and
// restoring are a single frame. Other applications keep the user's animation settings.
#[cfg(target_os = "windows")]
fn disable_window_transitions(win: &tauri::WebviewWindow, disabled: bool) {
    use std::ffi::c_void;
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, value: *const c_void, size: u32) -> i32;
    }
    const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
    let Ok(h) = win.hwnd() else { return };
    let value: u32 = u32::from(disabled);
    unsafe {
        DwmSetWindowAttribute(h.0 as isize, DWMWA_TRANSITIONS_FORCEDISABLED, &value as *const u32 as *const c_void, std::mem::size_of::<u32>() as u32);
    }
}

// Keep the drawer an ordinary task window for its whole lifetime. Tauri/tao re-applies its
// own extended style on show/focus (WS_EX_TOOLWINDOW back in), so this is called after every
// show/hide, not only once at startup. Process-local only.
#[cfg(target_os = "windows")]
fn mark_tool_window(win: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    // SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED
    const FLAGS: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020;
    let Ok(h) = win.hwnd() else { return };
    let hwnd = h.0 as isize;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // tao still marks the borderless drawer WS_EX_TOOLWINDOW (0x80800A0 even with
        // skipTaskbar:false). Strip it and make it an ordinary task window, so the shell task
        // list — RustyFiles' dock included — tracks it exactly like every other app.
        let want = (ex & !WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW;
        if ex != want {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            SetWindowPos(hwnd, 0, 0, 0, 0, 0, FLAGS);
        }
    }
}

// Tauri keeps the caption bits in GWL_STYLE and relies on the default accent policy to
// hide the non-client frame. Once WCA_ACCENT_POLICY is enabled for liquid glass, DWM
// starts painting that frame again: a native title bar appears over the rounded panel.
// Remove the caption family explicitly; the taskbar identity uses GWL_EXSTYLE and is
// intentionally left to mark_tool_window.
#[cfg(target_os = "windows")]
fn strip_native_caption(win: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    const GWL_STYLE: i32 = -16;
    // WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX
    const NATIVE_FRAME_BITS: isize = 0x00CF_0000;
    // SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED
    const FLAGS: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020;
    let Ok(h) = win.hwnd() else { return };
    let hwnd = h.0 as isize;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let bare = style & !NATIVE_FRAME_BITS;
        if bare != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, bare);
        }
        // Always force a non-client recalculation. Even with the style bits already
        // clear, DWM may still present the caption cached from before the accent mode
        // was enabled (visible during a cold start until the first restore).
        SetWindowPos(hwnd, 0, 0, 0, 0, 0, FLAGS);
    }
}

#[cfg(not(target_os = "windows"))]
fn strip_native_caption(_win: &tauri::WebviewWindow) {}

/// Finishes showing the drawer: always-on-top, foreground, show timestamp, and (only on the
/// hidden -> shown edge) the `lp:visibility` notification and log line.
fn mark_panel_shown(app: &AppHandle, win: &tauri::WebviewWindow, reason: &str) {
    let gen = SHOW_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let newly_shown = !PANEL_SHOWN.swap(true, Ordering::SeqCst);
    let liquid = app.state::<AppState>().inner.lock().map(|inner| inner.native_glass).unwrap_or(false);
    strip_native_caption(win);
    // Reconcile geometry on every show edge, not only in show_window(): a shell
    // SW_RESTORE (taskbar/dock click) restores the HWND without calling show_window.
    // Without this the parked 160x28 inner size leaks through as a 1920x1080 HWND:
    // CSS presets still look full-screen, but native liquid loses both panel bounds
    // and its rounded blur region. Set PANEL_SHOWN first so resize events triggered
    // by this reconciliation are not treated as a second restore.
    fit_window_to_preset(win, liquid);
    #[cfg(target_os = "windows")]
    if liquid {
        apply_liquid_region(win, true);
        if !set_native_backdrop(win, true) {
            log_line("native-backdrop: re-apply after restore failed");
        }
        strip_native_caption(win);
    }
    let _ = win.set_always_on_top(true);
    #[cfg(target_os = "windows")]
    force_foreground(win);
    if let Some(slot) = SHOWN_AT.get() {
        if let Ok(mut t) = slot.lock() {
            *t = Some(Instant::now());
        }
    }
    if newly_shown {
        let _ = app.emit("lp:visibility", true);
        log_line(format!("window shown ({reason})"));
    }
    spawn_foreground_retry(app.clone(), gen);
}

/// Inverse of `mark_panel_shown`: the UI is told the drawer is closed, the show timestamp is
/// cleared, and the generation bump invalidates any pending foreground retry.
fn mark_panel_hidden(app: &AppHandle) {
    SHOW_GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(slot) = SHOWN_AT.get() {
        if let Ok(mut t) = slot.lock() {
            *t = None;
        }
    }
    if PANEL_SHOWN.swap(false, Ordering::SeqCst) {
        let _ = app.emit("lp:visibility", false);
        log_line("window hidden (parked off-screen)");
    }
}

fn show_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    if QUITTING.load(Ordering::SeqCst) { return; }
    PARKED.store(false, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    taskbar_tab(&win, true);
    let on_screen = panel_on_screen(&win);
    let minimized = win.is_minimized().unwrap_or(false);
    #[cfg(target_os = "windows")]
    disable_window_transitions(&win, true);
    if minimized {
        // Restore first: SW_RESTORE on a parked drawer is the fast path for hotkey, tray,
        // the single-instance relaunch and the tray menu.
        let _ = win.unminimize();
    }
    // Always sync tao's VISIBLE flag. `--hidden` parks the window through Win32
    // ShowWindowAsync, bypassing tao; IsWindowVisible is already true, but tao still
    // believes it is hidden. Restoring then hits tao's "hidden" style rebuild, which
    // clears WS_VISIBLE right after SW_RESTORE. An unconditional show() updates that
    // flag and issues SW_SHOW after the restore, even when Win32 already looks visible.
    let _ = win.show();
    let _ = win.set_always_on_top(true);
    let _ = win.set_focus();
    // Grab the foreground synchronously via AttachThreadInput. The watchdog summons the drawer
    // from a background thread that holds no foreground rights; tauri's set_focus alone loses to
    // the foreground lock, focus never sticks, and blur-hide immediately re-parks it (oscillation).
    #[cfg(target_os = "windows")]
    force_foreground(&win);
    // mark_panel_shown reconciles the preset geometry and re-applies native liquid
    // only after the HWND is restored and visible.
    mark_panel_shown(app, &win, if on_screen { "focus" } else { "show" });
    #[cfg(target_os = "windows")]
    mark_tool_window(&win);
}

// Closing the drawer — clicking beside it, pressing Esc, or clicking the dock/tray icon while
// it is open — minimizes it. The WebView2 stops compositing while iconic, the HWND remains
// valid, and the shell keeps Lumen as a running app so the next dock click is a restore.
fn hide_window(app: &AppHandle) -> bool {
    let Some(win) = app.get_webview_window("main") else { return false };
    if QUITTING.load(Ordering::SeqCst) {
        return false;
    }
    if !panel_on_screen(&win) {
        return false;
    }
    #[cfg(target_os = "windows")]
    disable_window_transitions(&win, true);
    #[cfg(target_os = "windows")]
    {
        // Drop topmost before parking so HWND_BOTTOM truly sits below every window; a parked
        // topmost window would otherwise read as "top of z" and re-trigger the watchdog.
        let _ = win.set_always_on_top(false);
        park_offscreen(&win);
        taskbar_tab(&win, false);
        PARKED.store(true, Ordering::SeqCst);
        // Parking uses SWP_NOACTIVATE, so the HWND keeps the foreground it had. On the
        // toggle/Esc/hotkey close paths the drawer is still foreground; hand focus back to the
        // desktop so the parked-watchdog does not instantly re-show it. On a blur close the
        // foreground already belongs to the clicked window, so this is skipped.
        if window_is_foreground(&win) {
            #[link(name = "user32")]
            extern "system" {
                fn GetShellWindow() -> isize;
                fn SetForegroundWindow(hwnd: isize) -> i32;
            }
            unsafe {
                let shell = GetShellWindow();
                if shell != 0 { SetForegroundWindow(shell); }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = win.minimize();
    mark_panel_hidden(app);
    #[cfg(target_os = "windows")]
    mark_tool_window(&win);
    true
}

fn mark_blur_hide() {
    if let Some(slot) = LAST_BLUR_HIDE.get() {
        if let Ok(mut t) = slot.lock() {
            *t = Some(Instant::now());
        }
    }
}

fn hidden_by_blur_recently() -> bool {
    LAST_BLUR_HIDE.get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|g| *g)
        .map(|t| t.elapsed() < Duration::from_millis(350))
        .unwrap_or(false)
}

fn toggle_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    if panel_on_screen(&win) {
        hide_window(app);
    } else {
        show_window(app);
    }
}

// The single-instance callback and tray clicks arrive on other threads; a newly shown window
// is not always allowed to take the foreground by the shell. Attach to the current foreground
// thread for the duration of the call so focus lands on the panel on the first attempt.
#[cfg(target_os = "windows")]
fn force_foreground(win: &tauri::WebviewWindow) {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn GetCurrentThreadId() -> u32;
        fn AttachThreadInput(attach: u32, attach_to: u32, enable: i32) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn BringWindowToTop(hwnd: isize) -> i32;
        fn SetFocus(hwnd: isize) -> isize;
    }
    let Ok(h) = win.hwnd() else { return };
    let hwnd = h.0 as isize;
    unsafe {
        let fg = GetForegroundWindow();
        if fg == hwnd { return; }
        let fg_tid = if fg != 0 { GetWindowThreadProcessId(fg, std::ptr::null_mut()) } else { 0 };
        let me = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != me && AttachThreadInput(me, fg_tid, 1) != 0;
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        if attached { AttachThreadInput(me, fg_tid, 0); }
    }
}

// ── Native liquid glass (rf-glass / HyperGlass engine, liquid preset only) ────
// Real D3D11 + DirectComposition refraction glass vendored from lumen-bar-native
// (the engine behind the Lumen Bar look the owner approved). It paints a rounded,
// refractive backdrop under the WebView; the CSS keeps only translucent fills on
// top. attach_with is idempotent for an already attached HWND (it just updates the
// options), so every re-show is cheap and the engine resumes after minimize.
#[cfg(target_os = "windows")]
fn set_native_backdrop(win: &tauri::WebviewWindow, enabled: bool) -> bool {
    let hwnd = match win.hwnd() { Ok(h) => h.0 as isize, Err(_) => return false };
    if !enabled {
        rf_glass::detach(hwnd);
        log_line("native-backdrop: rf-glass detached");
        return true;
    }
    let scale = win.scale_factor().unwrap_or(1.0);
    let opts = rf_glass::GlassOptions {
        dark: GLASS_DARK.load(Ordering::Relaxed),
        // No fixed pane tint: an explicit Some() here overrides the live tint
        // slider entirely (engine.rs applies w.tint last). None lets the
        // LookParams tint through, so the glass stays clear by default and
        // the owner can tune the veil from the settings panel.
        tint: None,
        radius_px: Some((38.0 * scale) as f32),
        // Cut the engine's own rounded corners to match the GDI window region.
        cut_corners: true,
        shape: None,
        shadow: None,
    };
    let ok = rf_glass::attach_with(hwnd, opts);
    log_line(format!("native-backdrop: rf-glass attach_with -> {ok}"));
    ok
}

#[cfg(not(target_os = "windows"))]
fn set_native_backdrop(_win: &tauri::WebviewWindow, _enabled: bool) -> bool { false }

#[cfg(target_os = "windows")]
fn apply_liquid_region(win: &tauri::WebviewWindow, enabled: bool) {
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateRoundRectRgn(left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> isize;
        fn DeleteObject(obj: isize) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn SetWindowRgn(hwnd: isize, hrgn: isize, redraw: i32) -> i32;
    }
    let Ok(h) = win.hwnd() else { return };
    let hwnd = h.0 as isize;
    if !enabled {
        unsafe { SetWindowRgn(hwnd, 0, 1); }
        log_line("liquid-region: cleared");
        return;
    }
    let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) else { return };
    if size.width == 0 || size.height == 0 { return; }
    // The HWND itself is the panel in native-liquid mode. Round its local client edges;
    // radius 38 CSS px is a 76 px ellipse diameter. Include the bottom/right client edge.
    let ellipse = (76.0 * scale).round() as i32;
    let right = size.width as i32;
    let bottom = size.height as i32;
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, right + 1, bottom + 1, ellipse, ellipse);
        if rgn == 0 {
            log_line("liquid-region: CreateRoundRectRgn failed");
            return;
        }
        if SetWindowRgn(hwnd, rgn, 1) == 0 {
            log_line("liquid-region: SetWindowRgn failed");
            DeleteObject(rgn);
        } else {
            log_line(format!("liquid-region: HWND {right}x{bottom} radius={ellipse}"));
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_liquid_region(_win: &tauri::WebviewWindow, _enabled: bool) {}

#[cfg(target_os = "windows")]
fn fit_window_to_preset(win: &tauri::WebviewWindow, liquid: bool) {
    let Some(monitor) = win.current_monitor().ok().flatten().or_else(|| win.primary_monitor().ok().flatten()) else { return };
    let pos = monitor.position();
    let mon = monitor.size();
    // While parked, keep the window OFF-SCREEN but still size it to the preset so the
    // glass region/backdrop line up; only a real show (PARKED cleared) places it centred.
    let parked = PARKED.load(Ordering::SeqCst);
    if !liquid {
        let (x, y) = if parked { (PARK_X, PARK_Y) } else { (pos.x, pos.y) };
        let _ = win.set_position(PhysicalPosition::new(x, y));
        let _ = win.set_size(PhysicalSize::new(mon.width, mon.height));
        return;
    }
    let Ok(scale) = win.scale_factor() else { return };
    let scale = scale.max(0.5);
    let css_w = mon.width as f64 / scale;
    let css_h = mon.height as f64 / scale;
    let panel_w = (1480.0_f64.min(css_w * 0.93) * scale).round().max(320.0) as i32;
    let panel_h = (872.0_f64.min(css_h * 0.91) * scale).round().max(240.0) as i32;
    let x = pos.x + ((mon.width as i32 - panel_w) / 2);
    let y = pos.y + ((mon.height as i32 - panel_h) / 2);
    let (fx, fy) = if parked { (PARK_X, PARK_Y) } else { (x, y) };
    let _ = win.set_position(PhysicalPosition::new(fx, fy));
    let _ = win.set_size(PhysicalSize::new(panel_w as u32, panel_h as u32));
    log_line(format!("liquid-bounds: ({x},{y}) {panel_w}x{panel_h} scale={scale:.2} parked={parked}"));
}

#[cfg(not(target_os = "windows"))]
fn fit_window_to_preset(_win: &tauri::WebviewWindow, _liquid: bool) {}

fn main() {
    // rf-glass reads this once when its capture thread starts; live refresh keeps
    // the backdrop behind other windows from freezing (lesson from lumen-bar).
    // Must happen before any engine thread exists.
    #[cfg(target_os = "windows")]
    {
        std::env::set_var("RUSTYFILES_GLASS_BG_FPS", "0");
        let _ = log::set_logger(&GLASS_LOGGER);
        log::set_max_level(log::LevelFilter::Info);
    }
    let dir = data_dir();
    SHOWN_AT.get_or_init(|| Mutex::new(None));
    LAST_BLUR_HIDE.get_or_init(|| Mutex::new(None));
    let initial_hidden = std::env::args().any(|a| a == "--hidden");

    // Defer disk reads/writes into .setup() so secondary single-instance relaunches
    // forward --show/toggle immediately without reading apps.json or writing scripts.
    let state = AppState {
        inner: Mutex::new(Inner {
            data_dir: dir,
            apps: Vec::new(),
            icon_cache: HashMap::new(),
            layout_raw: json!({ "version": 1, "showAllApps": false, "items": [] }),
            last_seen_layout: String::new(),
            native_glass: false,
        }),
        refreshing: AtomicBool::new(false),
    };

    let shortcut_plugin = tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                toggle_window(app);
            }
        })
        .build();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--hidden") {
                return;
            }
            if argv.iter().any(|a| a == "--toggle") {
                toggle_window(app);
            } else {
                // Re-launching the app (shortcut, dock, Start menu, `--show`) always means
                // "open it". Only the hotkey and tray toggle, so a second launch can never
                // close a panel the user is trying to summon.
                show_window(app);
            }
        }))
        .plugin(shortcut_plugin)
        .manage(state)
        .invoke_handler(tauri::generate_handler![get_apps, get_layout, get_surface_mode, set_glass_surface, set_glass_look, save_layout, launch, reveal_app, run_as_admin, get_system_theme, set_theme, hide, refresh, quit])
        .setup(move |app| {
            let handle = app.handle().clone();
            let win = app.get_webview_window("main").expect("main window missing");
            let _ = PROCESS_START.get_or_init(Instant::now);

            // Load app library & layout only in the primary instance.
            {
                let state = handle.state::<AppState>();
                let dir = data_dir();
                let _ = fs::create_dir_all(dir.join("icons"));
                let _ = fs::write(dir.join("enumerate-apps.ps1"), SCRIPT_BYTES);
                let apps = read_apps(&dir);
                let raw_layout = fs::read_to_string(dir.join("layout.json")).unwrap_or_default();
                let layout_value = serde_json::from_str::<Value>(&raw_layout)
                    .ok()
                    .filter(|v| v.get("items").map(Value::is_array).unwrap_or(false))
                    .unwrap_or_else(|| json!({ "version": 1, "showAllApps": false, "items": [] }));
                log_line(format!(
                    "Rust Lumen primary start; apps cache={} layoutItems={} hidden={initial_hidden}",
                    apps.len(),
                    layout_value["items"].as_array().map(|a| a.len()).unwrap_or(0)
                ));
                if let Ok(mut inner) = state.inner.lock() {
                    inner.data_dir = dir;
                    inner.apps = apps;
                    inner.layout_raw = layout_value;
                    inner.last_seen_layout = raw_layout;
                };
            }

            // Keep the default CSS surface: the dark blue radial #backdrop plus the
            // centered frosted .stage. Native blur (and its full-bleed native-glass
            // overrides) would replace that composition with a screen-filling pane.
            let _ = &win;
            if let Ok(mut inner) = handle.state::<AppState>().inner.lock() {
                inner.native_glass = false;
            }

            // Ordinary task window from the first frame: the dock must list the drawer as a
            // running app so its click resolves to Raise/Minimize on a live HWND.
            #[cfg(target_os = "windows")]
            {
                mark_tool_window(&win);
                strip_native_caption(&win);
                if initial_hidden {
                    start_minimized(&win);
                }
            }

            // Safety net: any foreground activation of the parked drawer (RustyFiles dock
            // Raise -> bring_to_front, Alt+Tab, taskbar) must snap it back even if tao never
            // emits Focused(true) for that activation. Poll only while parked; 40ms is
            // imperceptible, and the parked window is never foreground during startup.
            #[cfg(target_os = "windows")]
            {
                let wh = handle.clone();
                thread::spawn(move || {
                    let mut was_parked = false;
                    let mut parked_since = Instant::now();
                    loop {
                        thread::sleep(Duration::from_millis(40));
                        if QUITTING.load(Ordering::SeqCst) { return; }
                        let parked = PARKED.load(Ordering::SeqCst);
                        if parked && !was_parked { parked_since = Instant::now(); }
                        was_parked = parked;
                        if !parked { continue; }
                        // Ignore Raise signals during the startup grace: a fresh --hidden launch
                        // holds the foreground naturally and must stay parked.
                        if !past_startup_grace() { continue; }
                        let Some(w) = wh.get_webview_window("main") else { continue };
                        // Foreground granted: the dock's SetForegroundWindow succeeded.
                        if window_is_foreground(&w) {
                            log_line("parked-watchdog: foreground detected");
                            show_window(&wh);
                            continue;
                        }
                        // Foreground refused: bring_to_front's fallback still raised us to the
                        // top of the Z order (SWP_NOMOVE, so still off-screen). Snap back on that
                        // too. A short grace skips the startup settle so an initial z-order blip
                        // cannot summon the drawer by itself.
                        if parked_since.elapsed() >= Duration::from_millis(400) && window_is_top_of_z(&w) {
                            log_line("parked-watchdog: top-of-z detected (foreground refused)");
                            show_window(&wh);
                        }
                    }
                });
            }

            #[cfg(target_os = "windows")]
            {
                // Do NOT call SetCurrentProcessExplicitAppUserModelID here. An explicit id
                // makes RustyFiles group the window under that id instead of the exe path,
                // so the pinned app keeps an empty window list, every dock click becomes
                // Answer::Start and the 900ms starting mark under the icon never clears.
            }

            // Global hotkey: primary Ctrl+Shift+Space, fallback Ctrl+Alt+Space.
            use tauri_plugin_global_shortcut::GlobalShortcutExt;
            let gs = app.global_shortcut();
            let primary = gs.register("CommandOrControl+Shift+Space");
            let registered_primary = primary.is_ok();
            if !registered_primary {
                let _ = gs.register("CommandOrControl+Alt+Space");
            }
            log_line(format!("hotkey Ctrl+Shift+Space registered: {registered_primary} err={:?}", primary.err()));

            // Tray.
            let open_item = MenuItem::with_id(app, "open", "打开 Lumen Launchpad", true, None::<&str>)?;
            let rescan_item = MenuItem::with_id(app, "rescan", "重新扫描应用", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 Lumen", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &rescan_item, &quit_item])?;
            let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            let _tray = TrayIconBuilder::with_id("lumen-tray")
                .icon(tray_icon)
                .tooltip("Lumen Launchpad")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => show_window(app),
                    "rescan" => spawn_refresh(app.clone(), true),
                    "quit" => {
                        exit_immediately(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        // A visible panel loses focus on tray mouse-down and is already hidden
                        // by the time the button comes up; do not let that same click reopen it.
                        if hidden_by_blur_recently() { return; }
                        toggle_window(tray.app_handle());
                    }
                })
                .build(app)?;

            // Focus loss minimizes the drawer immediately. Only a bounce in the first 120ms
            // after show() is a cold-start race with the shell's foreground; that one waits
            // for the short retry to settle before deciding.
            let blur_handle = handle.clone();
            win.on_window_event(move |event| {
                match event {
                    WindowEvent::Focused(false) => {
                        if QUITTING.load(Ordering::SeqCst) {
                            return;
                        }
                        let elapsed = shown_ago().unwrap_or(Duration::from_secs(99));
                        if elapsed.as_millis() as u64 >= STARTUP_RACE_MS {
                            if hide_window(&blur_handle) { mark_blur_hide(); }
                            return;
                        }
                        // Startup focus bounce: let the foreground retry finish, then check
                        // once. A newer --show bumps SHOW_GEN and invalidates this check.
                        let gen = SHOW_GEN.load(Ordering::SeqCst);
                        let h = blur_handle.clone();
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(FOCUS_SETTLE_MS));
                            if QUITTING.load(Ordering::SeqCst) { return; }
                            if SHOW_GEN.load(Ordering::SeqCst) != gen { return; }
                            let Some(w) = h.get_webview_window("main") else { return };
                            if panel_on_screen(&w) && !w.is_focused().unwrap_or(false) {
                                if hide_window(&h) { mark_blur_hide(); }
                            }
                        });
                    }
                    WindowEvent::Focused(true) => {
                        // The drawer was restored by the shell (RustyFiles dock click ->
                        // ShowWindowAsync(SW_RESTORE), taskbar, Alt+Tab...). Adopt that show:
                        // re-assert topmost/foreground and tell the UI it is visible again.
                        if QUITTING.load(Ordering::SeqCst) || PANEL_SHOWN.load(Ordering::SeqCst) {
                            return;
                        }
                        let Some(w) = blur_handle.get_webview_window("main") else { return };
                        // A dock Raise on the parked drawer is adopted by the parked-watchdog
                        // (foreground OR top-of-z), which grabs the foreground synchronously.
                        // Doing it here too races the watchdog and re-parks via blur-hide.
                        if PARKED.load(Ordering::SeqCst) {
                            return;
                        }
                        if !panel_on_screen(&w) {
                            return;
                        }
                        #[cfg(target_os = "windows")]
                        disable_window_transitions(&w, true);
                        mark_panel_shown(&blur_handle, &w, "restored");
                    }
                    WindowEvent::Resized(_) => {
                        // Some shells minimize/restore without a focus event; reconcile the
                        // state from the window itself so the UI is never left out of sync
                        // and a shell restore (dock SW_RESTORE, taskbar, Alt+Tab) still
                        // re-asserts topmost/foreground.
                        if QUITTING.load(Ordering::SeqCst) {
                            return;
                        }
                        let Some(w) = blur_handle.get_webview_window("main") else { return };
                        if !w.is_visible().unwrap_or(false) {
                            return;
                        }
                        if PARKED.load(Ordering::SeqCst) {
                            // The parked-watchdog owns Raise detection; a startup resize while the
                            // launch foreground is held must not summon the --hidden drawer.
                            return;
                        }
                        if w.is_minimized().unwrap_or(false) {
                            mark_panel_hidden(&blur_handle);
                        } else if !PANEL_SHOWN.load(Ordering::SeqCst) {
                            #[cfg(target_os = "windows")]
                            disable_window_transitions(&w, true);
                            mark_panel_shown(&blur_handle, &w, "restored");
                        }
                    }
                    _ => {}
                }
            });

            spawn_layout_watcher(handle.clone());
            spawn_theme_watcher(handle.clone());
            spawn_refresh(handle.clone(), false);

            if !initial_hidden {
                let show_handle = handle.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(60));
                    show_window(&show_handle);
                });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Lumen");

    app.run(|_app, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            QUITTING.store(true, Ordering::SeqCst);
        }
    });
}
