//! Schola Exam Kiosk: a locked-down window for lab PCs that shows the exam page from the
//! school's Schola Exam Centre. The kiosk's own pages (finding the centre, the invigilator's
//! exit box) are local; the exam page comes from the centre and can't call into the app.

mod lockdown;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, State, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_updater::UpdaterExt;

/// Added to the browser id so the centre knows the student is on the kiosk app.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0 ScholaKiosk/0.1";

/// Set once an invigilator typed the exit code: the window may close.
static EXIT_OK: AtomicBool = AtomicBool::new(false);

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Config {
    /// e.g. http://192.168.0.10:8080
    centre_url: Option<String>,
    school: Option<String>,
    /// Salted hash of the exit code (lets an invigilator out even if the centre is down).
    exit_salt: Option<String>,
    exit_hash: Option<String>,
}

struct Kiosk {
    /// The centre the exam window may show (nothing else).
    centre_origin: Mutex<Option<String>>,
    /// Showing the exam (not the local setup page).
    in_exam: AtomicBool,
}

fn config_path(app: &AppHandle) -> Option<PathBuf> {
    app.path().app_config_dir().ok().map(|d| d.join("kiosk.json"))
}

fn origin_of(u: &Url) -> String {
    format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(80))
}

/// Only addresses on the school's own network (the centre is never on the internet).
fn is_private_host(u: &Url) -> bool {
    match u.host() {
        Some(url::Host::Ipv4(ip)) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        Some(url::Host::Domain(d)) => d.ends_with(".local") || d == "localhost" || !d.contains('.'),
        _ => false,
    }
}

#[tauri::command]
fn get_config(app: AppHandle) -> Config {
    config_path(&app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

#[tauri::command]
fn save_config(app: AppHandle, config: Config) -> Result<(), String> {
    let p = config_path(&app).ok_or("No settings folder")?;
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(p, serde_json::to_string_pretty(&config).unwrap_or_default()).map_err(|e| e.to_string())
}

/// This PC's network addresses (to search the school network for the centre).
#[tauri::command]
fn local_ipv4s() -> Vec<String> {
    local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(_, ip)| match ip {
            std::net::IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => Some(v4.to_string()),
            _ => None,
        })
        .collect()
}

/// Show the exam page from the centre in the locked window.
#[tauri::command]
fn open_centre(app: AppHandle, state: State<Kiosk>, url: String) -> Result<(), String> {
    let u = Url::parse(&url).map_err(|_| "That address doesn't look right")?;
    if u.scheme() != "http" || !is_private_host(&u) {
        return Err("Use the Exam Centre's address on the school network, e.g. 192.168.0.10:8080".into());
    }
    *state.centre_origin.lock().unwrap() = Some(origin_of(&u));
    state.in_exam.store(true, Ordering::Relaxed);
    let w = app.get_webview_window("main").ok_or("No window")?;
    w.navigate(u).map_err(|e| e.to_string())
}

/// Leaving is only allowed from the setup page, or after the exit code.
#[tauri::command]
fn quit(app: AppHandle, state: State<Kiosk>) -> Result<(), String> {
    if state.in_exam.load(Ordering::Relaxed) && !EXIT_OK.load(Ordering::Relaxed) {
        return Err("Ask your invigilator.".into());
    }
    EXIT_OK.store(true, Ordering::Relaxed);
    lockdown::set_locked(false);
    app.exit(0);
    Ok(())
}

/// The exit page checked the invigilator's code.
#[tauri::command]
fn exit_unlocked() {
    EXIT_OK.store(true, Ordering::Relaxed);
}

/// Back to the setup page (e.g. to pick another centre). Needs the exit code first.
#[tauri::command]
fn back_to_setup(app: AppHandle, state: State<Kiosk>) -> Result<(), String> {
    if !EXIT_OK.load(Ordering::Relaxed) {
        return Err("Enter the exit code first.".into());
    }
    EXIT_OK.store(false, Ordering::Relaxed);
    state.in_exam.store(false, Ordering::Relaxed);
    *state.centre_origin.lock().unwrap() = None;
    hide_exit(app.clone());
    let w = app.get_webview_window("main").ok_or("No window")?;
    let setup = local_url(&app, "setup.html?search=1")?;
    w.navigate(setup).map_err(|e| e.to_string())
}

/// A newer kiosk on schola.com.ng (signed with Schola's key), or nothing. Offline: an error.
#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater_builder().timeout(Duration::from_secs(6)).build().map_err(|e| e.to_string())?;
    Ok(updater.check().await.map_err(|e| e.to_string())?.map(|u| u.version))
}

/// Download and install the update; the installer then reopens the kiosk.
/// Only from the setup page, never while a student is on the exam.
#[tauri::command]
async fn install_update(app: AppHandle, state: State<'_, Kiosk>) -> Result<(), String> {
    if state.in_exam.load(Ordering::Relaxed) {
        return Err("Updates only install from the start screen.".into());
    }
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("This kiosk is up to date.")?;
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    // The installer replaces this program, so let the window close.
    EXIT_OK.store(true, Ordering::Relaxed);
    lockdown::set_locked(false);
    if let Err(e) = update.install(bytes) {
        EXIT_OK.store(false, Ordering::Relaxed);
        lockdown::set_locked(true);
        return Err(e.to_string());
    }
    app.restart();
}

#[tauri::command]
fn hide_exit(app: AppHandle) {
    EXIT_OK.store(false, Ordering::Relaxed);
    if let Some(w) = app.get_webview_window("exit") {
        let _ = w.hide();
    }
    if let Some(m) = app.get_webview_window("main") {
        let _ = m.set_focus();
    }
}

fn local_url(app: &AppHandle, page: &str) -> Result<Url, String> {
    // The app's own pages: tauri://localhost on most systems, http://tauri.localhost on Windows.
    let base = app.get_webview_window("exit").and_then(|w| w.url().ok()).ok_or("No local page")?;
    base.join(page).map_err(|e| e.to_string())
}

fn show_exit(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("exit") {
        let _ = w.eval("window.kioskReset && window.kioskReset()");
        let _ = w.show();
        let _ = w.set_always_on_top(true);
        let _ = w.set_focus();
    }
}

fn lock_window(w: &WebviewWindow) {
    #[cfg(windows)]
    if let Ok(h) = w.hwnd() {
        lockdown::hide_from_capture(h.0 as isize);
    }
    let _ = w;
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Kiosk { centre_origin: Mutex::new(None), in_exam: AtomicBool::new(false) })
        .invoke_handler(tauri::generate_handler![get_config, save_config, local_ipv4s, open_centre, quit, exit_unlocked, back_to_setup, hide_exit, check_update, install_update])
        .setup(|app| {
            let handle = app.handle().clone();

            // The exam window: full screen, on top, no frame, not in the taskbar.
            let nav = handle.clone();
            let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("setup.html".into()))
                .title("Schola Exam Kiosk")
                .fullscreen(true)
                .decorations(false)
                .always_on_top(true)
                .resizable(false)
                .skip_taskbar(true)
                .closable(false)
                .minimizable(false)
                .user_agent(USER_AGENT)
                // Only the kiosk's own pages and the chosen centre; any other link is refused.
                .on_navigation(move |u| {
                    if u.scheme() == "tauri" || u.host_str() == Some("tauri.localhost") {
                        return true;
                    }
                    let allowed = nav.state::<Kiosk>().centre_origin.lock().unwrap().clone();
                    allowed.is_some_and(|o| o == origin_of(u))
                })
                .build()?;
            lock_window(&main);

            // The invigilator's exit box (hidden until Ctrl+Shift+F12).
            let exit = WebviewWindowBuilder::new(app, "exit", WebviewUrl::App("exit.html".into()))
                .title("Exit")
                .inner_size(460.0, 420.0)
                .center()
                .decorations(false)
                .always_on_top(true)
                .resizable(false)
                .skip_taskbar(true)
                .visible(false)
                .build()?;
            lock_window(&exit);

            let for_hook = handle.clone();
            lockdown::start(move || {
                let app = for_hook.clone();
                let _ = for_hook.run_on_main_thread(move || show_exit(&app));
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Alt+F4 is blocked too; this catches anything else asking the window to close.
            WindowEvent::CloseRequested { api, .. } => {
                if !EXIT_OK.load(Ordering::Relaxed) {
                    api.prevent_close();
                    if window.label() == "exit" {
                        let _ = window.hide();
                    }
                }
            }
            // Something took focus (e.g. Ctrl+Alt+Del): come straight back. The exam page has
            // already recorded it as "left the exam page".
            WindowEvent::Focused(false) if window.label() == "main" => {
                let app = window.app_handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(250));
                    let exit_open = app.get_webview_window("exit").and_then(|w| w.is_visible().ok()).unwrap_or(false);
                    if exit_open || EXIT_OK.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(m) = app.get_webview_window("main") {
                        let _ = m.set_always_on_top(true);
                        let _ = m.set_focus();
                    }
                });
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("error while running the Schola Exam Kiosk");
}
