//! Z Browser — a lightweight Arc-style browser for macOS.
//!
//! Architecture in one paragraph: the shell webview renders the
//! Indonesian sidebar UI (gradient sidebar, address field, pinned
//! favorites, today's tabs, workspaces at the bottom — the layout
//! the owner approved in the preview) and reports layout state;
//! exactly ONE native child webview exists at a time, showing the
//! active tab's page on the system WebKit engine (no bundled
//! engine, so the app stays small and light on battery). Every
//! other tab sleeps: its webview is closed, only its URL/title are
//! kept, and opening it reloads the page from the start — the
//! deliberate trade-off the owner accepted for lightness (a slept
//! tab also loses its back/forward stack). Workspaces (Kerja /
//! Z Project / Pribadi) each keep their own tab list and last
//! active tab. Tabs, favorites, and local history persist in
//! `browser.json` in the app data dir; one fixed browser profile
//! keeps logins across tabs. No Chrome extensions, no cross-device
//! sync, no split view (owner-agreed v1 limits).
//!
//! Tab pages get zero Tauri IPC (capabilities/default.json is
//! shell-only, commands reject non-shell callers). Pages report
//! URL/title, download filenames, and Cmd shortcuts through
//! hidden-iframe signal navigations Rust intercepts (nav.rs).
//! Downloads land in the Mac Downloads folder, blob: links
//! included, existing files never overwritten. File drag-drop
//! belongs to the page (`disable_drag_drop_handler`, Z Deck
//! lesson). Separate app from Z Deck and Gamerz — bundle id
//! `app.zbrowser.desktop`, never overwrites either.

mod nav;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::webview::{DownloadEvent, NewWindowResponse, WebviewBuilder};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl, WindowBuilder,
};

/// The one live tab webview. Sleeping tabs have no webview at all.
const PAGE_LABEL: &str = "page";
/// Fixed profile so logins persist across tabs and restarts.
#[allow(dead_code)] // unused off macOS/Windows (data_directory there)
const PROFILE_BYTES: [u8; 16] = [
    0x7a, 0x62, 0x72, 0x6f, 0x77, 0x73, 0x65, 0x72, 0x2d, 0x70, 0x72, 0x6f, 0x66, 0x69, 0x6c, 0x65,
];
/// Content margin around the floating page card (preview layout).
const PAGE_MARGIN: f64 = 10.0;
const HISTORY_CAP: usize = 500;

// ------------------------------------------------------------------ model

#[derive(Clone, Serialize, Deserialize)]
struct Tab {
    id: String,
    url: String,
    title: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Workspace {
    id: String,
    name: String,
    tabs: Vec<Tab>,
    active_tab: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Favorite {
    title: String,
    url: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct HistoryEntry {
    title: String,
    url: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct Persist {
    workspaces: Vec<Workspace>,
    active_workspace: String,
    favorites: Vec<Favorite>,
    history: Vec<HistoryEntry>,
    #[serde(default = "default_true")]
    sidebar_open: bool,
}

fn default_true() -> bool {
    true
}

fn make_tab(url: &str, title: &str) -> Tab {
    Tab {
        id: uuid::Uuid::new_v4().to_string(),
        url: url.to_string(),
        title: title.to_string(),
    }
}

impl Default for Persist {
    fn default() -> Self {
        let kerja_tab = make_tab("https://www.youtube.com", "YouTube");
        let kerja_active = kerja_tab.id.clone();
        Persist {
            workspaces: vec![
                Workspace {
                    id: "kerja".into(),
                    name: "Kerja".into(),
                    tabs: vec![kerja_tab],
                    active_tab: Some(kerja_active),
                },
                Workspace {
                    id: "z-project".into(),
                    name: "Z Project".into(),
                    tabs: Vec::new(),
                    active_tab: None,
                },
                Workspace {
                    id: "pribadi".into(),
                    name: "Pribadi".into(),
                    tabs: Vec::new(),
                    active_tab: None,
                },
            ],
            active_workspace: "kerja".into(),
            favorites: vec![
                Favorite {
                    title: "Muse".into(),
                    url: "https://muse.ai".into(),
                },
                Favorite {
                    title: "YouTube".into(),
                    url: "https://www.youtube.com".into(),
                },
                Favorite {
                    title: "Drive".into(),
                    url: "https://drive.google.com".into(),
                },
                Favorite {
                    title: "GitHub".into(),
                    url: "https://github.com".into(),
                },
            ],
            history: Vec::new(),
            sidebar_open: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    sidebar_open: bool,
    viewport_w: f64,
    viewport_h: f64,
}

#[derive(Clone, Copy)]
struct Bounds {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

struct AppState {
    data_dir: PathBuf,
    persist: Mutex<Persist>,
    layout: Mutex<Layout>,
    /// Tab id the live page webview currently shows, if any.
    live_tab: Mutex<Option<String>>,
    /// Intended filename for the next download, signalled by the
    /// init script as a blob: download click proceeds.
    pending_download_name: Mutex<Option<(String, Instant)>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateView {
    workspaces: Vec<Workspace>,
    active_workspace: String,
    favorites: Vec<Favorite>,
    history: Vec<HistoryEntry>,
    sidebar_open: bool,
}

// ------------------------------------------------------------- persistence

fn state_path(state: &AppState) -> PathBuf {
    state.data_dir.join("browser.json")
}

fn save_persist(state: &AppState) -> Result<(), String> {
    let persist = state.persist.lock().unwrap().clone();
    let text = serde_json::to_string_pretty(&persist).map_err(|e| e.to_string())?;
    // Write-then-rename so a crash mid-write cannot truncate the file.
    let tmp = state.data_dir.join("browser.json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, state_path(state)).map_err(|e| e.to_string())
}

fn load_persist(data_dir: &PathBuf) -> Persist {
    let path = data_dir.join("browser.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Persist::default();
    };
    match serde_json::from_str::<Persist>(&text) {
        Ok(mut persist) => {
            if persist.workspaces.is_empty() {
                return Persist::default();
            }
            if !persist
                .workspaces
                .iter()
                .any(|w| w.id == persist.active_workspace)
            {
                persist.active_workspace = persist.workspaces[0].id.clone();
            }
            for workspace in &mut persist.workspaces {
                let active_ok = workspace
                    .active_tab
                    .as_ref()
                    .map(|id| workspace.tabs.iter().any(|t| &t.id == id))
                    .unwrap_or(false);
                if !active_ok {
                    workspace.active_tab = workspace.tabs.first().map(|t| t.id.clone());
                }
            }
            persist
        }
        Err(_) => Persist::default(),
    }
}

fn ensure_shell(webview: &tauri::Webview) -> Result<(), String> {
    if webview.label() == "shell" {
        Ok(())
    } else {
        Err("Perintah ini hanya untuk antarmuka Z Browser.".to_string())
    }
}

fn snapshot(app: &AppHandle) -> StateView {
    let state = app.state::<AppState>();
    let persist = state.persist.lock().unwrap();
    StateView {
        workspaces: persist.workspaces.clone(),
        active_workspace: persist.active_workspace.clone(),
        favorites: persist.favorites.clone(),
        // Shell only needs the recent slice for the home page.
        history: persist.history.iter().take(30).cloned().collect(),
        sidebar_open: persist.sidebar_open,
    }
}

fn emit_state(app: &AppHandle) {
    let _ = app.emit("state-changed", snapshot(app));
}

fn user_agent() -> &'static str {
    // A plain Chrome UA: Google sign-in is known to reject some
    // embedded-webview user agents (Z Deck lesson).
    #[cfg(target_os = "windows")]
    {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
    #[cfg(target_os = "macos")]
    {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}

// ----------------------------------------------------------------- bounds

fn fit_shell(app: &AppHandle, window: &tauri::window::Window) {
    if let Ok(size) = window.inner_size() {
        if let Some(shell) = app.get_webview("shell") {
            let _ = shell.set_position(tauri::PhysicalPosition::new(0, 0));
            let _ = shell.set_size(size);
        }
    }
    let _ = app.emit("refit-bounds", ());
}

/// Vertical offset between the shell viewport and the native page
/// coordinate space. Zero since the overlay titlebar: both span
/// the whole window frame.
fn frame_top_offset(window: &tauri::window::Window) -> f64 {
    // Overlay titlebar (0.1.1 polish): the shell viewport spans the
    // whole window frame and the traffic lights float on the
    // sidebar, so native page coordinates and shell coordinates
    // share one origin — no titlebar offset. (With a classic
    // titlebar this had to add the 28px titlebar height; keeping
    // that clamp here would push the page card 28px too low.)
    let _ = window;
    0.0
}

/// Sidebar width; must match styles.css (`width: min(300px, 40vw)`).
fn sidebar_width(viewport_w: f64) -> f64 {
    (viewport_w * 0.40).min(300.0)
}

/// Floating page-card rect computed in Rust from layout + viewport.
fn compute_bounds(
    viewport_w: f64,
    viewport_h: f64,
    sidebar_open: bool,
    top_offset: f64,
) -> Bounds {
    let viewport_w = viewport_w.max(320.0);
    let viewport_h = viewport_h.max(320.0);
    let side = if sidebar_open {
        sidebar_width(viewport_w)
    } else {
        0.0
    };
    Bounds {
        x: side + PAGE_MARGIN,
        y: PAGE_MARGIN + top_offset,
        width: (viewport_w - side - PAGE_MARGIN * 2.0).max(50.0),
        height: (viewport_h - PAGE_MARGIN * 2.0).max(50.0),
    }
}

fn current_bounds(app: &AppHandle) -> Bounds {
    let state = app.state::<AppState>();
    let layout = *state.layout.lock().unwrap();
    let top_offset = app
        .get_window("main")
        .map(|w| frame_top_offset(&w))
        .unwrap_or(0.0);
    compute_bounds(
        layout.viewport_w,
        layout.viewport_h,
        layout.sidebar_open,
        top_offset,
    )
}

// -------------------------------------------------------------- downloads

fn sanitize_download_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "unduhan".to_string()
    } else {
        cleaned.chars().take(180).collect()
    }
}

fn unique_download_path(dir: &std::path::Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
        _ => (name.to_string(), String::new()),
    };
    for n in 1..1000 {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem} ({}){ext}", uuid::Uuid::new_v4()))
}

/// Downloads land in the Mac Downloads folder, blob: links
/// included, existing files never overwritten (Z Deck handler).
fn download_handler(
    app: AppHandle,
) -> impl Fn(tauri::Webview, DownloadEvent<'_>) -> bool + Send + Sync {
    let last_name: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    move |_webview, event| match event {
        DownloadEvent::Requested { url, destination } => {
            let pending = {
                let state = app.state::<AppState>();
                let value = state.pending_download_name.lock().unwrap().take();
                value.and_then(|(name, at)| (at.elapsed().as_secs() < 15).then_some(name))
            };
            let fallback = url
                .path_segments()
                .and_then(|mut parts| parts.next_back())
                .filter(|part| !part.is_empty() && part.contains('.'))
                .map(|part| percent_decode_lossy(part));
            let name = sanitize_download_name(
                pending.as_deref().or(fallback.as_deref()).unwrap_or("unduhan"),
            );
            if let Ok(dir) = app.path().download_dir() {
                let _ = std::fs::create_dir_all(&dir);
                let path = unique_download_path(&dir, &name);
                *last_name.lock().unwrap() =
                    path.file_name().map(|n| n.to_string_lossy().to_string());
                *destination = path;
            }
            true
        }
        DownloadEvent::Finished { path, success, .. } => {
            let saved = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .or_else(|| last_name.lock().unwrap().take());
            let message = if success {
                match saved {
                    Some(name) => format!("{name} tersimpan di folder Unduhan."),
                    None => "Unduhan selesai, tersimpan di folder Unduhan.".to_string(),
                }
            } else {
                "Unduhan gagal.".to_string()
            };
            let _ = app.emit("shell-toast", message);
            true
        }
        _ => true,
    }
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = if bytes[i] == b'%' && i + 2 < bytes.len() {
            u8::from_str_radix(&input[i + 1..i + 3], 16).ok()
        } else {
            None
        };
        if let Some(byte) = decoded {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

// ------------------------------------------------------------ page events

#[derive(Deserialize)]
struct PageState {
    url: String,
    title: String,
}

/// Record the live page's URL/title onto its tab + local history.
fn handle_page_state(app: &AppHandle, payload: &str) {
    let Ok(page) = serde_json::from_str::<PageState>(payload) else {
        return;
    };
    if !(page.url.starts_with("http://") || page.url.starts_with("https://")) {
        return;
    }
    let changed = {
        let state = app.state::<AppState>();
        let live = state.live_tab.lock().unwrap().clone();
        let Some(tab_id) = live else { return };
        let mut persist = state.persist.lock().unwrap();
        let mut changed = false;
        for workspace in &mut persist.workspaces {
            if let Some(tab) = workspace.tabs.iter_mut().find(|t| t.id == tab_id) {
                if tab.url != page.url {
                    tab.url = page.url.clone();
                    changed = true;
                }
                let title = page.title.trim();
                if !title.is_empty() && tab.title != title {
                    tab.title = title.chars().take(120).collect();
                    changed = true;
                }
                break;
            }
        }
        if changed {
            // Local history, newest first, de-duplicated by URL.
            persist.history.retain(|h| h.url != page.url);
            persist.history.insert(
                0,
                HistoryEntry {
                    title: if page.title.trim().is_empty() {
                        page.url.clone()
                    } else {
                        page.title.trim().chars().take(120).collect()
                    },
                    url: page.url.clone(),
                },
            );
            persist.history.truncate(HISTORY_CAP);
        }
        // Drop the guard before saving: save_persist locks again
        // and std Mutex is not reentrant (would deadlock).
        drop(persist);
        if changed {
            let _ = save_persist(&state);
        }
        changed
    };
    if changed {
        emit_state(app);
    }
}

fn handle_key_signal(app: &AppHandle, action: &str) {
    match action {
        "new-tab" => {
            let _ = create_tab(app, None);
        }
        "close-tab" => {
            let active = {
                let state = app.state::<AppState>();
                let persist = state.persist.lock().unwrap();
                persist
                    .workspaces
                    .iter()
                    .find(|w| w.id == persist.active_workspace)
                    .and_then(|w| w.active_tab.clone())
            };
            if let Some(tab_id) = active {
                let _ = close_tab_inner(app, &tab_id);
            }
        }
        "address" => {
            let _ = app.emit("focus-address", ());
        }
        "reload" => {
            if let Some(page) = app.get_webview(PAGE_LABEL) {
                let _ = page.reload();
            }
        }
        _ => {}
    }
}

/// Shared navigation decision for the page view and auth popups.
fn nav_decision(app: &AppHandle, url: &Url) -> bool {
    if let Some(payload) = nav::signal_payload(url, nav::STATE_PREFIX) {
        handle_page_state(app, &payload);
        return false;
    }
    if let Some(name) = nav::signal_payload(url, nav::DOWNLOAD_NAME_PREFIX) {
        let state = app.state::<AppState>();
        *state.pending_download_name.lock().unwrap() = Some((name, Instant::now()));
        return false;
    }
    if let Some(action) = nav::signal_payload(url, nav::KEY_PREFIX) {
        handle_key_signal(app, &action);
        return false;
    }
    if nav::is_system_scheme(url) {
        let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
        return false;
    }
    // Plain navigations (login redirects, embeds) stay in-app,
    // never handed to the system browser.
    nav::navigation_allowed(url)
}

// --------------------------------------------------------------- live tab

fn active_tab(app: &AppHandle) -> Option<Tab> {
    let state = app.state::<AppState>();
    let persist = state.persist.lock().unwrap();
    let workspace = persist
        .workspaces
        .iter()
        .find(|w| w.id == persist.active_workspace)?;
    let tab_id = workspace.active_tab.as_ref()?;
    workspace.tabs.iter().find(|t| &t.id == tab_id).cloned()
}

/// Make the live page webview match the active tab: close it when
/// the tab changed (the old tab sleeps — that is the lightness),
/// create it at the tab's URL, hide it on the home page (empty
/// URL, shell renders favorites + history instead).
fn sync_page(app: &AppHandle) -> Result<(), String> {
    let tab = active_tab(app);
    let want_live = tab
        .as_ref()
        .filter(|t| t.url.starts_with("http://") || t.url.starts_with("https://"))
        .map(|t| t.id.clone());
    let live = {
        let state = app.state::<AppState>();
        let live = state.live_tab.lock().unwrap().clone();
        live
    };
    if live != want_live {
        if let Some(page) = app.get_webview(PAGE_LABEL) {
            let _ = page.close();
        }
        let state = app.state::<AppState>();
        *state.live_tab.lock().unwrap() = None;
    }
    let Some(tab) = tab.filter(|_| want_live.is_some()) else {
        return Ok(());
    };
    if app.get_webview(PAGE_LABEL).is_none() {
        let window = app
            .get_window("main")
            .ok_or_else(|| "Jendela utama belum siap.".to_string())?;
        let bounds = current_bounds(app);
        let app_nav = app.clone();
        let app_popup = app.clone();
        let mut builder = WebviewBuilder::new(
            PAGE_LABEL,
            WebviewUrl::External(
                Url::parse(&tab.url).map_err(|e| format!("Alamat tidak valid: {e}"))?,
            ),
        )
        .user_agent(user_agent())
        .initialization_script(nav::init_script())
        .zoom_hotkeys_enabled(true)
        // Tauri's native drag-drop handler intercepts OS file drags
        // before the page sees them (Z Deck lesson).
        .disable_drag_drop_handler()
        .on_download(download_handler(app.clone()))
        .on_navigation(move |url| nav_decision(&app_nav, url))
        .on_new_window(move |url, features| {
            if !nav::navigation_allowed(&url) {
                return NewWindowResponse::Deny;
            }
            if nav::is_auth_host(&url) {
                // Sign-in popups stay real windows in the same
                // profile; the opener may wait on postMessage.
                let label = format!("auth-{}", uuid::Uuid::new_v4());
                let mut window_builder =
                    tauri::WebviewWindowBuilder::new(&app_popup, &label, WebviewUrl::External(url))
                        .disable_drag_drop_handler()
                        .on_download(download_handler(app_popup.clone()))
                        .title("Masuk")
                        .inner_size(520.0, 720.0)
                        .user_agent(user_agent())
                        .initialization_script(nav::init_script())
                        .window_features(features);
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                {
                    window_builder = window_builder.profile_identifier(PROFILE_BYTES);
                }
                #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                {
                    let state = app_popup.state::<AppState>();
                    window_builder =
                        window_builder.data_directory(state.data_dir.join("profile"));
                }
                return match window_builder.build() {
                    Ok(window) => NewWindowResponse::Create { window },
                    Err(_) => NewWindowResponse::Deny,
                };
            }
            // Everything else becomes a new sidebar tab. Spawned so
            // the callback never re-enters webview creation inline.
            let app_tab = app_popup.clone();
            let target = url.to_string();
            std::thread::spawn(move || {
                let _ = create_tab(&app_tab, Some(target));
            });
            NewWindowResponse::Deny
        });
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            builder = builder.profile_identifier(PROFILE_BYTES);
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            let state = app.state::<AppState>();
            builder = builder.data_directory(state.data_dir.join("profile"));
        }
        window
            .add_child(
                builder,
                LogicalPosition::new(bounds.x, bounds.y),
                LogicalSize::new(bounds.width, bounds.height),
            )
            .map_err(|e| format!("Tidak bisa membuka halaman: {e}"))?;
        let state = app.state::<AppState>();
        *state.live_tab.lock().unwrap() = Some(tab.id.clone());
    }
    // Place + show the live page at the current card rect.
    if let Some(page) = app.get_webview(PAGE_LABEL) {
        let bounds = current_bounds(app);
        let _ = page.set_position(LogicalPosition::new(bounds.x, bounds.y));
        let _ = page.set_size(LogicalSize::new(bounds.width, bounds.height));
        let _ = page.show();
    }
    Ok(())
}

fn create_tab(app: &AppHandle, url: Option<String>) -> Result<StateView, String> {
    let tab = make_tab(url.as_deref().unwrap_or(""), "Tab baru");
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        let active = persist.active_workspace.clone();
        if let Some(workspace) = persist.workspaces.iter_mut().find(|w| w.id == active) {
            workspace.active_tab = Some(tab.id.clone());
            workspace.tabs.push(tab);
        }
        drop(persist);
        save_persist(&state)?;
    }
    sync_page(app)?;
    emit_state(app);
    if url.is_none() {
        let _ = app.emit("focus-address", ());
    }
    Ok(snapshot(app))
}

fn close_tab_inner(app: &AppHandle, tab_id: &str) -> Result<StateView, String> {
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        for workspace in &mut persist.workspaces {
            if let Some(index) = workspace.tabs.iter().position(|t| t.id == tab_id) {
                let was_active = workspace.active_tab.as_deref() == Some(tab_id);
                workspace.tabs.remove(index);
                if was_active {
                    // Land on the neighbour, like a normal browser.
                    let next = workspace
                        .tabs
                        .get(index)
                        .or_else(|| workspace.tabs.last())
                        .map(|t| t.id.clone());
                    workspace.active_tab = next;
                }
                break;
            }
        }
        drop(persist);
        save_persist(&state)?;
    }
    sync_page(app)?;
    emit_state(app);
    Ok(snapshot(app))
}

// ----------------------------------------------------------------- commands

#[tauri::command]
fn get_state(app: AppHandle, webview: tauri::Webview) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    Ok(snapshot(&app))
}

#[tauri::command]
fn set_layout(
    app: AppHandle,
    webview: tauri::Webview,
    sidebar_open: bool,
    viewport_w: f64,
    viewport_h: f64,
) -> Result<(), String> {
    ensure_shell(&webview)?;
    {
        let state = app.state::<AppState>();
        *state.layout.lock().unwrap() = Layout {
            sidebar_open,
            viewport_w,
            viewport_h,
        };
        let mut persist = state.persist.lock().unwrap();
        if persist.sidebar_open != sidebar_open {
            persist.sidebar_open = sidebar_open;
            drop(persist);
            let _ = save_persist(&state);
        }
    }
    sync_page(&app)
}

#[tauri::command]
fn new_tab(app: AppHandle, webview: tauri::Webview) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    create_tab(&app, None)
}

#[tauri::command]
fn open_url_tab(
    app: AppHandle,
    webview: tauri::Webview,
    url: String,
    title: String,
) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    let target = nav::normalize_address(&url).ok_or_else(|| "Alamat kosong.".to_string())?;
    // Reuse an existing tab for the same URL in this workspace
    // instead of piling up duplicates (favorites/history clicks).
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        let active = persist.active_workspace.clone();
        if let Some(workspace) = persist.workspaces.iter_mut().find(|w| w.id == active) {
            if let Some(existing) = workspace.tabs.iter().find(|t| t.url == target) {
                workspace.active_tab = Some(existing.id.clone());
                drop(persist);
                save_persist(&state)?;
                sync_page(&app)?;
                emit_state(&app);
                return Ok(snapshot(&app));
            }
        }
    }
    let mut tab = make_tab(&target, if title.trim().is_empty() { "Memuat…" } else { title.trim() });
    tab.title = tab.title.chars().take(120).collect();
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        let active = persist.active_workspace.clone();
        if let Some(workspace) = persist.workspaces.iter_mut().find(|w| w.id == active) {
            workspace.active_tab = Some(tab.id.clone());
            workspace.tabs.push(tab);
        }
        drop(persist);
        save_persist(&state)?;
    }
    sync_page(&app)?;
    emit_state(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
fn switch_tab(app: AppHandle, webview: tauri::Webview, id: String) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        // Assign active_workspace after the loop: writing through
        // the MutexGuard inside the &mut iteration is E0502.
        let mut found_workspace = None;
        for workspace in &mut persist.workspaces {
            if workspace.tabs.iter().any(|t| t.id == id) {
                workspace.active_tab = Some(id.clone());
                found_workspace = Some(workspace.id.clone());
                break;
            }
        }
        let Some(found_workspace) = found_workspace else {
            return Err("Tab itu sudah tidak ada.".to_string());
        };
        persist.active_workspace = found_workspace;
        drop(persist);
        save_persist(&state)?;
    }
    sync_page(&app)?;
    emit_state(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
fn close_tab(app: AppHandle, webview: tauri::Webview, id: String) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    close_tab_inner(&app, &id)
}

#[tauri::command]
fn switch_workspace(
    app: AppHandle,
    webview: tauri::Webview,
    id: String,
) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        if !persist.workspaces.iter().any(|w| w.id == id) {
            return Err("Ruang kerja itu tidak ada.".to_string());
        }
        persist.active_workspace = id;
        drop(persist);
        save_persist(&state)?;
    }
    sync_page(&app)?;
    emit_state(&app);
    Ok(snapshot(&app))
}

/// Address field submit: navigate the active tab (or fill the home
/// tab). The live page navigates in place when it is the same tab,
/// so back/forward survives address-bar navigation.
#[tauri::command]
fn navigate(app: AppHandle, webview: tauri::Webview, input: String) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    let target = nav::normalize_address(&input).ok_or_else(|| "Alamat kosong.".to_string())?;
    let tab = active_tab(&app);
    match tab {
        Some(tab) => {
            let live_same = {
                let state = app.state::<AppState>();
                let same = state.live_tab.lock().unwrap().as_deref() == Some(tab.id.as_str());
                same
            };
            {
                let state = app.state::<AppState>();
                let mut persist = state.persist.lock().unwrap();
                for workspace in &mut persist.workspaces {
                    if let Some(existing) = workspace.tabs.iter_mut().find(|t| t.id == tab.id) {
                        existing.url = target.clone();
                        break;
                    }
                }
                drop(persist);
                save_persist(&state)?;
            }
            if live_same {
                if let Some(page) = app.get_webview(PAGE_LABEL) {
                    if let Ok(url) = Url::parse(&target) {
                        let _ = page.navigate(url);
                    }
                }
            } else {
                sync_page(&app)?;
            }
        }
        None => {
            return create_tab(&app, Some(target));
        }
    }
    emit_state(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
fn go_back(app: AppHandle, webview: tauri::Webview) -> Result<(), String> {
    ensure_shell(&webview)?;
    if let Some(page) = app.get_webview(PAGE_LABEL) {
        let _ = page.eval("history.back()");
    }
    Ok(())
}

#[tauri::command]
fn go_forward(app: AppHandle, webview: tauri::Webview) -> Result<(), String> {
    ensure_shell(&webview)?;
    if let Some(page) = app.get_webview(PAGE_LABEL) {
        let _ = page.eval("history.forward()");
    }
    Ok(())
}

#[tauri::command]
fn reload_page(app: AppHandle, webview: tauri::Webview) -> Result<(), String> {
    ensure_shell(&webview)?;
    if let Some(page) = app.get_webview(PAGE_LABEL) {
        page.reload()
            .map_err(|e| format!("Tidak bisa memuat ulang: {e}"))?;
    }
    Ok(())
}

/// Pin/unpin the active page as a favorite (sidebar grid).
#[tauri::command]
fn toggle_favorite(app: AppHandle, webview: tauri::Webview) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    let tab = active_tab(&app).ok_or_else(|| "Belum ada halaman aktif.".to_string())?;
    if tab.url.is_empty() {
        return Err("Halaman kosong belum bisa dipin.".to_string());
    }
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        if let Some(index) = persist.favorites.iter().position(|f| f.url == tab.url) {
            persist.favorites.remove(index);
        } else {
            persist.favorites.push(Favorite {
                title: if tab.title.trim().is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                },
                url: tab.url.clone(),
            });
        }
        drop(persist);
        save_persist(&state)?;
    }
    emit_state(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
fn remove_favorite(
    app: AppHandle,
    webview: tauri::Webview,
    url: String,
) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        persist.favorites.retain(|f| f.url != url);
        drop(persist);
        save_persist(&state)?;
    }
    emit_state(&app);
    Ok(snapshot(&app))
}

#[tauri::command]
fn clear_history(app: AppHandle, webview: tauri::Webview) -> Result<StateView, String> {
    ensure_shell(&webview)?;
    {
        let state = app.state::<AppState>();
        let mut persist = state.persist.lock().unwrap();
        persist.history.clear();
        drop(persist);
        save_persist(&state)?;
    }
    emit_state(&app);
    Ok(snapshot(&app))
}

// -------------------------------------------------------------------- setup

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let persist = load_persist(&data_dir);
            let sidebar_open = persist.sidebar_open;
            app.manage(AppState {
                data_dir,
                persist: Mutex::new(persist),
                layout: Mutex::new(Layout {
                    sidebar_open,
                    viewport_w: 1400.0,
                    viewport_h: 900.0,
                }),
                live_tab: Mutex::new(None),
                pending_download_name: Mutex::new(None),
            });

            let mut window_builder = WindowBuilder::new(app, "main")
                .title("Z Browser 2")
                .inner_size(1400.0, 900.0)
                .min_inner_size(820.0, 560.0);
            // Arc look: traffic lights float on the gradient sidebar
            // instead of a separate grey titlebar strip above it.
            #[cfg(target_os = "macos")]
            {
                window_builder = window_builder
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true);
            }
            let window = window_builder.build()?;

            let shell = WebviewBuilder::new("shell", WebviewUrl::App("index.html".into()))
                .disable_drag_drop_handler();
            window.add_child(
                shell,
                LogicalPosition::new(0.0, 0.0),
                LogicalSize::new(1400.0, 900.0),
            )?;
            fit_shell(app.handle(), &window);
            {
                let app_handle = app.handle().clone();
                let window_clone = window.clone();
                window.on_window_event(move |event| {
                    if matches!(
                        event,
                        tauri::WindowEvent::Resized(_)
                            | tauri::WindowEvent::ScaleFactorChanged { .. }
                    ) {
                        fit_shell(&app_handle, &window_clone);
                        let _ = sync_page(&app_handle);
                    }
                });
            }
            // Only the active tab wakes up; every other tab sleeps.
            let _ = sync_page(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_layout,
            new_tab,
            open_url_tab,
            switch_tab,
            close_tab,
            switch_workspace,
            navigate,
            go_back,
            go_forward,
            reload_page,
            toggle_favorite,
            remove_favorite,
            clear_history,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Z Browser")
        .run(|_app, _event| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_follow_sidebar_and_margin() {
        // Sidebar open, overlay titlebar (offset 0): card floats
        // right of the 300px sidebar with a 10px margin all round.
        let b = compute_bounds(1400.0, 900.0, true, 0.0);
        assert_eq!((b.x, b.y, b.width, b.height), (310.0, 10.0, 1080.0, 880.0));
        assert_eq!(b.y + b.height, 890.0);
        // Sidebar hidden: card takes (almost) the whole window.
        let b = compute_bounds(1400.0, 900.0, false, 0.0);
        assert_eq!((b.x, b.width), (10.0, 1380.0));
        // Narrow window: sidebar shrinks (min(300px, 40vw) in CSS).
        let b = compute_bounds(700.0, 540.0, true, 0.0);
        assert_eq!(b.x, 290.0);
        assert_eq!(b.x + b.width, 690.0);
    }

    #[test]
    fn download_names_are_safe() {
        assert_eq!(sanitize_download_name("gambar.png"), "gambar.png");
        assert_eq!(sanitize_download_name("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_download_name(""), "unduhan");
    }

    #[test]
    fn default_workspaces_match_preview() {
        let persist = Persist::default();
        let names: Vec<&str> = persist.workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["Kerja", "Z Project", "Pribadi"]);
        assert_eq!(persist.favorites.len(), 4);
    }
}
