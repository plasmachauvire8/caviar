use caviar::diff::{compare, Change, Ignore};
use caviar::engine::{self, detectors, Keyword, Kind, Mapping, Options, Output, Request};
use caviar::model::{Protection, Settings, Store, Workspace};
use std::collections::HashSet;

struct Fix {
    kw: Vec<Keyword>,
    det: Vec<detectors::Detector>,
    ex: HashSet<String>,
    opt: Options,
    map: Mapping,
}
macro_rules! req {
    ($f:expr) => {
        Request { keywords: &$f.kw, detectors: &$f.det, exclusions: &$f.ex, options: &$f.opt }
    };
}
impl Fix {
    fn new() -> Self {
        Self {
            kw: vec![],
            det: detectors::builtin(),
            ex: HashSet::from(["localhost".into()]),
            opt: Options { note: false, ..Default::default() },
            map: Mapping::default(),
        }
    }
    fn kw(mut self, a: &str, b: &str) -> Self {
        self.kw.push(Keyword { find: a.into(), replace: b.into(), on: true });
        self
    }
    fn go(&mut self, t: &str) -> Output {
        engine::anonymize(t, &req!(self), &mut self.map)
    }
    fn back(&self, t: &str) -> String {
        engine::restore(t, &req!(self), &self.map).text
    }
    fn left(&mut self, t: &str) -> Vec<String> {
        let o = self.go(t);
        engine::leftovers(&o, &req!(self), &self.map).into_iter().map(|s| s.value).collect()
    }
}

const LOG: &str = "Dec 21 10:02:11 srv-prod sshd[812]: Accepted publickey for jdupont from 192.168.1.10 port 51122\n\
Dec 21 10:02:14 srv-prod kernel: DROP SRC=8.8.8.8 DST=192.168.1.20 PROTO=UDP\n\
Dec 21 10:02:15 fw01 conn 192.168.1.10.443 > 10.0.0.1.53: acme tunnel up\n\
Dec 21 10:02:16 srv-prod app: user=jdupont mail jean@acme.fr peer=8.8.8.8:8443 é€ C:\\Users\\jdupont\\x\n";

#[test]
fn round_trip_and_no_leak() {
    let mut f = Fix::new().kw("acme", "CLIENT_01").kw("srv-prod", "HOST1");
    let o = f.go(LOG);
    for secret in ["acme", "srv-prod", "jdupont", "8.8.8.8", "192.168.1.", "10.0.0.1", "jean", "fw01"] {
        assert!(!o.text.contains(secret), "{secret} reste dans\n{}", o.text);
    }
    assert!(o.text.contains(".443 >"), "port conservé");
    assert_eq!(f.back(&o.text), LOG);
    for s in &o.spans {
        assert!(LOG.is_char_boundary(s.src.start) && o.text.is_char_boundary(s.dst.end));
    }
    assert_eq!(f.go(LOG).text, o.text, "remplacements stables");
}

#[test]
fn anonymizing_twice_keeps_tokens() {
    let mut f = Fix::new().kw("acme", "CLIENT_01");
    let o = f.go(&format!("user=marie on srv-db01 mail a@b.fr https://x.fr/a mac 00:1a:2b:3c:4d:5e acme fe80::1234:1\n{LOG}"));
    assert_eq!(f.go(&o.text).text, o.text);
    // Autre session, sans correspondances : même chose.
    let mut other = Fix::new().kw("acme", "CLIENT_01");
    assert_eq!(other.go(&o.text).text, o.text);
}

/// Texte anonymisé puis modifié : seul ce qui est ajouté est remplacé, par des jetons neufs,
/// que les correspondances d'origine soient connues ou non.
#[test]
fn edited_output_keeps_its_tokens() {
    let first = Fix::new().go("user=marie on srv-db01 from 192.168.1.10 to 9.9.9.9").text;
    assert_eq!(first, "user=USER_01 on SRV_01 from ip_privee_subnet_1_10 to ip_publique_1");
    let mut f = Fix::new();
    let edited = format!("Pourquoi USER_01 échoue sur ip_publique_1 ?\n{first}\nuser=paul 10.0.0.3 8.8.4.4 http://ip_publique_1:80/x");
    let o = f.go(&edited);
    let kept = edited.replace("paul 10.0.0.3 8.8.4.4", "USER_02 ip_privee_subnet_2_3 ip_publique_2");
    assert_eq!(o.text, kept);
    assert_eq!(f.back(&o.text), edited);
}

/// Un jeton à côté d'une vraie valeur ne la cache pas.
#[test]
fn a_token_does_not_shield_its_neighbours() {
    let mut f = Fix::new().kw("user", "MOT");
    for (t, secret) in [
        ("jean.dupont@domain01.example", "dupont"),
        ("SRV_01.acme.local", "acme"),
        ("domain01.example.com", "example.com"),
        ("https://jean:motdepasse@ip_publique_1/", "motdepasse"),
        ("password=hunter2-SECRET_01", "hunter2"),
        ("srv-SRV_01 srv01", "srv01"),
    ] {
        let o = f.go(t);
        assert!(!o.text.contains(secret), "{t} -> {}", o.text);
        assert_eq!(f.back(&o.text), t);
    }
    // Un mot-clé ne coupe pas un jeton, mais s'applique partout ailleurs.
    assert_eq!(f.go("user USER_07").text, "MOT USER_07");
    // Le modèle d'un détecteur personnalisé peut ressembler aux vraies valeurs.
    let mut f = Fix::new();
    f.det.retain(|d| d.id == "server");
    f.det[0].token = "SRV{n}".into();
    assert_ne!(f.go("srv12 SRV34").text, "srv12 SRV34");
}

/// Une valeur restaurée avec les jetons qu'elle contenait.
#[test]
fn a_known_token_inside_a_new_value_is_restored() {
    let mut f = Fix::new();
    let o = f.go("sur srv-db01 ok");
    assert_eq!(o.text, "sur SRV_01 ok");
    let o = f.go("SRV_01.acme.local");
    assert_eq!(f.back(&o.text), "srv-db01.acme.local");
}

/// Deux tables mises en commun ne donnent jamais le même jeton à deux valeurs.
#[test]
fn shared_mappings_agree() {
    let (mut a, mut b) = (Fix::new(), Fix::new());
    a.go("user=marie 10.0.0.1 8.8.8.8");
    b.map.adopt(&a.map, |v| "user=paul 10.0.0.9".contains(v));
    let o = b.go("user=paul 10.0.0.9 1.1.1.1");
    assert!(b.back("USER_01") == "USER_01", "valeur d'un autre texte : pas reprise");
    a.map.adopt(&b.map, |_| true);
    assert_eq!(a.back(&o.text), "user=paul 10.0.0.9 1.1.1.1");
    assert_eq!(a.back("USER_01 ip_privee_subnet_1_1 ip_publique_1"), "marie 10.0.0.1 8.8.8.8");
}

#[test]
fn ip_rules() {
    let mut f = Fix::new();
    let o = f.go("a 192.168.1.5 b 192.168.1.9 c 9.9.9.9 d 127.0.0.1 e 255.255.255.255 f 1.2.3.4.5.6 g v1.2.3.4 h 300.1.1.1");
    let w: Vec<&str> = o.text.split(' ').collect();
    assert_eq!([w[1], w[3], w[5]], ["ip_privee_subnet_1_5", "ip_privee_subnet_1_9", "ip_publique_1"]);
    assert_eq!(&w[7..], ["127.0.0.1", "e", "255.255.255.255", "f", "1.2.3.4.5.6", "g", "v1.2.3.4", "h", "300.1.1.1"]);
    // Version d'un logiciel ; une adresse après son nom reste une adresse.
    for t in ["srv nginx 2.14.3.1: client", "Server: nginx/1.2.3.4"] {
        assert_eq!(f.go(t).text, t);
    }
    for t in ["nginx 91.170.44.203", "nginx 10.0.0.5", "mynginx 2.14.3.1", "client 2.14.3.1"] {
        assert_ne!(f.go(t).text, t);
    }
    f.opt.ip_private = false;
    assert_eq!(f.go("10.1.1.1").text, "10.1.1.1");
}

#[test]
fn ip_tokens_tell_public_from_private_networks() {
    let t = "82.81.80.80 82.81.80.79 192.168.1.1 192.168.1.2 172.16.0.1 82.81.80.80";
    let mut f = Fix::new();
    let o = f.go(t);
    assert_eq!(
        o.text,
        "ip_publique_1 ip_publique_2 ip_privee_subnet_1_1 ip_privee_subnet_1_2 ip_privee_subnet_2_1 ip_publique_1"
    );
    assert_eq!(f.back(&o.text), t);
    // Dernier octet caché : hôtes numérotés, sans confusion avec les jetons d'avant.
    f.opt.ip_keep_host = false;
    let hidden = f.go("192.168.1.77 192.168.1.1");
    assert_eq!(hidden.text, "ip_privee_subnet_3_1 ip_privee_subnet_3_2");
    assert_eq!(f.back(&format!("{} {}", o.text, hidden.text)), format!("{t} 192.168.1.77 192.168.1.1"));
    // Collés à autre chose ; une adresse dans une URL ne prend pas de numéro.
    let t = "sauvegarde_10.0.0.5_8080 http://7.7.7.7/x 6.6.6.6.443";
    let o = f.go(t);
    assert!(o.text.ends_with("ip_publique_3.443"), "{}", o.text);
    assert_eq!(f.back(&o.text), t);
    f.opt.ip_special = true;
    assert_eq!(f.go("127.0.0.1").text, "ip_speciale_1");
}

#[test]
fn many_networks_stay_reversible() {
    let mut f = Fix::new();
    let t: String = (0..256).map(|i| format!("192.168.{i}.7\n")).collect();
    let o = f.go(&t);
    assert_eq!(f.back(&o.text), t);
}

#[test]
fn larger_detection_absorbs_keyword() {
    let mut f = Fix::new().kw("acme", "CLIENT");
    let o = f.go("contact jean.dupont@acme.com fin");
    assert_eq!(o.text, "contact user01@mail.example fin");
    assert_eq!(f.back(&o.text), "contact jean.dupont@acme.com fin");
}

#[test]
fn every_builtin_detects() {
    let cases = [
        ("email", "a.b@c.fr"),
        ("url", "https://a.b/c?d=1"),
        ("secret", "password=hunter22"),
        ("secret", "Authorization: Bearer abcdefgh12345"),
        ("ipv6", "from fe80::1a2b:3c4d x"),
        ("mac", "00:1A:2b:3c:4d:5e"),
        ("mac", "001a.2b3c.4d5e"),
        ("sid", "S-1-5-21-111-222-333-1001"),
        ("home", "/home/marie/x"),
        ("server", "sur srv-db01 ok"),
        ("server", "2026-12-21T10:00:00Z zeus ok"),
        ("user", "Failed password for invalid user bob from x"),
        ("user", "CORP\\marie"),
        ("domain", "intranet.acme.local"),
        ("phone", "+33 6 12 34 56 78"),
        ("phone", "06 12 34 56 78"),
        ("iban", "FR14 2004 1010 0505 0001 3M02 606"),
        ("rib", "20041 01005 0500013M026 06"),
        ("card", "4111 1111 1111 1111"),
        ("nir", "x;291067510804227;y"),
        ("nir", "2 91 06 75 108 042 27"),
        ("nir", "1 85 05 2A 004 123 56"),
    ];
    let only = |id: &str| {
        let mut f = Fix::new();
        f.det.retain(|d| d.id == id);
        f.opt.ip = false;
        f
    };
    for (id, text) in cases {
        let mut f = only(id);
        let o = f.go(text);
        assert_eq!(o.count(Kind::Detection), 1, "{id} : {text} -> {}", o.text);
        assert_eq!(f.back(&o.text), text);
    }
    let refused = [
        ("card", "4111 1111 1111 1112"),
        ("nir", "291067510804228"),
        ("iban", "FR14 2004 1010 0505 0001 3M02 607"),
        ("user", "user=root"),
        ("ipv6", "10:02:11"),
    ];
    for (id, text) in refused {
        assert_eq!(only(id).go(text).text, text);
    }
}

/// Un fichier de réglages locaux n'est pas un domaine ; un hôte en .local le reste.
#[test]
fn local_config_file_is_not_a_domain() {
    let mut f = Fix::new();
    f.det.retain(|d| d.id == "domain");
    for t in ["876 ./.claude/settings.local.json", "CLAUDE.local.md", "voir docker-compose.local.yml."] {
        assert_eq!(f.go(t).text, t);
    }
    for t in ["serveur.local", "settings.local", "acme.local.json", "dc1.corp.local.log", "settings.local.json.acme.fr"] {
        assert_ne!(f.go(t).text, t, "{t}");
    }
}

#[test]
fn exclusions_note_strict_suspects() {
    let mut f = Fix::new();
    f.ex.insert("srv-ok1".into());
    assert_eq!(f.go("srv-ok1 up").text, "srv-ok1 up");
    let t = "peer zeus asked box42x now";
    assert_eq!(f.left(t).len(), 2);
    f.opt.strict = true;
    f.opt.note = true;
    let o = f.go(t);
    assert!(o.text.starts_with("peer NOM_01 asked NOM_02 now\n\n---\nNOTE"), "{}", o.text);
    assert_eq!(f.back(&o.text), t);
    assert!(f.left(t).is_empty());
}

#[test]
fn keyword_replacements_longest_first() {
    let f = Fix::new().kw("aaa", "C_1").kw("bbb", "C_10");
    assert_eq!(f.back("C_10 C_1"), "bbb aaa");
}

#[test]
fn diff_blocks_and_apply() {
    let (a, b) = ("un\ndeux\ntrois\nquatre\n", "un\nDEUX\nquatre\ncinq");
    let d = compare(a, b, Ignore::default());
    assert_eq!(d.blocks.len(), 2);
    assert_eq!((d.blocks[0].change, d.blocks[0].left.clone(), d.blocks[0].right.clone()), (Change::Modified, 1..3, 1..2));
    assert_eq!(d.blocks[1].change, Change::Added);
    assert_eq!(d.project(3.0, true), 2.0);
    // Tout recopier dans un sens rend les textes identiques, à la fin de ligne près.
    for to_right in [true, false] {
        let (mut l, mut r) = (a.to_string(), b.to_string());
        for _ in 0..2 {
            let t = compare(&l, &r, Ignore::default()).apply(0, to_right, &l, &r);
            if to_right { r = t } else { l = t }
        }
        assert_eq!(l.trim_end(), r.trim_end());
    }
    assert!(compare("A b\n", "ab", Ignore { spaces: true, case: true, times: false }).blocks.is_empty());
    let ig = Ignore { times: true, ..Default::default() };
    assert!(compare("Dec 21 10:02:11 x", "Dec 22 11:00:00 x", ig).blocks.is_empty());
}

#[test]
fn vault_never_writes_clear_secrets() {
    let dir = std::env::temp_dir().join(format!("caviar-test-{}", std::process::id()));
    let path = dir.join("caviar.json");
    let mut l = Store::load_from(path.clone());
    assert_eq!(l.store.protection(&l.settings, &l.workspaces), Protection::NotNeeded);
    let mut w = Workspace::new("Client Z");
    w.keywords.push(Keyword { find: "motsecret".into(), replace: "X".into(), on: true });
    let ws = vec![w];
    let mut st = Settings::default();
    st.exclusions.push("exclusecret".into());
    assert_eq!(l.store.protection(&l.settings, &ws), Protection::NeedsPin);
    let clean = || {
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("motsecret") && !raw.contains("Client Z") && !raw.contains("exclusecret"));
    };
    l.store.save(&st, &ws, 0).unwrap();
    clean();
    l.store.set_pin("", "123456").unwrap();
    l.store.save(&st, &ws, 0).unwrap();
    clean();

    drop(l);
    let mut l = Store::load_from(path.clone());
    assert!(l.store.is_locked());
    assert!(l.store.unlock("0000", &mut l.settings).is_err());
    // Fermé : enregistrer ne doit pas perdre le coffre.
    l.store.save(&l.settings, &l.workspaces, 0).unwrap();
    drop(l);
    let mut l = Store::load_from(path.clone());
    let ws = l.store.unlock("123456", &mut l.settings).unwrap().workspaces;
    assert_eq!((ws[0].name.as_str(), ws[0].keywords[0].find.as_str()), ("Client Z", "motsecret"));
    assert!(l.settings.exclusions.contains(&"exclusecret".into()));
    drop(l);
    std::fs::remove_dir_all(dir).unwrap();
}

fn scratch(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("caviar-{name}-{}", std::process::id())).join("caviar.json")
}

#[test]
fn locking_keeps_the_session_encrypted() {
    let path = scratch("lock");
    let mut l = Store::load_from(path.clone());
    let mut w = Workspace::new("Client Z");
    (w.left, w.right) = ("texte clair".into(), "texte masqué".into());
    w.push_history("ancien", true);
    let mut st = Settings::default();
    st.exclusions.push("exclusecret".into());
    assert!(l.store.lock(&mut st, std::slice::from_ref(&w), 0, vec![]).is_err(), "sans PIN, pas de verrou");
    l.store.set_pin("", "123456").unwrap();
    l.store.lock(&mut st, &[w], 0, vec!["comparé".into()]).unwrap();
    assert_eq!(st.exclusions, ["localhost"]);
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains("texte") && !raw.contains("exclusecret"));
    assert!(l.store.set_pin("", "654321").is_err(), "pas de nouveau PIN coffre fermé");
    assert!(l.store.unlock("000000", &mut st).is_err());
    let u = l.store.unlock("123456", &mut st).unwrap();
    assert_eq!((u.workspaces[0].left.as_str(), u.workspaces[0].history.len()), ("texte clair", 1));
    assert_eq!(u.extra.unwrap(), ["comparé"]);
    assert!(st.exclusions.contains(&"exclusecret".into()));
    // Changer de PIN demande l'actuel.
    assert!(l.store.set_pin("mauvais", "654321").is_err());
    l.store.set_pin("123456", "654321").unwrap();
    l.store.save(&st, &u.workspaces, 0).unwrap();
    drop(l);
    // Ni textes ni historique sur le disque : ils n'étaient pas à mémoriser.
    let mut l = Store::load_from(path.clone());
    assert!(l.store.unlock("123456", &mut st).is_err());
    let u = l.store.unlock("654321", &mut st).unwrap();
    assert!(u.workspaces[0].left.is_empty() && u.workspaces[0].history.is_empty() && u.extra.is_none());
    drop(l);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn never_overwrites_a_file_it_could_not_read() {
    let path = scratch("damaged");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{ \"vault\": \xff abime").unwrap();
    let first = Store::load_from(path.clone());
    assert!(first.warning.is_some());
    first.store.save(&first.settings, &first.workspaces, 0).unwrap();
    let kept = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten();
    assert!(kept.into_iter().any(|f| f.file_name().to_string_lossy().contains("illisible")));

    // Une seconde fenêtre n'écrit rien tant que la première est ouverte.
    let mut st = Settings { font_size: 20.0, ..Default::default() };
    let second = Store::load_from(path.clone());
    assert!(!second.store.is_writable());
    second.store.save(&st, &second.workspaces, 0).unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains("20.0"));
    drop((first, second));
    st = Store::load_from(path.clone()).settings;
    assert_eq!(st.lock_after, 15);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

/// Un octet modifié n'importe où dans le coffre doit empêcher l'ouverture.
#[test]
fn tampered_vault_is_refused() {
    use caviar::vault::Key;
    let k = Key::new("une phrase").unwrap();
    let (a, b) = (k.seal(b"secret").unwrap(), k.seal(b"secret").unwrap());
    assert_ne!(a, b, "nonce différent à chaque fois");
    assert!(k.matches("une phrase") && !k.matches("une phrasE"));
    let mut v = serde_json::to_value(&a).unwrap();
    let data = v["data"].as_str().unwrap().to_owned();
    for at in [data.len() / 4, data.len() / 2, data.len() * 3 / 4] {
        let mut d = data.clone().into_bytes();
        d[at] = if d[at] == b'A' { b'B' } else { b'A' };
        v["data"] = String::from_utf8(d).unwrap().into();
        let s: caviar::vault::Sealed = serde_json::from_value(v.clone()).unwrap();
        assert!(s.open("une phrase").is_err());
    }
    assert!(a.open("une phrase").is_ok_and(|(_, p)| *p == b"secret"));
}

/// `cargo test --release -- --ignored --nocapture`
#[test]
#[ignore]
fn speed() {
    let big = LOG.repeat(3000);
    let mut f = Fix::new().kw("acme", "CLIENT_01");
    let t = std::time::Instant::now();
    let o = f.go(&big);
    println!("{} Ko, {} remplacements : {:?}", big.len() / 1024, o.spans.len(), t.elapsed());
    let t = std::time::Instant::now();
    f.left(&big);
    println!("avec restes : {:?}", t.elapsed());
    let t = std::time::Instant::now();
    let d = compare(&big, &o.text, Ignore::default());
    println!("comparaison, {} blocs : {:?}", d.blocks.len(), t.elapsed());
}

/// Coût de chaque détecteur sur 1 Mo.
#[test]
#[ignore]
fn speed_by_detector() {
    let big = LOG.repeat(3000);
    for d in detectors::builtin() {
        let rx = detectors::compile(&d.pattern).unwrap();
        let t = std::time::Instant::now();
        let n = rx.captures_iter(&big).flatten().count();
        println!("Ko {} : {n} en {:?}", d.id, t.elapsed());
    }
}
