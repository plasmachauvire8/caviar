//! Essai de la protection des discussions, sans l'application Claude : une page locale au
//! même champ de saisie, ouverte dans Edge. Prend le clavier et la souris quelques secondes.
//! `cargo run --example essai_discussion`
use caviar::discussion::Target;
use caviar::engine::Keyword;
use caviar::gateway::{Control, Gateway};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows_sys::Win32::UI::Input::KeyboardAndMouse as km;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

const PAGE: &str = r#"<!doctype html><meta charset=utf-8><title>essai caviar</title>
<div><div id=f contenteditable class="tiptap ProseMirror" role=textbox aria-label=Prompt style="border:1px solid;min-height:80px"></div>
<button id=b hidden style="font-size:30px;margin:20px">Envoyer le message</button></div>
<script>
f.focus(); f.oninput=()=>b.hidden=!f.innerText.trim();
const send=()=>{fetch('/envoi',{method:'POST',body:f.innerText});f.innerHTML='';b.hidden=true;f.focus()};
f.onkeydown=e=>{if(e.key=='Enter'&&!e.shiftKey){e.preventDefault();send()}}; b.onclick=send;
const place=()=>{const r=b.getBoundingClientRect(),d=devicePixelRatio;fetch('/place',{method:'POST',body:[(r.x+r.width/2)*d,(r.y+r.height/2)*d].join()})};
setInterval(()=>b.hidden||place(),200);
</script>"#;

fn input(vk: u16, scan: u16, flags: u32) -> km::INPUT {
    km::INPUT { r#type: km::INPUT_KEYBOARD, Anonymous: km::INPUT_0 { ki: km::KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}
fn send(i: &[km::INPUT]) {
    unsafe { km::SendInput(i.len() as u32, i.as_ptr(), std::mem::size_of::<km::INPUT>() as i32) };
}
fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
fn text(s: &str) {
    type_fast(s);
    wait(700);
}
fn type_fast(s: &str) {
    for c in s.encode_utf16() {
        in_front();
        send(&[input(0, c, km::KEYEVENTF_UNICODE), input(0, c, km::KEYEVENTF_UNICODE | km::KEYEVENTF_KEYUP)]);
    }
}
fn tap(vk: u16, modifier: Option<u16>) {
    in_front();
    let m = |f| modifier.map(|k| input(k, 0, f));
    let keys: Vec<_> = m(0).into_iter().chain([input(vk, 0, 0), input(vk, 0, km::KEYEVENTF_KEYUP)]).chain(m(km::KEYEVENTF_KEYUP)).collect();
    send(&keys);
}

/// La page d'essai doit rester devant : sinon arrêt, pour ne rien taper ailleurs.
fn in_front() {
    let mut t = [0u16; 200];
    let n = unsafe { wm::GetWindowTextW(wm::GetForegroundWindow(), t.as_mut_ptr(), 200) };
    if !String::from_utf16_lossy(&t[..n as usize]).contains("essai caviar") {
        println!("ARRÊT : une autre fenêtre est passée devant la page d'essai : {}", owner(unsafe { wm::GetForegroundWindow() }));
        if let Some(b) = BROWSER.lock().unwrap().as_mut() {
            let _ = b.kill();
        }
        std::process::exit(2);
    }
}

/// Programme d'une fenêtre, sans son titre.
fn owner(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::System::Threading as th;
    let (mut pid, mut path, mut len) = (0, [0u16; 1024], 1024);
    unsafe {
        wm::GetWindowThreadProcessId(hwnd, &mut pid);
        let p = th::OpenProcess(th::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if th::QueryFullProcessImageNameW(p, 0, path.as_mut_ptr(), &mut len) == 0 {
            len = 0;
        }
    }
    String::from_utf16_lossy(&path[..len as usize]).rsplit('\\').next().unwrap_or("?").to_owned()
}

static BROWSER: Mutex<Option<std::process::Child>> = Mutex::new(None);

fn main() {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let (got, place) = (Arc::new(Mutex::new(Vec::<String>::new())), Arc::new(Mutex::new((0i32, 0i32))));
    let (g, p) = (got.clone(), place.clone());
    std::thread::spawn(move || {
        for mut r in server.incoming_requests() {
            let mut body = String::new();
            let _ = r.as_reader().read_to_string(&mut body);
            match r.url() {
                "/envoi" => g.lock().unwrap().push(body),
                "/place" => {
                    let v: Vec<f64> = body.split(',').filter_map(|x| x.parse().ok()).collect();
                    *p.lock().unwrap() = (v[0] as i32, v[1] as i32);
                }
                _ => {
                    let kind = tiny_http::Header::from_bytes("Content-Type", "text/html").unwrap();
                    let _ = r.respond(tiny_http::Response::from_string(PAGE).with_header(kind));
                    continue;
                }
            }
            let _ = r.respond(tiny_http::Response::empty(204));
        }
    });

    let mut gateway = Gateway::start(18484, Default::default(), Arc::new(caviar::proxy::journal::Journal::new(|| {})), |_, _| {}).unwrap();
    let mut control = Control {
        ready: true,
        anonymize: true,
        discussions: true,
        keywords: vec![Keyword { find: "ZEPHYR".into(), replace: "PROJET1".into(), on: true }],
        ..Default::default()
    };
    gateway.apply(&control);
    let reports = Arc::new(Mutex::new(vec![]));
    let r = reports.clone();
    let target = Target { exe: "msedge.exe", is_discussion: |u| u.starts_with("http://127.0.0.1") };
    caviar::hotkeys::start_for(target, move |error, line| {
        println!("  [{}] {line}", if error { "erreur" } else { "info" });
        r.lock().unwrap().push((error, line));
    });

    let edge = [r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"];
    let edge = edge.iter().find(|e| std::path::Path::new(e).exists()).expect("Edge absent");
    let profile = std::env::temp_dir().join(format!("caviar-essai-{}", std::process::id()));
    let browser = std::process::Command::new(edge)
        .args([&format!("--app=http://127.0.0.1:{port}/"), &format!("--user-data-dir={}", profile.display()), "--guest", "--no-first-run", "--log-level=3", "--window-size=700,500"])
        .spawn()
        .unwrap();
    *BROWSER.lock().unwrap() = Some(browser);
    wait(4000);
    // Windows refuse le premier plan à un programme sans saisie récente : Alt lève ce refus.
    unsafe {
        let title: Vec<u16> = "essai caviar".encode_utf16().chain([0]).collect();
        let window = wm::FindWindowW(std::ptr::null(), title.as_ptr());
        if !window.is_null() && wm::GetForegroundWindow() != window {
            send(&[input(km::VK_MENU, 0, 0)]);
            wm::SetForegroundWindow(window);
            send(&[input(km::VK_MENU, 0, km::KEYEVENTF_KEYUP)]);
        }
    }
    wait(1000);
    let saved = caviar::clipboard::paste();

    let check = |name: &str, expected: Option<&str>| {
        for _ in 0..40 {
            if !got.lock().unwrap().is_empty() {
                break;
            }
            wait(100);
        }
        let sent = std::mem::take(&mut *got.lock().unwrap());
        let ok = match expected {
            Some(e) => sent.len() == 1 && sent[0].trim() == e,
            None => sent.is_empty(),
        };
        println!("{} {name} : {sent:?}", if ok { "OK  " } else { "RATÉ" });
    };
    let click = || {
        wait(400);
        in_front();
        let (x, y) = *place.lock().unwrap();
        // Place donnée dans la page : la ramener à l'écran.
        unsafe {
            let window = wm::GetForegroundWindow();
            let class: Vec<u16> = "Chrome_RenderWidgetHostHWND".encode_utf16().chain([0]).collect();
            let view = wm::FindWindowExW(window, std::ptr::null_mut(), class.as_ptr(), std::ptr::null());
            let mut r = std::mem::zeroed();
            wm::GetWindowRect(view, &mut r);
            let pt = windows_sys::Win32::Foundation::POINT { x: r.left + x, y: r.top + y };
            let under = wm::GetAncestor(wm::WindowFromPoint(pt), wm::GA_ROOT);
            if view.is_null() || under != window {
                let (mut class, mut over, mut whole) = ([0u16; 64], std::mem::zeroed(), std::mem::zeroed());
                let n = wm::GetClassNameW(under, class.as_mut_ptr(), 64);
                wm::GetWindowRect(under, &mut over);
                wm::GetWindowRect(window, &mut whole);
                let show = |r: windows_sys::Win32::Foundation::RECT| (r.left, r.top, r.right, r.bottom);
                let class = String::from_utf16_lossy(&class[..n as usize]);
                println!("RATÉ bouton recouvert par {} {class} {:?} ; page {:?}, vue {:?}, point {:?}", owner(under), show(over), show(whole), show(r), (pt.x, pt.y));
                return;
            }
            wm::SetCursorPos(pt.x, pt.y);
        }
        let m = |f| km::INPUT { r#type: km::INPUT_MOUSE, Anonymous: km::INPUT_0 { mi: km::MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
        send(&[m(km::MOUSEEVENTF_LEFTDOWN), m(km::MOUSEEVENTF_LEFTUP)]);
    };

    in_front();
    text("bonjour");
    tap(km::VK_RETURN, None);
    check("Entrée, rien à changer", Some("bonjour"));
    in_front();
    text("serveur ZEPHYR en panne");
    tap(km::VK_RETURN, None);
    check("Entrée, message anonymisé", Some("serveur PROJET1 en panne"));
    for i in 0..8 {
        type_fast(&format!("rafale {i} ZEPHYR"));
        tap(km::VK_RETURN, None);
        check("Entrée aussitôt après la frappe", Some(&format!("rafale {i} PROJET1")));
    }
    in_front();
    text("clic ZEPHYR ici");
    click();
    check("Clic sur Envoyer", Some("clic PROJET1 ici"));
    in_front();
    caviar::clipboard::copy("collage ZEPHYR");
    tap(b'V' as u16, Some(km::VK_CONTROL));
    wait(1000);
    println!("{} presse-papiers rendu", if caviar::clipboard::paste().as_deref() == Some("collage ZEPHYR") { "OK  " } else { "RATÉ" });
    tap(km::VK_RETURN, None);
    check("Ctrl+V puis Entrée", Some("collage PROJET1"));
    in_front();
    control.ready = false;
    gateway.apply(&control);
    text("coffre ZEPHYR");
    tap(km::VK_RETURN, None);
    check("Coffre fermé, Entrée : rien ne part", None);
    click();
    check("Coffre fermé, clic : rien ne part", None);
    in_front();
    (control.ready, control.discussions) = (true, false);
    gateway.apply(&control);
    wait(600);
    tap(km::VK_RETURN, None);
    check("Option éteinte : tel quel", Some("coffre ZEPHYR"));

    if let Some(s) = saved {
        caviar::clipboard::copy(&s);
    }
    if let Some(mut b) = BROWSER.lock().unwrap().take() {
        let _ = b.kill();
        let _ = b.wait();
    }
    wait(500);
    let _ = std::fs::remove_dir_all(&profile);
}
