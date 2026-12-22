//! Arrière-plan : icône dans la zone de notification, fenêtre masquée plutôt que fermée,
//! instance unique et lancement à l'ouverture de session Windows.
use crate::lang::tr;
use crate::trf;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// Titre de la fenêtre principale, aussi utilisé pour la retrouver.
pub const TITLE: &str = "Caviar";
/// Argument de lancement à l'ouverture de session : directement en arrière-plan.
pub const BACKGROUND_ARG: &str = "--background";

/// « Quitter » choisi dans le menu : la fermeture qui suit n'est pas annulée.
pub static QUIT: AtomicBool = AtomicBool::new(false);

pub struct Tray {
    _icon: TrayIcon,
}

/// Crée l'icône ; ses évènements arrivent sur le fil de la fenêtre.
pub fn create(ctx: &egui::Context) -> Result<Tray, String> {
    let open = MenuItem::new(tr("Ouvrir Caviar"), true, None);
    let quit = MenuItem::new(tr("Quitter"), true, None);
    let menu = Menu::new();
    menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit]).map_err(|e| e.to_string())?;
    let png = eframe::icon_data::from_png_bytes(include_bytes!("../assets/caviar.png")).map_err(|e| e.to_string())?;
    let icon = tray_icon::Icon::from_rgba(png.rgba, png.width, png.height).map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_tooltip(TITLE)
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| trf!("icône de notification impossible : {e}", e = e))?;
    let (open_id, quit_id, c) = (open.id().clone(), quit.id().clone(), ctx.clone());
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == quit_id {
            QUIT.store(true, Ordering::SeqCst);
            // Fenêtre montrée puis fermée : Caviar enregistre et s'arrête comme d'habitude.
            if let Some(h) = own_window() {
                show(h);
                unsafe { wm::PostMessageW(h, wm::WM_CLOSE, 0, 0) };
            }
        } else if e.id == open_id {
            show_own();
        }
        c.request_repaint();
    }));
    let c = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        let open = match e {
            TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => true,
            TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => true,
            _ => false,
        };
        if open {
            show_own();
            c.request_repaint();
        }
    }));
    Ok(Tray { _icon: tray })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn title_of(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { wm::GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { wm::GetWindowThreadProcessId(h, &mut pid) };
    pid
}

/// Nom du programme d'un processus, en minuscules.
fn exe_of(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(p);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]).rsplit('\\').next().unwrap_or("").to_lowercase())
    }
}

/// Fenêtres de premier niveau titrées « Caviar », avec leur processus.
fn caviar_windows() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> i32 {
        let out = unsafe { &mut *(out as *mut Vec<(HWND, u32)>) };
        if title_of(h) == TITLE {
            out.push((h, pid_of(h)));
        }
        1
    }
    let mut out: Vec<(HWND, u32)> = vec![];
    unsafe { wm::EnumWindows(Some(each), &mut out as *mut _ as LPARAM) };
    out
}

fn own_window() -> Option<HWND> {
    let me = std::process::id();
    caviar_windows().into_iter().find(|(_, pid)| *pid == me).map(|(h, _)| h)
}

fn show(h: HWND) {
    unsafe {
        wm::ShowWindow(h, if wm::IsIconic(h) != 0 { wm::SW_RESTORE } else { wm::SW_SHOW });
        wm::SetForegroundWindow(h);
    }
}

pub fn show_own() {
    if let Some(h) = own_window() {
        show(h);
    }
}

pub fn hide_own() {
    if let Some(h) = own_window() {
        unsafe { wm::ShowWindow(h, wm::SW_HIDE) };
    }
}

/// Un autre Caviar tourne déjà (même programme) : montre sa fenêtre et rend vrai.
pub fn activate_other_instance() -> bool {
    let (me, exe) = (std::process::id(), std::env::current_exe().ok().and_then(|e| Some(e.file_name()?.to_string_lossy().to_lowercase())));
    let other = caviar_windows().into_iter().find(|(_, pid)| *pid != me && exe.is_some() && exe_of(*pid) == exe);
    match other {
        Some((h, _)) => {
            show(h);
            true
        }
        None => false,
    }
}

/// Instance unique, pour ce compte : vrai si une autre tenait déjà le verrou.
pub fn already_running() -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    // Gardé ouvert jusqu'à la fin du processus.
    let name = wide("Local\\Caviar-instance-unique");
    unsafe {
        let m = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        !m.is_null() && GetLastError() == ERROR_ALREADY_EXISTS
    }
}

// ------------------------------------------------------------------ démarrage de Windows

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_NAME: &str = "Caviar";

fn startup_command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {BACKGROUND_ARG}", exe.display()))
}

/// Vrai si Windows lance ce programme-ci à l'ouverture de session.
pub fn starts_with_windows() -> bool {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let (key, name) = (wide(RUN), wide(RUN_NAME));
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size)
    } == 0;
    let value = String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]);
    ok && startup_command().is_some_and(|c| c.eq_ignore_ascii_case(&value))
}

pub fn set_starts_with_windows(on: bool) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    let (key, name) = (wide(RUN), wide(RUN_NAME));
    let status = if on {
        let cmd = wide(&startup_command().ok_or_else(|| tr("chemin du programme inconnu").to_owned())?);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, cmd.as_ptr().cast(), (cmd.len() * 2) as u32) }
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            2 => 0, // déjà absent
            s => s,
        }
    };
    match status {
        0 => Ok(()),
        s => Err(trf!("démarrage avec Windows : modification refusée (code {s})", s = s)),
    }
}
