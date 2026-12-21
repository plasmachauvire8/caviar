//! Presse-papiers Windows, hors historique (Win+V) et hors synchronisation cloud.
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};

const UNICODE_TEXT: u32 = 13;

struct Open;
impl Open {
    fn new() -> Option<Self> {
        // Le presse-papiers est partagé : une autre application peut le tenir un instant.
        for _ in 0..10 {
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return Some(Open);
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        None
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1));
        if h.is_null() {
            return false;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            return false;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast::<u8>(), data.len());
        GlobalUnlock(h);
        // En cas de succès, la mémoire appartient à Windows.
        if SetClipboardData(format, h).is_null() {
            GlobalFree(h);
            return false;
        }
        true
    }
}

fn named(name: &str) -> u32 {
    let w: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe { RegisterClipboardFormatW(w.as_ptr()) }
}

/// Copie privée. Rend le numéro de séquence, qui sert à savoir si le contenu est encore le nôtre.
pub fn copy(text: &str) -> Option<u32> {
    let open = Open::new()?;
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    unsafe { EmptyClipboard() };
    // Les marqueurs d'abord : si le texte part, il part protégé.
    put(named("ExcludeClipboardContentFromMonitorProcessing"), &[0]);
    put(named("CanIncludeInClipboardHistory"), &0u32.to_le_bytes());
    put(named("CanUploadToCloudClipboard"), &0u32.to_le_bytes());
    let ok = put(UNICODE_TEXT, &wide);
    drop(open);
    ok.then(|| unsafe { GetClipboardSequenceNumber() })
}

pub fn paste() -> Option<String> {
    let _open = Open::new()?;
    unsafe {
        let h = GetClipboardData(UNICODE_TEXT);
        if h.is_null() {
            return None;
        }
        let p = GlobalLock(h).cast::<u16>();
        if p.is_null() {
            return None;
        }
        let all = std::slice::from_raw_parts(p, GlobalSize(h) / 2);
        let end = all.iter().position(|c| *c == 0).unwrap_or(all.len());
        let s = String::from_utf16_lossy(&all[..end]);
        GlobalUnlock(h);
        Some(s.replace("\r\n", "\n"))
    }
}

/// Vide le presse-papiers seulement si rien n'y a été copié depuis `seq`.
pub fn clear_if_ours(seq: u32) -> bool {
    if unsafe { GetClipboardSequenceNumber() } != seq {
        return false;
    }
    let Some(_open) = Open::new() else { return false };
    unsafe { EmptyClipboard() != 0 }
}
