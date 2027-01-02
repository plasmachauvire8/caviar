//! L'interface complète, sans fenêtre : évènements clavier et souris simulés.
use caviar::model::Store;
use caviar::ui::{App, Mode, Panel, Side, Tool};
use eframe::egui::{self, pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};

struct Bench {
    ctx: egui::Context,
    app: App,
    time: f64,
    alt: bool,
}

impl Bench {
    fn new(name: &str) -> Self {
        let ctx = egui::Context::default();
        let path = std::env::temp_dir().join(format!("caviar-ui-{name}-{}", std::process::id())).join("caviar.json");
        let mut app = App::new(&ctx, Store::load_from(path));
        assert!(app.workspace().options.note, "cochée par défaut");
        app.workspace().options.note = false; // les tests comparent le texte seul
        // Les remplaçants attendus sont en français, quelle que soit la langue de Windows.
        app.settings_mut().language = "fr".into();
        let mut b = Self { ctx, app, time: 0.0, alt: false };
        b.settle();
        b
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 800.0)));
        let raw = RawInput { screen_rect, events, time: Some(self.time), focused: true, modifiers: self.modifiers(), ..Default::default() };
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
    fn modifiers(&self) -> Modifiers {
        if self.alt { Modifiers::ALT } else { Modifiers::NONE }
    }
    fn drag(&mut self, a: Pos2, b: Pos2, which: PointerButton) {
        let m = self.modifiers();
        let button = |pos, pressed| Event::PointerButton { pos, button: which, pressed, modifiers: m };
        self.frame(vec![Event::PointerMoved(a)]);
        self.frame(vec![button(a, true)]);
        for k in 1..=5 {
            self.frame(vec![Event::PointerMoved(a.lerp(b, k as f32 / 5.0))]);
        }
        self.frame(vec![button(b, false)]);
        self.settle();
    }
    fn click(&mut self, p: Pos2) {
        self.time += 1.0; // jamais un double-clic
        let m = self.modifiers();
        let button = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: m };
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
    assert!(right.starts_with("é user=USER_01 from ip_privee_subnet_1_3") && !right.contains("10.1.2.3"), "{right}");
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

#[test]
fn alt_click_and_alt_drag_edit_several_lines() {
    let mut b = Bench::new("carets");
    b.app.set_text(Side::Left, "aaaa\nbbbb\ncccc\ndddd".into(), None);
    b.settle();
    // Lignes de 20 points, la première centrée vers y = 93 ; x lointain : fin de ligne.
    let at = |line: f32, x: f32| pos2(x, 93.0 + 20.0 * line);
    b.click(at(0.0, 400.0));
    b.alt = true;
    b.click(at(1.0, 400.0));
    b.click(at(3.0, 400.0));
    b.alt = false;
    b.write("!");
    assert_eq!(b.app.workspace().left, "aaaa!\nbbbb!\ncccc\ndddd!");
    b.key(Key::Backspace, Modifiers::NONE);
    b.key(Key::Home, Modifiers::NONE);
    b.write("- ");
    assert_eq!(b.app.workspace().left, "- aaaa\n- bbbb\ncccc\n- dddd");
    // Échap : un seul curseur, et l'éditeur garde la main.
    b.key(Key::Escape, Modifiers::NONE);
    b.write("Z");
    assert_eq!(b.app.workspace().left, "- aaaa\n- bbbb\ncccc\n- Zdddd");

    b.app.set_text(Side::Left, "aaaa\nbbbb\ncccc".into(), None);
    b.settle();
    b.alt = true;
    b.drag(at(0.0, 74.0), at(2.0, 400.0), PointerButton::Primary);
    b.alt = false;
    b.write("x");
    assert_eq!(b.app.workspace().left, "x\nx\nx");
    // Un clic ordinaire revient au curseur unique.
    b.click(at(1.0, 400.0));
    b.write("y");
    assert_eq!(b.app.workspace().left, "x\nxy\nx");
    b.key(Key::Z, Modifiers::COMMAND);
    assert_ne!(b.app.workspace().left, "x\nxy\nx");
}

#[test]
fn middle_button_selects_a_column() {
    let mut b = Bench::new("middle");
    let at = |line: f32, x: f32| pos2(x, 93.0 + 20.0 * line);
    b.app.set_text(Side::Left, "aaaa\nbbbb\ncccc\ndddd".into(), None);
    b.settle();
    b.drag(at(0.0, 74.0), at(2.0, 400.0), PointerButton::Middle);
    b.write("x");
    assert_eq!(b.app.workspace().left, "x\nx\nx\ndddd");
    // Tout droit vers le bas : un curseur par ligne, sans sélection.
    b.drag(at(0.0, 74.0), at(3.0, 74.0), PointerButton::Middle);
    b.write("- ");
    assert_eq!(b.app.workspace().left, "- x\n- x\n- x\n- dddd");
    // Un simple clic du milieu : curseur ordinaire.
    b.drag(at(1.0, 400.0), at(1.0, 400.0), PointerButton::Middle);
    b.write("!");
    assert_eq!(b.app.workspace().left, "- x\n- x!\n- x\n- dddd");
    b.click(at(3.0, 400.0));
    b.write("?");
    assert_eq!(b.app.workspace().left, "- x\n- x!\n- x\n- dddd?");
}

#[test]
fn quick_buttons_toggle_wrap_and_line_numbers() {
    let mut b = Bench::new("quick");
    let before = (b.app.settings_mut().wrap, b.app.settings_mut().line_numbers);
    b.click(pos2(650.0 - 14.0, 786.0));
    b.click(pos2(650.0 + 14.0, 786.0));
    assert_eq!((b.app.settings_mut().wrap, b.app.settings_mut().line_numbers), (!before.0, !before.1));
}

#[test]
fn locks_after_inactivity_and_comes_back_with_the_pin() {
    use std::time::Duration;
    let mut b = Bench::new("autolock");
    b.app.set_text(Side::Left, "user=marie".into(), None);
    b.settle();
    b.app.age(Duration::from_secs(16 * 60));
    b.settle();
    assert!(!b.app.is_locked(), "sans PIN, rien à verrouiller");

    b.click(LEFT);
    b.app.set_pin("", "123456").unwrap();
    b.app.age(Duration::from_secs(14 * 60));
    b.settle();
    assert!(!b.app.is_locked());
    b.click(LEFT); // l'activité repousse l'échéance
    b.app.settings_mut().lock_after = 0;
    b.app.age(Duration::from_secs(60 * 60));
    b.settle();
    assert!(!b.app.is_locked(), "0 : jamais");
    b.app.settings_mut().lock_after = 15;
    // Le réveil par la souris ne doit pas sauver une session expirée.
    b.frame(vec![Event::PointerMoved(LEFT)]);
    b.settle();
    assert!(b.app.is_locked());
    assert!(b.app.workspace().left.is_empty() && b.app.workspace().right.is_empty());

    b.key(Key::Escape, Modifiers::NONE);
    b.write("000000");
    b.key(Key::Enter, Modifiers::NONE);
    assert!(b.app.is_locked());
    b.write("123456");
    b.key(Key::Enter, Modifiers::NONE);
    assert!(!b.app.is_locked());
    assert_eq!(b.app.workspace().left, "user=marie");
}

#[test]
fn reusing_a_history_item_adds_no_entry() {
    let mut b = Bench::new("history");
    for (side, text) in [
        (Side::Left, "user=marie"),
        (Side::Left, "user=paul"),
        (Side::Right, "bonjour USER_01"),
        // Reprises, dans les deux sens.
        (Side::Left, "user=marie"),
        (Side::Right, "bonjour USER_01"),
        (Side::Left, "user=paul"),
    ] {
        b.app.set_text(side, text.into(), None);
        b.settle();
    }
    b.app.close(); // enregistre l'entrée en attente
    let got: Vec<_> = b.app.workspace().history.iter().map(|h| h.text.clone()).collect();
    assert_eq!(got, ["user=marie", "user=paul", "bonjour USER_01"]);
    // Modifié après reprise, c'est un nouveau texte.
    b.app.set_text(Side::Left, "user=paul 2".into(), None);
    b.settle();
    b.app.close();
    assert_eq!(b.app.workspace().history.len(), 4);
}

#[test]
fn an_ai_exchange_opens_before_and_after() {
    use caviar::proxy::journal::Part;
    let mut b = Bench::new("exchanges");
    let part = |x: &str, y: &str| vec![Part { before: x.into(), after: y.into(), count: 1, ..Default::default() }];
    b.app.journal().add("Read", true, part("user=marie", "user=USER_01"));
    b.app.journal().add("Bash", false, part("echo USER_01", "echo marie"));
    b.app.show_exchanges();
    b.settle();
    b.click(pos2(140.0, 160.0)); // première ligne : le plus récent
    assert_eq!(b.app.mode, Mode::Compare);
    assert_eq!(b.app.comparison().0, &["echo USER_01".to_owned(), "echo marie".to_owned()]);
    b.click(pos2(140.0, 215.0)); // le panneau reste là : l'échange suivant s'ouvre aussi
    assert_eq!(b.app.comparison().0, &["user=marie".to_owned(), "user=USER_01".to_owned()]);
    // Coffre fermé : rien à voir ni à ouvrir.
    b.app.set_pin("", "123456").unwrap();
    let ctx = b.ctx.clone();
    b.app.lock(&ctx);
    assert!(b.app.is_locked());
    b.settle();
    assert!(b.app.comparison().0.iter().all(String::is_empty));
}

#[test]
fn search_counts_steps_and_closes_in_both_modes() {
    let mut b = Bench::new("find");
    b.app.set_text(Side::Left, "user=marie\n".to_owned() + &"ligne\n".repeat(200) + "Marie from 10.1.2.3", None);
    b.settle();
    assert_eq!(b.app.search_status(), None);
    b.key(Key::F, Modifiers::COMMAND);
    b.write("marie");
    // Les deux occurrences de l'original ; la copie anonymisée n'en garde qu'une en clair au plus.
    let (at, total) = b.app.search_status().unwrap();
    assert!(at == 1 && total >= 2, "{at}/{total}");
    b.key(Key::Enter, Modifiers::NONE);
    assert_eq!(b.app.search_status(), Some((2, total)));
    b.key(Key::Enter, Modifiers::SHIFT);
    b.key(Key::Enter, Modifiers::SHIFT);
    assert_eq!(b.app.search_status(), Some((total, total)), "en boucle");
    let text = b.app.workspace().left.clone();
    assert!(text.starts_with("user=marie"), "Entrée ne s'écrit pas dans le texte");
    b.key(Key::Escape, Modifiers::NONE);
    assert_eq!(b.app.search_status(), None);

    b.app.mode = Mode::Compare;
    b.app.set_comparison("abc\nABC\n", "abc\n");
    b.settle();
    b.key(Key::F, Modifiers::COMMAND);
    b.write("abc");
    assert_eq!(b.app.search_status(), Some((1, 3)));
    b.write("z");
    assert_eq!(b.app.search_status(), Some((0, 0)));
}

#[test]
fn lists_move_to_another_workspace_through_a_file() {
    let mut b = Bench::new("lists");
    let file = std::env::temp_dir().join(format!("caviar-ui-lists-{}.json", std::process::id()));
    b.app.workspace().keywords.push(caviar::engine::Keyword { find: "zeus".into(), replace: "HOTE".into(), on: true });
    b.app.open_export();
    b.settle();
    b.key(Key::Escape, Modifiers::NONE);
    b.app.export_lists(&file);
    b.app.workspace().keywords.clear();
    b.app.set_text(Side::Left, "ping zeus".into(), None);
    b.app.import_lists(&file);
    b.settle();
    assert_eq!(b.app.workspace().right, "ping HOTE");
    std::fs::remove_file(file).unwrap();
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

/// Faux Ollama : « absent » n'est pas installé, les autres modèles trouvent trois noms.
fn fake_ollama() -> String {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr().to_ip().unwrap());
    std::thread::spawn(move || {
        for mut r in server.incoming_requests() {
            let body: serde_json::Value = serde_json::from_reader(r.as_reader()).unwrap();
            let (status, answer) = match (r.url(), body["model"].as_str()) {
                ("/api/show", Some("absent")) => (404, serde_json::json!({})),
                ("/api/show", _) => (200, serde_json::json!({})),
                _ => {
                    let lists = serde_json::json!({ "personnes": ["Nadia Okafor", "Paul", "Inconnu"], "organisations": ["Brightwell"] });
                    (200, serde_json::json!({ "done_reason": "stop", "message": { "content": lists.to_string() } }))
                }
            };
            let _ = r.respond(tiny_http::Response::from_string(answer.to_string()).with_status_code(status));
        }
    });
    url
}

fn use_model(b: &mut Bench, url: &str, model: &str) {
    let ai = &mut b.app.settings_mut().ai;
    (ai.engine, ai.url, ai.model) = (caviar::model::AiEngine::Ollama, url.into(), model.into());
}

#[test]
fn ai_suggestions_are_checked_then_added() {
    let mut b = Bench::new("ia");
    b.app.set_text(Side::Left, "Nadia Okafor (Brightwell) appelle Paul.".into(), None);
    b.settle();
    b.app.workspace().keywords.push(caviar::engine::Keyword { find: "Paul".into(), replace: "PERSONNE_01".into(), on: true });
    b.app.workspace().keywords.push(caviar::engine::Keyword { find: "Absent".into(), replace: "PERSONNE_02".into(), on: true });
    b.settle();
    let url = fake_ollama();
    use_model(&mut b, &url, "m");
    let ctx = b.ctx.clone();
    b.app.start_ai(&ctx);
    b.settle();
    // « Paul » est déjà un mot-clé, « Inconnu » n'est pas dans le texte.
    assert_eq!(b.app.ai_proposals(), [("Nadia Okafor", "PERSONNE_01"), ("Brightwell", "ORGANISATION_01")]);
    assert_eq!(b.app.tool, Some(Tool::Review));
    b.app.accept_proposal(0);
    b.settle();
    // PERSONNE_01 et PERSONNE_02 sont pris : le suivant libre.
    assert!(b.app.workspace().keywords.iter().any(|k| k.find == "Nadia Okafor" && k.replace == "PERSONNE_03"));
    assert_eq!(b.app.workspace().right, "PERSONNE_03 (Brightwell) appelle PERSONNE_01.");
    assert_eq!(b.app.ai_proposals(), [("Brightwell", "ORGANISATION_01")]);

    use_model(&mut b, &url, "absent");
    b.app.start_ai(&ctx);
    b.settle();
    assert_eq!(b.app.ai_proposals(), [("Brightwell", "ORGANISATION_01")], "un échec ne change rien");
}

/// « Analyse IA » allumée : l'analyse part seule après la saisie, sans clic ni mouvement de
/// souris. Les images ne sont produites que lorsque l'interface en demande, comme eframe.
#[test]
fn ai_analysis_runs_by_itself_when_switched_on() {
    let mut b = Bench::new("ia-auto");
    let url = fake_ollama();
    use_model(&mut b, &url, "m");
    b.app.settings_mut().ai.analysis = true;
    b.app.set_text(Side::Left, "Nadia Okafor (Brightwell) appelle Paul.".into(), None);
    let start = std::time::Instant::now();
    while b.app.ai_proposals().is_empty() {
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "analyse jamais lancée");
        b.time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1300.0, 800.0))), time: Some(b.time), focused: true, ..Default::default() };
        let out = b.ctx.run(raw, |ctx| b.app.frame(ctx));
        let delay = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(std::time::Duration::MAX, |v| v.repaint_delay);
        // Ni image demandée ni analyse en cours : l'interface attendrait un évènement.
        assert!(delay < std::time::Duration::from_secs(5) || !b.app.is_idle(), "aucune image demandée");
        std::thread::sleep(delay.min(std::time::Duration::from_millis(100)));
    }
    assert!(b.app.ai_proposals().iter().any(|(f, _)| *f == "Nadia Okafor"));
}
