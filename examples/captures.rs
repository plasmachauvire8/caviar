//! Captures de l'interface avec des données fictives : `cargo run --example captures -- <dossier>`
use caviar::engine::Keyword;
use caviar::model::{Store, Style, Tone};
use caviar::ui::{App, Mode, Panel, Tool};
use eframe::egui;

const LOG: &str = "Dec 21 10:02:11 srv-prod sshd[812]: Accepted publickey for jdupont from 192.168.1.10 port 51122\nDec 21 10:02:14 srv-prod kernel: DROP IN=eth0 SRC=81.13.200.7 DST=192.168.1.20 PROTO=UDP\nDec 21 10:02:15 fw01 conn 192.168.1.10.443 > 10.0.0.1.53: acme tunnel up\nDec 21 10:02:16 srv-prod app: user=jdupont peer=81.13.200.7:8443 status=200\nDec 21 10:02:19 srv-prod app: mail to jean@acme.fr queued by zeus\nDec 21 10:02:23 fw01 conn closed after 8 s, node box42x\n";
const A: &str = "[service]\nlisten = 0.0.0.0:8080\nworkers = 4\nlegacy_mode = true\nlegacy_port = 7001\n\n[log]\nlevel = debug\nformat = json\n";
const B: &str = "[service]\nlisten = 0.0.0.0:8443\nworkers = 4\n\n[log]\nlevel = info\nformat = json\nrotate = daily\nkeep = 14\n";

type Step = (&'static str, fn(&mut App));
const STEPS: [Step; 8] = [
    ("1-ilots-sombre", |a| {
        a.settings_mut().tone = Tone::Sombre;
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
        a.set_comparison(&(A.to_owned() + &"ligne commune\n".repeat(30)), &(B.to_owned() + &"ligne commune\n".repeat(30)));
    }),
    ("5-comparaison-sombre", |a| a.settings_mut().tone = Tone::Sombre),
    ("6-plat", |a| {
        a.mode = Mode::Anonymize;
        (a.panel, a.tool) = (Some(Panel::Mapping), None);
        a.settings_mut().style = Style::Plat;
    }),
    ("7-zen-clair", |a| {
        a.panel = Some(Panel::Keywords);
        (a.settings_mut().style, a.settings_mut().tone) = (Style::Zen, Tone::Clair);
    }),
    ("8-reglages", |a| {
        a.settings_mut().style = Style::Ilots;
        a.panel = None;
        a.open_settings();
    }),
];

struct Shots {
    app: App,
    step: usize,
    frame: u32,
    dir: std::path::PathBuf,
}

impl eframe::App for Shots {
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
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1360.0, 800.0]), ..Default::default() };
    let make = move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
        let app = App::new(&cc.egui_ctx, Store::load_from(dir.join("etat-inexistant.json")));
        Ok(Box::new(Shots { app, step: 0, frame: 0, dir }))
    };
    eframe::run_native("captures", options, Box::new(make))
}
