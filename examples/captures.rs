//! Captures de l'interface avec des données fictives : `cargo run --example captures -- <dossier> [langue] [largeur hauteur]`
use caviar::engine::Keyword;
use caviar::model::{Store, Tone};
use caviar::engine::{Kind, Row};
use caviar::proxy::journal::Part;
use caviar::ui::{App, Mode, Panel, Tool};
use eframe::egui;

const LOG: &str = "Dec 21 10:02:11 srv-prod sshd[812]: Accepted publickey for jdupont from 192.168.1.10 port 51122\nDec 21 10:02:14 srv-prod kernel: DROP IN=eth0 SRC=203.0.113.7 DST=192.168.1.20 PROTO=UDP\nDec 21 10:02:15 fw01 conn 192.168.1.10.443 > 10.0.0.1.53: acme tunnel up\nDec 21 10:02:16 srv-prod app: user=jdupont peer=203.0.113.7:8443 status=200\nDec 21 10:02:19 srv-prod app: mail to jean@acme.fr queued by zeus\nDec 21 10:02:23 fw01 conn closed after 8 s, node box42x\n";
const A: &str = "[service]\nlisten = 0.0.0.0:8080\nworkers = 4\nlegacy_mode = true\nlegacy_port = 7001\n\n[log]\nlevel = debug\nformat = json\n";
const B: &str = "[service]\nlisten = 0.0.0.0:8443\nworkers = 4\n\n[log]\nlevel = info\nformat = json\nrotate = daily\nkeep = 14\n";

type Step = (&'static str, fn(&mut App));
const STEPS: [Step; 12] = [
    ("1-ilots-sombre", |a| {
        a.settings_mut().tone = Tone::Sombre;
        a.settings_mut().language = std::env::args().nth(2).unwrap_or_default();
        let w = a.workspace();
        w.left = LOG.repeat(8);
        for (f, r) in [("acme", "CLIENT_01"), ("srv-prod", "HOST1"), ("projet-atlas", "PROJET_A")] {
            w.keywords.push(Keyword { find: f.into(), replace: r.into(), on: true });
        }
    }),
    ("2-panneau-mots-cles", |a| (a.panel, a.tool) = (Some(Panel::Keywords), Some(Tool::Review))),
    ("3-panneau-regles-clair", |a| {
        a.settings_mut().tone = Tone::Clair;
        (a.panel, a.tool) = (Some(Panel::Rules), Some(Tool::Replacements));
    }),
    ("4-comparaison-clair", |a| {
        a.mode = Mode::Compare;
        a.set_comparison(&(A.to_owned() + &"common line\n".repeat(30)), &(B.to_owned() + &"common line\n".repeat(30)));
    }),
    ("5-comparaison-sombre", |a| a.settings_mut().tone = Tone::Sombre),
    ("6-correspondances", |a| {
        a.mode = Mode::Anonymize;
        (a.panel, a.tool) = (Some(Panel::Mapping), None);
    }),
    ("6b-echanges-ia", |a| {
        let row = |kind, label: &str, x: &str, y: &str| Row { kind, label: label.into(), before: x.into(), after: y.into(), count: 1 };
        let rows = vec![row(Kind::Keyword, "Mot-clé", "srv-prod", "HOST1"), row(Kind::Keyword, "IA GLiNER : compte (62 %)", "jdupont", "USER_01")];
        let part = |x: &str, y: &str| vec![Part { before: x.into(), after: y.into(), count: 2, rows: rows.clone() }];
        a.journal().add("Message", true, part("Que dit le journal de srv-prod ?", "Que dit le journal de HOST1 ?"));
        a.journal().add("Bash", false, part("ssh USER_01@HOST1 tail app.log", "ssh jdupont@srv-prod tail app.log"));
        a.journal().add("Bash", true, part("srv-prod app: user=jdupont\nstatus=200", "HOST1 app: user=USER_01\nstatus=200"));
        a.show_exchanges();
        let e = a.journal().list().pop().unwrap();
        a.view_exchange(&e);
    }),
    ("7-recherche", |a| {
        a.mode = Mode::Anonymize;
        a.panel = None;
        a.open_search("srv-prod");
    }),
    ("8-reglages", |a| {
        a.open_search("");
        a.open_settings();
    }),
    ("8b-outils", |a| a.open_tools()),
    ("9-export", |a| a.open_export()),
    ("a-coffre", |a| {
        a.open_settings();
        a.set_pin("", "123456").unwrap();
        a.age(std::time::Duration::from_secs(1200));
    }),
];

struct Shots {
    app: App,
    step: usize,
    frame: u32,
    dir: std::path::PathBuf,
}

impl eframe::App for Shots {
    /// Première étape : une vraie sélection en colonne, à la souris.
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        if self.step != 0 || !(5..=13).contains(&self.frame) {
            return;
        }
        let modifiers = egui::Modifiers::NONE;
        let (a, b) = (egui::pos2(187.0, 92.0), egui::pos2(245.0, 252.0));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Middle, pressed, modifiers };
        raw.focused = true;
        raw.events = match self.frame {
            5 => vec![egui::Event::PointerMoved(a)],
            7 => vec![button(a, true)],
            9 | 11 => vec![egui::Event::PointerMoved(a.lerp(b, (self.frame - 7) as f32 / 4.0))],
            13 => vec![button(b, false)],
            _ => vec![],
        };
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.frame == 0 {
            STEPS[self.step].1(&mut self.app);
        }
        self.app.frame(ctx);
        self.frame += 1;
        if self.frame == 25 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(s) = shot {
            let [w, h] = s.size;
            let path = self.dir.join(format!("{}.png", STEPS[self.step].0));
            image::save_buffer(path, s.as_raw(), w as u32, h as u32, image::ColorType::Rgba8).unwrap();
            (self.step, self.frame) = (self.step + 1, 0);
            if self.step == STEPS.len() {
                std::process::exit(0);
            }
        }
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("dossier de sortie"));
    std::fs::create_dir_all(&dir).unwrap();
    let size = |n, default| std::env::args().nth(n).and_then(|a| a.parse().ok()).unwrap_or(default);
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([size(3, 1360.0), size(4, 800.0)]), ..Default::default() };
    let make = move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
        let app = App::new(&cc.egui_ctx, Store::load_from(dir.join("etat-inexistant.json")));
        Ok(Box::new(Shots { app, step: 0, frame: 0, dir }))
    };
    eframe::run_native("captures", options, Box::new(make))
}
