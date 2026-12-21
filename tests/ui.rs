//! L'interface complète, sans fenêtre : évènements clavier et souris simulés.
use caviar::model::Store;
use caviar::ui::{App, Mode, Panel, Side, Tool};
use eframe::egui::{self, pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

struct Bench {
    ctx: egui::Context,
    app: App,
    time: f64,
}

impl Bench {
    fn new(name: &str) -> Self {
        let ctx = egui::Context::default();
        let path = std::env::temp_dir().join(format!("caviar-ui-{name}-{}", std::process::id())).join("caviar.json");
        let app = App::new(&ctx, Store::load_from(path));
        let mut b = Self { ctx, app, time: 0.0 };
        b.settle();
        b
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 800.0)));
        let raw = RawInput { screen_rect, events, time: Some(self.time), focused: true, ..Default::default() };
        let _ = self.ctx.run(raw, |ctx| self.app.frame(ctx));
    }
    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
        while !self.app.is_idle() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame(vec![]);
        }
    }
    fn click(&mut self, p: Pos2) {
        let button = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![Event::PointerMoved(p)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.settle();
    }
    fn write(&mut self, s: &str) {
        self.frame(vec![Event::Text(s.into())]);
        self.settle();
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let e = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![e(true)]);
        self.frame(vec![e(false)]);
        self.settle();
    }
}

const LEFT: Pos2 = pos2(300.0, 400.0);
const RIGHT: Pos2 = pos2(1000.0, 400.0);

#[test]
fn starts_focused_on_text() {
    let b = Bench::new("start");
    assert_eq!(b.app.mode, Mode::Anonymize);
    assert!(b.app.panel.is_none() && b.app.tool.is_none());
}

#[test]
fn typing_left_anonymizes_and_typing_right_restores() {
    let mut b = Bench::new("type");
    b.click(LEFT);
    b.write("é user=marie from 10.1.2.3");
    let right = b.app.workspace().right.clone();
    assert!(right.starts_with("é user=USER_01 from 10.") && !right.contains("10.1.2.3"), "{right}");
    b.key(Key::Backspace, Modifiers::NONE);
    b.settle();
    assert!(b.app.workspace().right.ends_with(|c: char| c == '.' || c.is_ascii_digit()));

    b.app.set_text(Side::Right, String::new(), None);
    b.settle();
    b.click(RIGHT);
    b.write("bonjour USER_01");
    assert_eq!(b.app.workspace().left, "bonjour marie");
}

#[test]
fn large_text_uses_background_thread() {
    let mut b = Bench::new("large");
    let line = "Dec 21 10:02:11 srv-prod app: user=marie from 10.1.2.3\n";
    b.app.set_text(Side::Left, line.repeat(3000), None);
    b.settle();
    let right = &b.app.workspace().right;
    assert_eq!(right.lines().count(), 3000);
    assert!(!right.contains("marie"));
}

#[test]
fn every_panel_and_mode_renders() {
    let mut b = Bench::new("panels");
    b.app.set_text(Side::Left, "peer zeus user=marie 1.2.3.4\n".repeat(80), None);
    for p in [Panel::Keywords, Panel::Rules, Panel::Mapping, Panel::History] {
        for tool in [Tool::Replacements, Tool::Review] {
            (b.app.panel, b.app.tool) = (Some(p), Some(tool));
            b.settle();
        }
    }
    b.key(Key::Num1, Modifiers::ALT);
    assert_eq!(b.app.panel, Some(Panel::Keywords));
    b.key(Key::K, Modifiers::COMMAND);
    assert_eq!(b.app.panel, None);
    b.app.open_settings();
    b.settle();
    b.key(Key::Escape, Modifiers::NONE);
    b.key(Key::Num2, Modifiers::COMMAND);
    assert_eq!(b.app.mode, Mode::Compare);
}

#[test]
fn comparison_copies_a_block_with_the_gutter_arrow() {
    let mut b = Bench::new("compare");
    b.app.mode = Mode::Compare;
    b.app.set_comparison("un\ndeux\ntrois\n", "un\nDEUX\ntrois\nquatre\n");
    b.settle();
    assert_eq!(b.app.comparison().1, 2);
    b.key(Key::F7, Modifiers::NONE);
    // Gouttière centrée, deuxième ligne : flèche vers la droite à son bord gauche.
    b.click(pos2(650.0 - 28.0 + 14.0, 40.0 + 35.0 + 8.0 + 20.0 + 10.0));
    let (texts, n) = b.app.comparison();
    assert_eq!((texts[1].as_str(), n), ("un\ndeux\ntrois\nquatre\n", 1));
}

/// Temps par image avec 1 Mo de texte : `cargo test --release -- --ignored --nocapture`
#[test]
#[ignore]
fn frame_time_on_large_text() {
    let mut b = Bench::new("speed");
    b.app.set_text(Side::Left, "Dec 21 10:02:11 srv-prod app: user=marie from 10.1.2.3 port 5112\n".repeat(16_000), None);
    b.settle();
    for (what, events) in [("repos", vec![]), ("survol", vec![Event::PointerMoved(LEFT)]), ("frappe", vec![])] {
        if what == "frappe" {
            b.click(LEFT);
        }
        let t = std::time::Instant::now();
        for _ in 0..10 {
            let e = if what == "frappe" { vec![Event::Text("x".into())] } else { events.clone() };
            b.frame(e);
        }
        println!("Ko image, {what} : {:?}", t.elapsed() / 10);
    }
}
