//! Couleurs, formes et polices des styles Îlots, Plat et Zen.
use crate::model::{Settings, Style, Tone};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

#[derive(Clone)]
pub struct Theme {
    pub dark: bool,
    /// Fond derrière les zones.
    pub back: Color32,
    pub panel: Color32,
    pub edit: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub number: Color32,
    pub accent: Color32,
    pub accent_bg: Color32,
    pub hover: Color32,
    pub ip: (Color32, Color32),
    pub keyword: (Color32, Color32),
    pub detection: (Color32, Color32),
    /// (ligne, mot)
    pub added: (Color32, Color32),
    pub changed: (Color32, Color32),
    pub removed: (Color32, Color32),
    pub warn: Color32,
    pub gap: f32,
    pub radius: u8,
    pub line_height: f32,
    pub style: Style,
}

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub fn new(s: &Settings, system_dark: bool) -> Self {
        let dark = match s.tone {
            Tone::Systeme => system_dark,
            Tone::Clair => false,
            Tone::Sombre => true,
        };
        let mut t = if dark {
            Self {
                dark,
                back: c(0x131416),
                panel: c(0x2b2d30),
                edit: c(0x1e1f22),
                line: c(0x393b40),
                text: c(0xdfe1e5),
                muted: c(0x9196a0),
                number: c(0x5a5e66),
                accent: c(0x548af7),
                accent_bg: c(0x2e436e),
                hover: c(0x393b40),
                ip: (c(0x62c4dd), c(0x173a45)),
                keyword: (c(0xc39af0), c(0x3a2b52)),
                detection: (c(0xe5b25c), c(0x443516)),
                added: (c(0x22392a), c(0x335f40)),
                changed: (c(0x23344d), c(0x365880)),
                removed: (c(0x36383c), c(0x50535a)),
                warn: c(0xec9560),
                gap: 0.0,
                radius: 0,
                line_height: 1.55,
                style: s.style,
            }
        } else {
            Self {
                dark,
                back: c(0xe9ebf0),
                panel: c(0xf7f8fa),
                edit: c(0xffffff),
                line: c(0xe1e4ea),
                text: c(0x1f2329),
                muted: c(0x6c727f),
                number: c(0xaeb3c2),
                accent: c(0x3574f0),
                accent_bg: c(0xdfe9fd),
                hover: c(0xe4e7ed),
                ip: (c(0x0b6e86), c(0xd9f2f8)),
                keyword: (c(0x7a3fc9), c(0xefe5fc)),
                detection: (c(0x94590a), c(0xfcefcf)),
                added: (c(0xd3efd5), c(0xa5dba9)),
                changed: (c(0xdce8fb), c(0xb3cef7)),
                removed: (c(0xe4e5e8), c(0xc9cbd1)),
                warn: c(0xb5480f),
                gap: 0.0,
                radius: 0,
                line_height: 1.55,
                style: s.style,
            }
        };
        match s.style {
            Style::Ilots => (t.gap, t.radius) = (6.0, 10),
            Style::Plat => (t.back, t.line_height) = (t.panel, 1.35),
            Style::Zen => (t.back, t.line_height) = (t.edit, 1.75),
        }
        t
    }

    pub fn apply(&self, ctx: &egui::Context) {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.back;
        v.window_fill = self.panel;
        v.window_stroke = Stroke::new(1.0_f32, self.line);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = self.edit;
        v.faint_bg_color = self.hover;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = if self.dark { c(0x2e4a80) } else { c(0xbcd4fb) };
        v.selection.stroke = Stroke::new(1.0_f32, self.accent);
        v.text_cursor.stroke = Stroke::new(1.5_f32, self.accent);
        v.slider_trailing_fill = true;
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.line);
        w.noninteractive.fg_stroke = Stroke::new(1.0_f32, self.text);
        for (x, fill, edge) in [
            (&mut w.inactive, self.edit, self.line),
            (&mut w.hovered, self.hover, self.muted),
            (&mut w.active, self.accent_bg, self.accent),
            (&mut w.open, self.hover, self.line),
        ] {
            x.bg_fill = fill;
            x.weak_bg_fill = fill;
            x.bg_stroke = Stroke::new(1.0_f32, edge);
            x.fg_stroke = Stroke::new(1.0_f32, self.text);
            x.corner_radius = CornerRadius::same(6);
            x.expansion = 0.0;
        }
        ctx.style_mut(|s| {
            s.visuals = v;
            s.spacing.slider_width = 160.0;
            s.spacing.item_spacing = egui::vec2(6.0, 4.0);
            s.spacing.button_padding = egui::vec2(10.0, 4.0);
            s.spacing.interact_size.y = 26.0;
            s.spacing.scroll = egui::style::ScrollStyle::thin();
            s.interaction.selectable_labels = false;
            s.text_styles = [
                (egui::TextStyle::Heading, FontId::new(15.0, bold())),
                (egui::TextStyle::Body, FontId::proportional(13.0)),
                (egui::TextStyle::Button, FontId::proportional(13.0)),
                (egui::TextStyle::Small, FontId::proportional(11.5)),
                (egui::TextStyle::Monospace, FontId::monospace(12.0)),
            ]
            .into();
        });
    }
}

pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
pub fn code() -> FontFamily {
    FontFamily::Name("code".into())
}
pub fn icons() -> FontFamily {
    FontFamily::Name("icons".into())
}

/// Polices déjà présentes dans Windows ; celles d'egui servent de repli.
/// egui place les glyphes en haut d'une ligne plus haute que la police : la famille « code »
/// les redescend pour les centrer, selon l'interligne du style.
pub fn install_fonts(ctx: &egui::Context, line_height: f32) {
    let mut f = FontDefinitions::default();
    let windows = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    let user = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Microsoft/Windows/Fonts");
    let mut load = |name: &str, files: &[&str], shift: f32| {
        let tweak = egui::FontTweak { y_offset_factor: shift, ..Default::default() };
        let data = files.iter().find_map(|x| std::fs::read(user.join(x)).or_else(|_| std::fs::read(windows.join(x))).ok());
        data.map(|d| f.font_data.insert(name.into(), Arc::new(FontData::from_owned(d).tweak(tweak)))).is_some()
    };
    let ui = load("ui", &["segoeui.ttf"], 0.0);
    let semi = load("semi", &["seguisb.ttf", "segoeuib.ttf"], 0.0);
    let mono = load("mono", &["JetBrainsMono-Regular.ttf", "consola.ttf"], 0.06);
    let icon = load("icon", &["segmdl2.ttf"], 0.0);
    let base = f.families[&FontFamily::Proportional].clone();
    let with = |ok: bool, name: &str| ok.then(|| name.to_owned()).into_iter().chain(base.iter().cloned()).collect::<Vec<_>>();
    let mut mono_list = with(mono, "mono");
    mono_list.extend(f.families[&FontFamily::Monospace].clone());
    f.families.insert(FontFamily::Proportional, with(ui, "ui"));
    f.families.insert(bold(), with(semi, "semi"));
    f.families.insert(icons(), with(icon, "icon"));
    let centered = mono_list.iter().map(|name| {
        let mut d = (*f.font_data[name]).clone();
        d.tweak.y_offset_factor += ((line_height - 1.17) / 2.0).max(0.0);
        (format!("{name}-code"), Arc::new(d))
    });
    let centered: Vec<_> = centered.collect();
    f.families.insert(code(), centered.iter().map(|c| c.0.clone()).collect());
    f.font_data.extend(centered);
    f.families.insert(FontFamily::Monospace, mono_list);
    ctx.set_fonts(f);
}
