//! Passerelle IA : caviar-proxy.exe, placé à côté de Caviar, lancé par lui et piloté par
//! son entrée standard. Caviar reste sans code réseau : c'est le proxy qui écoute, sur
//! cette machine seulement. Fermer Caviar ferme l'entrée standard, donc le proxy.
use crate::engine::detectors::StoredDetector;
use crate::engine::{Keyword, Options};
use crate::lang::tr;
use crate::model::AiSettings;
use crate::trf;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// Réglages envoyés au proxy, une ligne JSON à chaque changement.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    /// Faux : coffre fermé, les listes manquent ; le proxy refuse tout.
    pub ready: bool,
    /// Vrai : requêtes anonymisées, réponses restaurées. Faux : tout passe tel quel.
    pub anonymize: bool,
    pub allow_binary: bool,
    pub keywords: Vec<Keyword>,
    pub detectors: Vec<StoredDetector>,
    pub options: Options,
    pub exclusions: Vec<String>,
    /// Analyse de chaque requête par un modèle, en plus des listes.
    pub ai: Option<AiSettings>,
}

/// caviar-proxy.exe à côté du programme, seul emplacement accepté : jamais le PATH.
pub fn program() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.parent()?.join("caviar-proxy.exe");
    exe.is_file().then_some(exe)
}

pub struct Process {
    child: Child,
    stdin: ChildStdin,
    last: String,
    pub port: u16,
}

impl Process {
    /// `on_line` reçoit chaque ligne du journal du proxy, puis `None` quand il s'arrête.
    pub fn start(program: &Path, port: u16, lang: &str, on_line: impl Fn(Option<String>) + Send + 'static) -> Result<Self, String> {
        let mut cmd = Command::new(program);
        cmd.args(["--control", "--port", &port.to_string()]);
        if !lang.is_empty() {
            cmd.args(["--lang", lang]);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| trf!("passerelle impossible à lancer : {e}", e = e))?;
        let stdin = child.stdin.take().expect("entrée en tube");
        let stderr = child.stderr.take().expect("journal en tube");
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                on_line(Some(line));
            }
            on_line(None);
        });
        Ok(Self { child, stdin, last: String::new(), port })
    }

    /// Envoie les réglages s'ils ont changé.
    pub fn send(&mut self, c: &Control) -> Result<(), String> {
        let line = serde_json::to_string(c).map_err(|e| e.to_string())?;
        if line == self.last {
            return Ok(());
        }
        writeln!(self.stdin, "{line}").and_then(|_| self.stdin.flush()).map_err(|_| tr("passerelle arrêtée").to_owned())?;
        self.last = line;
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
