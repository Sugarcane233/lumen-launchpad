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
const AUMID: &str = "Lumen.Launchpad";

static QUITTING: AtomicBool = AtomicBool::new(false);
static SHOWN_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn log_line(message: impl AsRef<str>) {
    let path = std::env::temp_dir().join("lumen-rs.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", now_secs(), message.as_ref());
    }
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
        Ok(inner) if inner.native_glass => "native".into(),
        _ => "css".into(),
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
    let is_fs_path = target.len() > 2
        && target.as_bytes()[1] == b':'
        && (target.ends_with(".exe") || target.ends_with(".bat") || target.ends_with(".cmd") || target.ends_with(".lnk"));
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
    if let Some(win) = app.get_webview_window("main") {
        let t = if theme == "dark" { tauri::Theme::Dark } else { tauri::Theme::Light };
        let _ = win.set_theme(Some(t));
        let native = app.state::<AppState>().inner.lock().map(|i| i.native_glass).unwrap_or(false);
        if native { apply_native_acrylic(&win); }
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
    QUITTING.store(true, Ordering::SeqCst);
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

fn show_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    let native = app.state::<AppState>().inner.lock().map(|i| i.native_glass).unwrap_or(false);
    if native {
        apply_native_acrylic(&win);
    }
    if let Ok(Some(monitor)) = win.primary_monitor() {
        let pos = monitor.position();
        let size = monitor.size();
        let _ = win.set_position(PhysicalPosition::new(pos.x, pos.y));
        let _ = win.set_size(PhysicalSize::new(size.width, size.height));
    }
    let _ = win.set_always_on_top(true);
    let _ = win.show();
    let _ = win.set_focus();
    if let Some(slot) = SHOWN_AT.get() {
        if let Ok(mut t) = slot.lock() {
            *t = Some(Instant::now());
        }
    }
    let _ = app.emit("lp:visibility", true);
    log_line("window shown");
}

fn hide_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    if !win.is_visible().unwrap_or(false) {
        return;
    }
    let _ = app.emit("lp:visibility", false);
    let _ = win.hide();
    log_line("window hidden");
}

fn toggle_window(app: &AppHandle) {
    let Some(win) = app.get_webview_window("main") else { return };
    if win.is_visible().unwrap_or(false) {
        hide_window(app);
    } else {
        show_window(app);
    }
}

// ── RustyFiles-style native acrylic ─────────────────────────────────────────────
// RustyFiles (native Rust / GPUI) resolves user32!SetWindowCompositionAttribute at runtime and
// enables WCA_ACCENT_POLICY blur. We do the same on the raw HWND behind WebView2. Tint is ABGR.
#[cfg(target_os = "windows")]
fn apply_native_acrylic(win: &tauri::WebviewWindow) -> bool {
    // Win11 22H2+: window-vibrancy asks DWM for the real transient Acrylic backdrop
    // (DWMWA_SYSTEMBACKDROP_TYPE). The older SetWindowCompositionAttribute path below only
    // produced a flat tinted sheet on this machine, hiding the desktop instead of blurring it.
    match window_vibrancy::apply_acrylic(win, Some((116, 164, 232, 128))) {
        Ok(_) => {
            log_line("acrylic: DWM transient backdrop applied via window-vibrancy");
            return true;
        }
        Err(err) => log_line(format!("acrylic: window-vibrancy failed ({err}); trying legacy SWCA")),
    }
    use std::ffi::c_void;
    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }
    #[repr(C)]
    struct CompositionData {
        attribute: u32,
        data: *mut c_void,
        size: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }
    let hwnd = match win.hwnd() {
        Ok(h) => h.0 as isize,
        Err(err) => {
            log_line(format!("acrylic: no hwnd: {err}"));
            return false;
        }
    };
    unsafe {
        let wide: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let lib = LoadLibraryW(wide.as_ptr());
        if lib.is_null() {
            log_line("acrylic: LoadLibraryW(user32.dll) failed");
            return false;
        }
        let proc = GetProcAddress(lib, b"SetWindowCompositionAttribute\0".as_ptr());
        if proc.is_null() {
            log_line("acrylic: SetWindowCompositionAttribute not found");
            return false;
        }
        let setter: unsafe extern "system" fn(isize, *mut CompositionData) -> i32 = std::mem::transmute(proc);
        // ACCENT_ENABLE_ACRYLICBLURBEHIND = 4, ACCENT_FLAG_DRAW_ALL_BORDERS = 2
        // Gradient 0x80E8A474 = A 128, B 232, G 164, R 116 → deeper cool sky-blue acrylic.
        // A saturated tint keeps the blurred wallpaper visible with RustyFiles-like blue depth,
        // while the CSS frost layers on top lift the stage to a light milky glass.
        let mut policy = AccentPolicy { accent_state: 4, accent_flags: 2, gradient_color: 0x80E8_A474, animation_id: 0 };
        let mut data = CompositionData {
            attribute: 19, // WCA_ACCENT_POLICY
            data: (&mut policy as *mut AccentPolicy).cast::<c_void>(),
            size: std::mem::size_of::<AccentPolicy>() as u32,
        };
        let ok = setter(hwnd, &mut data);
        log_line(format!("acrylic: SetWindowCompositionAttribute -> {ok}"));
        ok != 0
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_native_acrylic(_win: &tauri::WebviewWindow) -> bool {
    false
}

fn main() {
    let dir = data_dir();
    let _ = fs::create_dir_all(dir.join("icons"));
    let _ = fs::write(dir.join("enumerate-apps.ps1"), SCRIPT_BYTES);
    let apps = read_apps(&dir);
    let raw_layout = fs::read_to_string(dir.join("layout.json")).unwrap_or_default();
    let layout_value = serde_json::from_str::<Value>(&raw_layout)
        .ok()
        .filter(|v| v.get("items").map(Value::is_array).unwrap_or(false))
        .unwrap_or_else(|| json!({ "version": 1, "showAllApps": false, "items": [] }));
    SHOWN_AT.get_or_init(|| Mutex::new(None));
    let initial_hidden = std::env::args().any(|a| a == "--hidden");
    log_line(format!("Rust Lumen starting; apps cache={} layoutItems={} hidden={initial_hidden}", apps.len(), layout_value["items"].as_array().map(|a| a.len()).unwrap_or(0)));

    let state = AppState {
        inner: Mutex::new(Inner {
            data_dir: dir,
            apps,
            icon_cache: HashMap::new(),
            layout_raw: layout_value,
            last_seen_layout: raw_layout,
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
            if argv.iter().any(|a| a == "--show") {
                show_window(app);
            } else {
                toggle_window(app);
            }
        }))
        .plugin(shortcut_plugin)
        .manage(state)
        .invoke_handler(tauri::generate_handler![get_apps, get_layout, get_surface_mode, save_layout, launch, reveal_app, run_as_admin, get_system_theme, set_theme, hide, refresh, quit])
        .setup(move |app| {
            let handle = app.handle().clone();
            let win = app.get_webview_window("main").expect("main window missing");

            let native = apply_native_acrylic(&win);
            if let Ok(mut inner) = handle.state::<AppState>().inner.lock() {
                inner.native_glass = native;
            }

            #[cfg(target_os = "windows")]
            {
                use std::ffi::c_void;
                #[link(name = "shell32")]
                extern "system" {
                    fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
                }
                let wide: Vec<u16> = format!("{AUMID}\0").encode_utf16().collect();
                let hr = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
                log_line(format!("SetCurrentProcessExplicitAppUserModelID -> {hr}"));
                let _ = std::mem::size_of::<c_void>();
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
                        QUITTING.store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        toggle_window(tray.app_handle());
                    }
                })
                .build(app)?;

            // Blur/focus loss hides the drawer (ignore the first 220ms to avoid open-race).
            let blur_handle = handle.clone();
            win.on_window_event(move |event| {
                if let WindowEvent::Focused(false) = event {
                    if QUITTING.load(Ordering::SeqCst) {
                        return;
                    }
                    let elapsed = SHOWN_AT.get()
                        .and_then(|slot| slot.lock().ok())
                        .and_then(|guard| *guard)
                        .map(|t| t.elapsed())
                        .unwrap_or(Duration::from_secs(99));
                    if elapsed >= Duration::from_millis(220) {
                        hide_window(&blur_handle);
                    }
                }
            });

            spawn_layout_watcher(handle.clone());
            spawn_theme_watcher(handle.clone());
            spawn_refresh(handle.clone(), false);

            if !initial_hidden {
                let show_handle = handle.clone();
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(260));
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
