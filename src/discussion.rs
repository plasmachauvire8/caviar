//! Discussions de l'application de bureau Claude. Elles vont droit à claude.ai, sans hook ni
//! passerelle possible : Caviar agit sur le champ de saisie, avant l'envoi. Ce module dit où
//! l'on écrit (accessibilité de Windows, UI Automation) ; `hotkeys` retient l'envoi.
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;
use windows::core::Interface;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::UI::Accessibility as uia;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// Application surveillée : son programme, et les adresses de ses pages de discussion.
#[derive(Clone, Copy)]
pub struct Target {
    pub exe: &'static str,
    pub is_discussion: fn(&str) -> bool,
}

pub const CLAUDE: Target = Target { exe: "claude.exe", is_discussion: is_claude_discussion };

/// Tout claude.ai sauf l'onglet Code (« /epitaxy »), que protègent les hooks par projet.
fn is_claude_discussion(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://claude.ai") else { return false };
    let mut parts = rest.split(['/', '?', '#']);
    parts.next() == Some("") && !matches!(parts.next(), Some("epitaxy" | "code"))
}

/// Où va la frappe.
pub enum Place {
    /// Champ de message d'une discussion.
    Message(Field),
    /// Autre champ de saisie d'une discussion (recherche, message modifié…).
    OtherField,
    Elsewhere,
    /// Page pas encore lisible.
    Unknown,
}

pub struct Field(uia::IUIAutomationElement);

impl Target {
    /// Fenêtre au premier plan, si c'est celle de l'application.
    pub fn foreground(&self) -> Option<HWND> {
        unsafe {
            let hwnd = wm::GetForegroundWindow();
            let mut class = [0u16; 64];
            let n = wm::GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            // Les boîtes de dialogue de Windows (ouvrir un fichier…) ne sont pas concernées.
            if hwnd.is_null() || String::from_utf16_lossy(&class[..n.max(0) as usize]) != "Chrome_WidgetWin_1" {
                return None;
            }
            let mut pid = 0;
            wm::GetWindowThreadProcessId(hwnd, &mut pid);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return None;
            }
            let (mut path, mut len) = ([0u16; 1024], 1024u32);
            let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) != 0;
            CloseHandle(process);
            let path = String::from_utf16_lossy(&path[..if ok { len as usize } else { 0 }]).to_lowercase();
            (path.rsplit('\\').next() == Some(self.exe)).then_some(hwnd)
        }
    }
}

/// Accès à UI Automation, pour un seul fil.
pub struct Reader {
    automation: uia::IUIAutomation,
    walker: uia::IUIAutomationTreeWalker,
}

impl Reader {
    pub fn new() -> windows::core::Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let automation: uia::IUIAutomation = CoCreateInstance(&uia::CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            let walker = automation.RawViewWalker()?;
            Ok(Self { automation, walker })
        }
    }

    pub fn place(&self, target: &Target) -> Place {
        self.try_place(target).unwrap_or(Place::Unknown)
    }

    fn try_place(&self, target: &Target) -> windows::core::Result<Place> {
        unsafe {
            let focused = self.automation.GetFocusedElement()?;
            let mut e = focused.clone();
            // Remonte jusqu'à la page, dont la valeur est l'adresse.
            for _ in 0..80 {
                if e.CurrentControlType()? == uia::UIA_DocumentControlTypeId && e.CurrentAutomationId()? == "RootWebArea" {
                    let page: uia::IUIAutomationValuePattern = e.GetCurrentPatternAs(uia::UIA_ValuePatternId)?;
                    let url = page.CurrentValue()?.to_string();
                    if url.is_empty() {
                        return Ok(Place::Unknown);
                    }
                    if !(target.is_discussion)(&url) {
                        return Ok(Place::Elsewhere);
                    }
                    return Ok(if focused.CurrentClassName()?.to_string().contains("ProseMirror") {
                        Place::Message(Field(focused))
                    } else if focused.CurrentControlType()? == uia::UIA_EditControlTypeId {
                        Place::OtherField
                    } else {
                        Place::Elsewhere
                    });
                }
                e = self.walker.GetParentElement(&e)?;
            }
            Ok(Place::Unknown)
        }
    }

    /// Bouton « Envoyer » voisin du champ ; absent quand le champ est vide.
    fn send_button(&self, field: &Field) -> windows::core::Result<Option<uia::IUIAutomationElement>> {
        unsafe {
            let buttons = self.automation.CreatePropertyCondition(uia::UIA_ControlTypePropertyId, &uia::UIA_ButtonControlTypeId.0.into())?;
            let mut e = field.0.clone();
            for _ in 0..7 {
                e = self.walker.GetParentElement(&e)?;
                let found = e.FindAll(uia::TreeScope_Descendants, &buttons)?;
                for i in 0..found.Length()? {
                    let b = found.GetElement(i)?;
                    if is_send(&b.CurrentName()?.to_string()) {
                        return Ok(Some(b));
                    }
                }
            }
            Ok(None)
        }
    }

    /// Met à jour la zone où un clic est retenu.
    pub fn track_button(&self, hwnd: HWND, field: &Field) {
        let rect = self.send_button(field).ok().flatten().and_then(|b| unsafe { b.CurrentBoundingRectangle() }.ok());
        let mut button = BUTTON.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *button = rect.map(|r| (hwnd as isize, RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }));
    }

    pub fn press_send(&self, field: &Field) -> bool {
        let Ok(Some(b)) = self.send_button(field) else { return false };
        unsafe { b.GetCurrentPatternAs::<uia::IUIAutomationInvokePattern>(uia::UIA_InvokePatternId).and_then(|p| p.Invoke()) }.is_ok()
    }
}

/// Nom du bouton d'envoi, en français ou en anglais.
fn is_send(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    ["envoyer", "send"].iter().any(|w| name.strip_prefix(w).is_some_and(|r| !r.starts_with(char::is_alphanumeric)))
}

impl Field {
    pub fn text(&self) -> Option<String> {
        unsafe {
            let p: uia::IUIAutomationTextPattern = self.0.GetCurrentPattern(uia::UIA_TextPatternId).ok()?.cast().ok()?;
            Some(p.DocumentRange().ok()?.GetText(-1).ok()?.to_string())
        }
    }

    pub fn focus(&self) {
        let _ = unsafe { self.0.SetFocus() };
    }
}

// ------------------------------------------------------------------ clic sur « Envoyer »

/// Message posté au fil des raccourcis quand un clic a été retenu.
pub const WM_CLICKED: u32 = wm::WM_APP + 1;
static BUTTON: Mutex<Option<(isize, RECT)>> = Mutex::new(None);
static LISTENER: AtomicU32 = AtomicU32::new(0);
static SWALLOW_UP: AtomicBool = AtomicBool::new(false);
static CLICKED: AtomicIsize = AtomicIsize::new(0);

pub fn forget_button() {
    *BUTTON.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// Fenêtre du dernier clic retenu.
pub fn clicked_window() -> HWND {
    CLICKED.load(SeqCst) as HWND
}

/// Retient les clics sur le bouton d'envoi, signalés au fil `listener`. Fil à part : un
/// crochet de souris doit répondre tout de suite, même pendant une analyse.
pub fn watch_clicks(listener: u32) {
    LISTENER.store(listener, SeqCst);
    std::thread::spawn(|| unsafe {
        let hook = wm::SetWindowsHookExW(wm::WH_MOUSE_LL, Some(on_mouse), std::ptr::null_mut(), 0);
        let mut msg: wm::MSG = std::mem::zeroed();
        while !hook.is_null() && wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {}
    });
}

fn on_button(pt: POINT) -> Option<isize> {
    // Jamais d'attente ici : zone en cours de mise à jour, l'ancienne est relue aussitôt.
    let (hwnd, r) = (*BUTTON.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
    let inside = (r.left..r.right).contains(&pt.x) && (r.top..r.bottom).contains(&pt.y);
    (inside && unsafe { wm::GetAncestor(wm::WindowFromPoint(pt), wm::GA_ROOT) } as isize == hwnd).then_some(hwnd)
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == wm::HC_ACTION as i32 {
        if w as u32 == wm::WM_LBUTTONDOWN {
            let info = &*(l as *const wm::MSLLHOOKSTRUCT);
            if let Some(hwnd) = on_button(info.pt) {
                CLICKED.store(hwnd, SeqCst);
                SWALLOW_UP.store(true, SeqCst);
                wm::PostThreadMessageW(LISTENER.load(SeqCst), WM_CLICKED, 0, 0);
                return 1;
            }
        } else if w as u32 == wm::WM_LBUTTONUP && SWALLOW_UP.swap(false, SeqCst) {
            return 1;
        }
    }
    wm::CallNextHookEx(std::ptr::null_mut(), code, w, l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_discussions_of_claude_are_watched() {
        for url in ["https://claude.ai/new", "https://claude.ai/chat/12?x=1", "https://claude.ai/project/3", "https://claude.ai/", "https://claude.ai"] {
            assert!(is_claude_discussion(url), "{url}");
        }
        for url in ["https://claude.ai/epitaxy/local_1", "https://claude.ai/epitaxy?x", "https://claude.ai.exemple.fr/new", "http://claude.ai/new", ""] {
            assert!(!is_claude_discussion(url), "{url}");
        }
    }

    #[test]
    fn send_button_is_recognized_by_its_name() {
        assert!(is_send("Envoyer le message") && is_send("Send message") && is_send("Envoyer"));
        assert!(!is_send("Arrêter") && !is_send("Sender") && !is_send("Ajouter"));
    }
}
