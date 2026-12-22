//! Raccourcis valables dans toutes les applications, Caviar ouvert ou en arrière-plan :
//! - Ctrl+Alt+A : anonymise sur place le champ où l'on écrit (message tapé ou collé) ;
//! - Ctrl+Alt+R : restaure le texte sélectionné et le met dans le presse-papiers.
//!
//! Dans une discussion de l'application Claude, Entrée, Ctrl+V et le clic sur « Envoyer » sont
//! aussi retenus, le temps d'anonymiser : voir `discussion`. En cas d'échec, rien n'est envoyé.
//!
//! Mêmes correspondances que la passerelle et les hooks : mêmes remplaçants partout.
use crate::lang::tr;
use crate::discussion::{self, Field, Place, Reader, Target};
use crate::proxy::Proxy;
use crate::{clipboard, gateway};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

const ANONYMIZE: i32 = 1;
const RESTORE: i32 = 2;
/// Touches retenues quand l'application Claude est au premier plan.
const ENTER: i32 = 3;
const CTRL_ENTER: i32 = 4;
const PASTE: i32 = 5;
const HELD: [(i32, u32, u16); 3] = [(ENTER, 0, km::VK_RETURN), (CTRL_ENTER, km::MOD_CONTROL, km::VK_RETURN), (PASTE, km::MOD_CONTROL, b'V' as u16)];
static HOLDING: AtomicBool = AtomicBool::new(false);

/// Démarre l'écoute des raccourcis dans un fil à part. `report` : (erreur ?, message).
pub fn start(report: impl Fn(bool, String) + Send + 'static) {
    start_for(discussion::CLAUDE, report)
}

pub fn start_for(target: Target, report: impl Fn(bool, String) + Send + 'static) {
    std::thread::spawn(move || {
        let mods = km::MOD_CONTROL | km::MOD_ALT | km::MOD_NOREPEAT;
        for (id, key, name) in [(ANONYMIZE, b'A', "Ctrl+Alt+A"), (RESTORE, b'R', "Ctrl+Alt+R")] {
            if unsafe { km::RegisterHotKey(std::ptr::null_mut(), id, mods, key as u32) } == 0 {
                report(true, crate::trf!("raccourci {key} déjà pris par une autre application", key = name));
            }
        }
        let mut watch = match Reader::new() {
            Ok(reader) => Some(Watch { target, reader, clicks: false }),
            Err(e) => {
                report(true, crate::trf!("discussions de Claude non protégées : {e}", e = e));
                None
            }
        };
        // Changement d'application : signalé aussitôt ; le reste (page, bouton) se relit.
        unsafe {
            let (event, outside) = (wm::EVENT_SYSTEM_FOREGROUND, wm::WINEVENT_OUTOFCONTEXT);
            SetWinEventHook(event, event, std::ptr::null_mut(), Some(on_foreground), 0, 0, outside);
            wm::SetTimer(std::ptr::null_mut(), 0, 300, None);
        }
        let mut msg: wm::MSG = unsafe { std::mem::zeroed() };
        while unsafe { wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
            let done = match (msg.message, msg.wParam as i32) {
                (wm::WM_HOTKEY, ANONYMIZE) => anonymize_field(),
                (wm::WM_HOTKEY, RESTORE) => restore_selection(),
                (wm::WM_HOTKEY, id) => match &watch {
                    Some(w) => w.held(id),
                    None => continue,
                },
                (discussion::WM_CLICKED, _) => match &watch {
                    Some(w) => w.clicked(),
                    None => continue,
                },
                (wm::WM_TIMER, _) => {
                    if let Some(w) = &mut watch {
                        w.refresh();
                    }
                    continue;
                }
                _ => {
                    unsafe { wm::DispatchMessageW(&msg) };
                    continue;
                }
            };
            match done {
                Ok(m) if m.is_empty() => {}
                Ok(m) => report(false, m),
                Err(e) => {
                    unsafe { windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(wm::MB_ICONWARNING) };
                    report(true, e);
                }
            }
        }
    });
}

unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    wm::PostThreadMessageW(windows_sys::Win32::System::Threading::GetCurrentThreadId(), wm::WM_TIMER, 0, 0);
}

/// Retient ou rend les touches d'envoi et de collage (fil des raccourcis seulement).
fn hold(on: bool) {
    if HOLDING.swap(on, SeqCst) == on {
        return;
    }
    for (id, mods, vk) in HELD {
        unsafe {
            if on {
                km::RegisterHotKey(std::ptr::null_mut(), id, mods | km::MOD_NOREPEAT, vk as u32);
            } else {
                km::UnregisterHotKey(std::ptr::null_mut(), id);
            }
        }
    }
}

/// Envoie des touches à l'application, sans les retenir au passage.
fn send_keys(inputs: &[km::INPUT]) {
    let holding = HOLDING.load(SeqCst);
    hold(false);
    unsafe { km::SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<km::INPUT>() as i32) };
    std::thread::sleep(Duration::from_millis(30));
    hold(holding);
}

fn press(vk: u16) {
    send_keys(&[key(vk, false), key(vk, true)]);
}

/// Refait la touche retenue. Ctrl encore tenu : ne pas le relâcher à la place de l'utilisateur.
fn replay(id: i32) {
    match HELD.iter().find(|h| h.0 == id) {
        Some((_, mods, vk)) if *mods != 0 && !is_down(km::VK_CONTROL) => ctrl(*vk),
        Some((_, _, vk)) => press(*vk),
        None => {}
    }
}

/// Discussions à protéger : passerelle en service, anonymisation et option allumées.
fn protection() -> Option<Arc<Proxy>> {
    gateway::active().filter(|p| {
        let c = p.config();
        c.anonymize && c.discussions
    })
}

struct Watch {
    target: Target,
    reader: Reader,
    clicks: bool,
}

impl Watch {
    /// Suit l'application au premier plan et la place du bouton « Envoyer ».
    fn refresh(&mut self) {
        let on = protection().is_some();
        // Aucune fenêtre devant : passage de l'une à l'autre, les touches restent retenues.
        if on && unsafe { wm::GetForegroundWindow() }.is_null() {
            return;
        }
        let front = self.target.foreground().filter(|_| on);
        hold(front.is_some());
        if !on {
            discussion::forget_button();
        }
        // Claude en arrière-plan : le bouton reste cliquable, sa dernière place est gardée.
        let Some(hwnd) = front else { return };
        match self.reader.place(&self.target) {
            Place::Message(field) => {
                if !self.clicks {
                    self.clicks = true;
                    discussion::watch_clicks(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
                }
                self.reader.track_button(hwnd, &field);
            }
            Place::Elsewhere => discussion::forget_button(),
            Place::OtherField | Place::Unknown => {}
        }
    }

    /// Où l'on écrit ; la page met parfois un instant à devenir lisible.
    fn place(&self) -> Place {
        let until = Instant::now() + Duration::from_millis(1500);
        loop {
            match self.reader.place(&self.target) {
                Place::Unknown if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
                place => return place,
            }
        }
    }

    fn held(&self, id: i32) -> Result<String, String> {
        let (Some(proxy), Some(hwnd)) = (protection(), self.target.foreground()) else {
            replay(id);
            return Ok(String::new());
        };
        match self.place() {
            Place::Message(_) | Place::OtherField if id == PASTE => paste_anonymized(&proxy, hwnd),
            Place::Message(field) => {
                let changed = anonymize_message(&proxy, hwnd, &field)?;
                if id == CTRL_ENTER { ctrl(km::VK_RETURN) } else { press(km::VK_RETURN) }
                Ok(sent(changed))
            }
            Place::OtherField | Place::Elsewhere => {
                replay(id);
                Ok(String::new())
            }
            Place::Unknown => Err(tr("Claude : champ de saisie illisible, touche ignorée par prudence").into()),
        }
    }

    /// Clic sur « Envoyer » retenu : anonymise puis actionne le bouton.
    fn clicked(&self) -> Result<String, String> {
        let hwnd = discussion::clicked_window();
        if self.target.foreground() != Some(hwnd) {
            unsafe { wm::SetForegroundWindow(hwnd) };
            std::thread::sleep(Duration::from_millis(150));
        }
        let Place::Message(field) = self.place() else {
            return Err(tr("Claude : message pas envoyé ; cliquer dans le champ, puis recommencer").into());
        };
        let changed = match protection() {
            Some(proxy) => anonymize_message(&proxy, hwnd, &field)?,
            None => false,
        };
        // Le bouton peut être redessiné après le collage.
        let until = Instant::now() + Duration::from_millis(1000);
        while !self.reader.press_send(&field) {
            if Instant::now() > until {
                return Err(tr("Claude : bouton d'envoi introuvable, message pas envoyé").into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(sent(changed))
    }
}

fn sent(changed: bool) -> String {
    if changed { tr("Discussion Claude : message anonymisé puis envoyé").to_owned() } else { String::new() }
}

/// Version anonymisée d'un texte. Déjà anonymisé en partie : restauré d'abord, pour garder
/// les mêmes remplaçants.
fn protected(proxy: &Proxy, text: &str, label: &str) -> Result<(String, Vec<crate::proxy::journal::Part>), String> {
    let mut value = Value::String(proxy.restore_text(text));
    let parts = proxy.protect(&mut value, label)?;
    Ok((value.as_str().unwrap_or_default().to_owned(), parts))
}

/// Anonymise le message avant son envoi ; vrai s'il a changé. Une erreur interdit l'envoi.
///
/// Le contenu est lu en le copiant : c'est celui qui partira. L'accessibilité peut avoir un
/// temps de retard sur la frappe ; elle ne sert qu'à confirmer un champ vide.
fn anonymize_message(proxy: &Proxy, hwnd: HWND, field: &Field) -> Result<bool, String> {
    let not_sent = |e: String| crate::trf!("Discussion Claude, message pas envoyé : {e}", e = e);
    wait_for_release();
    in_front(hwnd).map_err(not_sent)?;
    let saved = clipboard::paste();
    let done = anonymize_and_check(proxy, hwnd, field);
    // Le presse-papiers d'avant revient, sauf s'il ne contenait pas de texte.
    if let Some(s) = saved {
        clipboard::copy(&s);
    }
    done.and_then(|changed| in_front(hwnd).map(|_| changed)).map_err(not_sent)
}

fn anonymize_and_check(proxy: &Proxy, hwnd: HWND, field: &Field) -> Result<bool, String> {
    let source = tr("Discussion Claude");
    let Some(text) = message_text(field)? else { return Ok(false) };
    let (after, parts) = protected(proxy, &text, source)?;
    proxy.note(source, true, parts);
    in_front(hwnd)?;
    if after == text {
        press(km::VK_RIGHT); // quitte la sélection
        return Ok(false);
    }
    paste_over(proxy, &after)?;
    // Relu avant l'envoi : si le collage n'a pas pris, le texte d'origine partirait. Un long
    // texte collé peut être devenu une pièce jointe : le champ est alors vide.
    in_front(hwnd)?;
    if let Some(now) = message_text(field)? {
        if now == text || protected(proxy, &now, source)?.0 != now {
            return Err(tr("le texte anonymisé n'a pas remplacé l'original").into());
        }
        press(km::VK_RIGHT);
    }
    Ok(true)
}

/// Texte du champ, laissé sélectionné ; `None` s'il est vide (pièce jointe seule).
fn message_text(field: &Field) -> Result<Option<String>, String> {
    for _ in 0..2 {
        if let Some(text) = copy_selection(true) {
            return Ok(Some(text));
        }
    }
    match field.text() {
        Some(t) if t.trim().is_empty() => Ok(None),
        _ => Err(tr("champ illisible").into()),
    }
}

/// Colle `text` à la place de la sélection.
fn paste_over(proxy: &Proxy, text: &str) -> Result<(), String> {
    proxy.issue(text);
    clipboard::copy(text).ok_or_else(|| tr("presse-papiers occupé").to_owned())?;
    ctrl(b'V' as u16);
    std::thread::sleep(Duration::from_millis(250));
    Ok(())
}

/// Colle la version anonymisée du presse-papiers. Un long texte collé devient une pièce
/// jointe : il ne serait plus dans le champ au moment de l'envoi.
fn paste_anonymized(proxy: &Proxy, hwnd: HWND) -> Result<String, String> {
    let Some(text) = clipboard::paste() else {
        replay(PASTE); // image ou fichier
        return Ok(String::new());
    };
    let source = tr("Collage dans Claude");
    let (after, parts) = protected(proxy, &text, source).map_err(|e| crate::trf!("Collage dans Claude refusé : {e}", e = e))?;
    in_front(hwnd)?;
    if after == text {
        replay(PASTE);
        return Ok(String::new());
    }
    proxy.note(source, true, parts);
    proxy.issue(&after);
    clipboard::copy(&after).ok_or_else(|| tr("presse-papiers occupé").to_owned())?;
    replay(PASTE);
    std::thread::sleep(Duration::from_millis(250));
    clipboard::copy(&text);
    Ok(tr("Discussion Claude : collage anonymisé").to_owned())
}

/// L'analyse peut durer : ne rien taper dans une autre fenêtre.
fn in_front(hwnd: HWND) -> Result<(), String> {
    match unsafe { wm::GetForegroundWindow() } == hwnd {
        true => Ok(()),
        false => Err(tr("fenêtre changée pendant l'anonymisation").into()),
    }
}

fn key(vk: u16, up: bool) -> km::INPUT {
    km::INPUT {
        r#type: km::INPUT_KEYBOARD,
        Anonymous: km::INPUT_0 {
            ki: km::KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { km::KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 },
        },
    }
}

fn is_down(vk: u16) -> bool {
    unsafe { km::GetAsyncKeyState(vk as i32) as u16 & 0x8000 != 0 }
}

/// Ctrl+<touche> dans l'application au premier plan.
fn ctrl(vk: u16) {
    send_keys(&[key(km::VK_CONTROL, false), key(vk, false), key(vk, true), key(km::VK_CONTROL, true)]);
}

/// Attend que Ctrl, Alt et Maj du raccourci soient relâchés : sinon Ctrl+C deviendrait
/// Ctrl+Alt+C dans l'application.
fn wait_for_release() {
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until && [km::VK_CONTROL, km::VK_MENU, km::VK_SHIFT].iter().any(|k| is_down(*k)) {
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Copie la sélection de l'application au premier plan ; `None` si rien n'est venu.
fn copy_selection(select_all: bool) -> Option<String> {
    let before = unsafe { GetClipboardSequenceNumber() };
    if select_all {
        ctrl(b'A' as u16);
        std::thread::sleep(Duration::from_millis(40));
    }
    ctrl(b'C' as u16);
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
    Ok(match replace_field(&proxy, "Ctrl+Alt+A")? {
        true => tr("Champ anonymisé"),
        false => tr("Rien à anonymiser dans ce champ"),
    }
    .to_owned())
}

/// Remplace le contenu du champ par sa version anonymisée ; faux s'il n'y avait rien à changer.
fn replace_field(proxy: &Proxy, source: &str) -> Result<bool, String> {
    wait_for_release();
    let window = unsafe { wm::GetForegroundWindow() };
    let saved = clipboard::paste();
    let result = copy_selection(true).ok_or_else(|| tr("rien à anonymiser dans ce champ").to_owned()).and_then(|text| {
        let (anonymized, parts) = protected(proxy, &text, source)?;
        proxy.note(source, true, parts);
        if anonymized == text {
            return Ok(false);
        }
        in_front(window)?;
        paste_over(proxy, &anonymized).map(|_| true)
    });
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
