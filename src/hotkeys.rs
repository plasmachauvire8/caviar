//! Raccourcis valables dans toutes les applications, Caviar ouvert ou en arrière-plan :
//! - Ctrl+Alt+A : anonymise sur place le champ où l'on écrit (message tapé ou collé) ;
//! - Ctrl+Alt+R : restaure le texte sélectionné et le met dans le presse-papiers.
//!
//! Mêmes correspondances que la passerelle et les hooks : mêmes remplaçants partout.
use crate::lang::tr;
use crate::{clipboard, gateway};
use serde_json::Value;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

const ANONYMIZE: i32 = 1;
const RESTORE: i32 = 2;

/// Démarre l'écoute des raccourcis dans un fil à part. `report` : (erreur ?, message).
pub fn start(report: impl Fn(bool, String) + Send + 'static) {
    std::thread::spawn(move || {
        let mods = km::MOD_CONTROL | km::MOD_ALT | km::MOD_NOREPEAT;
        for (id, key, name) in [(ANONYMIZE, b'A', "Ctrl+Alt+A"), (RESTORE, b'R', "Ctrl+Alt+R")] {
            if unsafe { km::RegisterHotKey(std::ptr::null_mut(), id, mods, key as u32) } == 0 {
                report(true, crate::trf!("raccourci {key} déjà pris par une autre application", key = name));
            }
        }
        let mut msg: wm::MSG = unsafe { std::mem::zeroed() };
        while unsafe { wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            if msg.message != wm::WM_HOTKEY {
                continue;
            }
            let done = match msg.wParam as i32 {
                ANONYMIZE => anonymize_field(),
                RESTORE => restore_selection(),
                _ => continue,
            };
            match done {
                Ok(m) => report(false, m),
                Err(e) => {
                    unsafe { windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(wm::MB_ICONWARNING) };
                    report(true, e);
                }
            }
        }
    });
}

fn key(vk: u16, up: bool) -> km::INPUT {
    km::INPUT {
        r#type: km::INPUT_KEYBOARD,
        Anonymous: km::INPUT_0 {
            ki: km::KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { km::KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 },
        },
    }
}

/// Ctrl+<lettre> dans l'application au premier plan.
fn ctrl(letter: u8) {
    let inputs = [key(km::VK_CONTROL, false), key(letter as u16, false), key(letter as u16, true), key(km::VK_CONTROL, true)];
    unsafe { km::SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<km::INPUT>() as i32) };
}

/// Attend que Ctrl, Alt et Maj du raccourci soient relâchés : sinon Ctrl+C deviendrait
/// Ctrl+Alt+C dans l'application.
fn wait_for_release() {
    let held = |vk: u16| unsafe { km::GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0;
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until && [km::VK_CONTROL, km::VK_MENU, km::VK_SHIFT].iter().any(|k| held(*k)) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Copie la sélection de l'application au premier plan ; `None` si rien n'est venu.
fn copy_selection(select_all: bool) -> Option<String> {
    let before = unsafe { GetClipboardSequenceNumber() };
    if select_all {
        ctrl(b'A');
        std::thread::sleep(Duration::from_millis(40));
    }
    ctrl(b'C');
    let until = Instant::now() + Duration::from_millis(600);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
        if unsafe { GetClipboardSequenceNumber() } != before {
            std::thread::sleep(Duration::from_millis(20));
            return clipboard::paste();
        }
    }
    None
}

fn anonymize_field() -> Result<String, String> {
    let proxy = gateway::active().ok_or_else(|| tr("passerelle arrêtée : anonymisation impossible").to_owned())?;
    wait_for_release();
    let saved = clipboard::paste();
    let text = copy_selection(true).ok_or_else(|| tr("rien à anonymiser dans ce champ").to_owned())?;
    // Déjà anonymisé en partie : restauré d'abord, pour garder les mêmes remplaçants.
    let mut value = Value::String(proxy.restore_text(&text));
    let done = proxy.protect(&mut value, "Ctrl+Alt+A").map(|parts| {
        proxy.note("Ctrl+Alt+A", true, parts);
        value.as_str().unwrap_or_default().to_owned()
    });
    let result = match done {
        Ok(anonymized) if anonymized == text => Ok(tr("Rien à anonymiser dans ce champ").to_owned()),
        Ok(anonymized) => {
            proxy.issue(&anonymized);
            clipboard::copy(&anonymized).ok_or_else(|| tr("presse-papiers occupé").to_owned())?;
            ctrl(b'V');
            std::thread::sleep(Duration::from_millis(250));
            Ok(tr("Champ anonymisé").to_owned())
        }
        Err(e) => Err(e),
    };
    // Le presse-papiers d'avant revient, sauf s'il ne contenait pas de texte.
    if let Some(s) = saved {
        clipboard::copy(&s);
    }
    result
}

fn restore_selection() -> Result<String, String> {
    let proxy = gateway::active().ok_or_else(|| tr("passerelle arrêtée : restauration impossible").to_owned())?;
    wait_for_release();
    let text = copy_selection(false).ok_or_else(|| tr("aucun texte sélectionné").to_owned())?;
    let mut value = Value::String(text);
    proxy.note("Ctrl+Alt+R", false, proxy.restore(&mut value));
    clipboard::copy(value.as_str().unwrap_or_default()).ok_or_else(|| tr("presse-papiers occupé").to_owned())?;
    Ok(tr("Texte restauré copié").to_owned())
}
