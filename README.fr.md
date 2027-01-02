<img src="assets/caviar.png" width="72" alt="">

# Caviar

Anonymise journaux et textes avant de les envoyer à une IA, un support ou un forum, puis restaure la réponse. Tout se passe sur le poste, sauf ce que vous allumez : la [passerelle IA](#passerelle-ia) transmet aux fournisseurs d'IA les requêtes déjà anonymisées.

[English](README.md) · **Français**

![Mode Anonymisation](docs/fr/anonymisation.png)

## Télécharger

[Dernière version](https://github.com/plasmachauvire8/caviar/releases/latest) : un seul fichier, `Caviar.exe`, sans installation (Windows 10 et 11, 64 bits).

L'exécutable n'est pas signé : Windows SmartScreen peut afficher un avertissement. L'empreinte SHA-256 est donnée avec chaque version.
Voir la politique de signature : [Code signing policy](CODE_SIGNING.md).

La version contient aussi `caviar-cli.exe` (ligne de commande).

**[Installation pas à pas, analyse IA et passerelle IA](docs/INSTALLATION.fr.md)** : premier lancement, modèle, configuration de Claude Code, Codex et des autres outils, dépannage, désinstallation.

## Ce qu'il fait

- **Remplacements cohérents et réversibles** : `srv-db01` devient toujours `SRV_01`. La réponse collée à droite retrouve ses vraies valeurs à gauche.
- **Adresses IPv4** : des noms lisibles qui gardent la logique du réseau : `ip_publique_1`, `ip_privee_subnet_1_20` (réseau /24 n° 1, machine 20). Deux machines du même réseau privé le restent.
- **15 détections** : email, URL, secret, IPv6, MAC, SID, dossier utilisateur, serveur, compte, domaine, téléphone, IBAN, RIB, carte bancaire, numéro de sécurité sociale. Vos propres expressions régulières s'y ajoutent.
- **À vérifier** : les éléments restés en clair qui ressemblent à des noms sont signalés.
- **Comparaison** : deux textes côte à côte, blocs reliés, mots changés surlignés, recopie d'un bloc d'un côté à l'autre.
- **Édition à plusieurs curseurs** : bouton du milieu + glisser, ou `Alt` + clic.
- **Espaces de travail** séparés, par client ou par projet.
- **Listes partageables** : exporter les mots-clés et motifs personnalisés d'un espace dans un fichier JSON, les importer ailleurs (fusion sans doublon). Ce fichier **n'est pas chiffré**.
- **Interface en français et en anglais**, extensible par un simple fichier.

![Mode Comparaison](docs/fr/comparaison.png)

Les détections reposent sur des motifs : elles peuvent manquer une valeur. Relisez le résultat avant de le partager.

## Raccourcis

| Touches | Action |
| --- | --- |
| `Ctrl+Entrée` | Anonymiser et copier |
| `Ctrl+Maj+Entrée` | Restaurer et copier |
| `Ctrl+F` | Rechercher dans les deux textes (`Entrée`, `Maj+Entrée` : suivant, précédent ; `Échap` : fermer) |
| `Ctrl+1`, `Ctrl+2` | Anonymisation, Comparaison |
| `Alt+1` à `Alt+4` | Mots-clés, Règles, Correspondances, Historique |
| `F7`, `Maj+F7` | Différence suivante, précédente |
| `Ctrl+L` | Verrouiller le coffre |

## Ligne de commande

`caviar-cli.exe` traite des fichiers en lot avec le même moteur. Il ne lit jamais le coffre et ne demande jamais de PIN.

```powershell
caviar-cli anonymize --lists listes.json --map session.map --output sortie app.log sshd.log
caviar-cli restore --lists listes.json --map session.map --output retour reponse.txt
```

- `--lists` reçoit un fichier créé par « Exporter les listes… » ; sans lui, seules les détections intégrées s'appliquent.
- `--map` garde les correspondances d'une exécution à l'autre, chiffrées pour votre compte Windows. Exigé pour restaurer.
- Sans fichier, lecture de l'entrée standard et écriture sur la sortie standard.
- Un fichier existant n'est remplacé qu'avec `--force`, jamais l'original. La sortie est en UTF-8.

Toutes les options : `caviar-cli --help`.

## Passerelle IA

Mise en service : [guide pas à pas](docs/INSTALLATION.fr.md#3-configurer-la-passerelle-ia).

Caviar se place entre un outil d'IA (Claude Code, Codex…) et son fournisseur : il anonymise chaque requête avant qu'elle parte et restaure la réponse, en flux compris. La passerelle écoute sur `127.0.0.1:8484` dès que Caviar est lancé ; l'interrupteur « Passerelle IA », en haut à droite, choisit ce qu'elle fait :

- **allumé** : requêtes anonymisées avec les listes de l'espace actif (et les noms trouvés par l'analyse IA, si elle est allumée), réponses restaurées ;
- **éteint** : tout passe tel quel, à l'aller comme au retour.

« Configurer les outils », en haut à droite : un bouton et un état (OK ou KO) pour Claude Code en ligne de commande (`ANTHROPIC_BASE_URL` dans son `settings.json`), Codex (`config.toml`) et Claude Code dans l'application de bureau (hooks). Copie de chaque fichier d'origine gardée. Pour les autres outils :

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

- `/v1/messages` d'Anthropic, `/v1/chat/completions` et `/v1/responses` d'OpenAI (Codex compris) ; les autres adresses sont refusées, pour que rien ne passe sans être examiné.
- Écoute sur `127.0.0.1` seulement, refuse les requêtes venant d'une page web. Les clés d'API sont transmises, jamais enregistrées.
- **Projets à anonymiser** (Réglages, « Passerelle IA ») : liste vide, tout est anonymisé. Sinon, seules les requêtes de ces dossiers (et de leurs sous-dossiers) le sont, d'après le dossier de travail qu'annoncent Claude Code et Codex ; une requête d'un autre dossier passe telle quelle, une requête qui n'en annonce aucun reste anonymisée.
- **Projets à exclure** (même endroit) : ces dossiers et leurs sous-dossiers passent tels quels, même s'ils sont sous un projet à anonymiser. Première liste vide et exclusions remplies : tout est anonymisé, sauf elles.
- **Seulement les messages et les résultats d'outils** (Réglages, « Passerelle IA », allumé par défaut ; `--messages-only` en ligne de commande) : sont anonymisés vos messages, le texte des réponses déjà données et ce que les commandes renvoient au modèle ; les réponses sont restaurées. Le modèle retrouve ses commandes exactement comme il les a écrites. S'il y a mis un remplaçant (`PROJET_01`), la vraie valeur y est remise pour l'exécution sur le poste, et le remplaçant dans la conversation renvoyée. Les consignes de l'outil et ses définitions d'outils partent **en clair** (dossier de travail, nom d'utilisateur, état git), de même que les consignes que Claude Code joint aux messages (`CLAUDE.md`, mémoire) ; les fichiers mentionnés (`@fichier`) restent anonymisés. Une commande que Caviar ne reconnaît pas (il a été relancé depuis) est anonymisée comme le reste.
- Coffre fermé au lancement : tout est refusé jusqu'à son ouverture. Refermé ensuite, les listes déjà données restent en service.
- Les requêtes contenant des images ou des fichiers sont refusées, sauf réglage contraire (ils partent alors tels quels).
- Caviar fermé, les outils ne joignent plus leur fournisseur : fermer la fenêtre le garde en arrière-plan, dans la zone de notification (« Quitter » dans son menu l'arrête), et il peut se lancer à l'ouverture de session (Réglages, « Démarrage »).

**La détection repose sur des motifs : une valeur manquée part en clair.** Ajoutez vos mots sensibles aux mots-clés, allumez l'analyse IA, ou « Remplacer aussi les éléments à vérifier ».

### Historique des échanges

Panneau « Historique », onglet « Échanges IA » : ce qui a transité par la passerelle, les hooks et les raccourcis, dans les deux sens. Un clic montre côte à côte le texte reçu et sa version anonymisée (vers le modèle), ou le texte du modèle et sa version restaurée ; sous la liste, « Repéré par » donne pour chaque valeur ce qui l'a repérée : détection, mot-clé, adresse IP ou analyse IA (modèle, catégorie, confiance).

- Un outil renvoie toute la conversation à chaque tour : seuls les textes nouveaux sont notés. Les définitions d'outils ne le sont pas.
- Ce qui passe tel quel (passerelle éteinte, autre projet) n'y figure pas.
- En mémoire seulement, 200 échanges au plus, perdus quand Caviar s'arrête ; masqués tant que le coffre est fermé.
- Application de bureau : les réponses affichées ne passent pas par Caviar, seules les entrées des outils locaux apparaissent dans le sens du retour.

Sans l'interface : `caviar-cli proxy --lists listes.json [--ai]`.

### Application de bureau Claude : onglet Code

L'application de bureau ignore `ANTHROPIC_BASE_URL`. Sans clé d'API ni changement de compte, des hooks (« Configurer les outils », « Configurer pour Claude Code (Desktop) ») font passer par Caviar ce que Claude lit et écrit :

- résultats d'outils (fichiers lus, sorties de commandes, recherches…) anonymisés avant que le modèle les lise ;
- entrées des outils locaux (commandes, fichiers écrits) restaurées avant d'agir sur le poste ; celles des outils réseau (recherche web, serveurs MCP) gardent les remplaçants ;
- message tapé ou collé : **Ctrl+Alt+A** l'anonymise sur place avant l'envoi ; un message envoyé sans l'être est bloqué, et sa version anonymisée est mise dans le presse-papiers ;
- réponses affichées avec les remplaçants : **Ctrl+Alt+R** sur une sélection la restaure dans le presse-papiers ; un réglage, éteint par défaut, affiche directement les vraies valeurs.

Caviar fermé ou coffre verrouillé : outils refusés, messages bloqués, rien ne passe en clair. Les fichiers joints avec `@` et le contenu de `CLAUDE.md` n'empruntent pas les outils : ils ne sont pas anonymisés.

### Application de bureau Claude : discussions

Les discussions vont droit à claude.ai, sans hook ni passerelle possible. Caviar agit donc sur le champ de saisie (Réglages, « Passerelle IA », « Anonymiser aussi les discussions de l'application Claude », allumé par défaut ; sans effet si l'anonymisation de la passerelle est éteinte) :

- **Entrée** ou clic sur **Envoyer** : le message est anonymisé sur place, puis envoyé ;
- **Ctrl+V** : c'est la version anonymisée qui est collée, long texte transformé en pièce jointe compris ; le presse-papiers est rendu ensuite ;
- coffre fermé, analyse IA en échec ou champ illisible : rien n'est envoyé, un son le signale ;
- réponses affichées avec les remplaçants : **Ctrl+Alt+R** sur une sélection ;
- pour lire le champ, Caviar le copie : une image dans le presse-papiers est perdue à l'envoi, et l'historique du presse-papiers de Windows (Win+V), s'il est activé, garde le texte d'origine ;
- les messages figurent dans l'historique, « Échanges IA ».

**Non protégés** : fichiers et images joints, texte collé par le menu du clic droit s'il devient une pièce jointe, dictée et mode vocal, modification d'un message déjà envoyé (Ctrl+Alt+A y marche), envoi au clavier depuis le bouton, claude.ai dans un navigateur. Caviar fermé, rien n'est retenu : tout part en clair. La liste des projets ne s'applique pas aux discussions.

## Analyse IA

Activation : [guide pas à pas](docs/INSTALLATION.fr.md#2-activer-lanalyse-ia).

L'interrupteur « Analyse IA » cherche les noms qu'aucun motif ne décrit : personnes, organisations, lieux, projets, machines, comptes. Le texte d'origine est analysé peu après chaque changement ; les noms trouvés et restés en clair s'ajoutent au volet « À vérifier ». Les requêtes de la passerelle sont analysées aussi, et chaque texte une seule fois. Le modèle ne réécrit rien : ses trouvailles deviennent des mots-clés.

Le modèle se choisit dans les réglages :

- **GLiNER** (par défaut) : [GLiNER](https://huggingface.co/urchade/gliner_multi-v2.1) (multilingue, licence Apache 2.0) sur le processeur, ni carte graphique, ni serveur, ni réseau. Son dossier (`model.onnx`, `tokenizer.json`, `onnxruntime.dll`, environ 600 Mo) se place à côté du programme sous le nom `gliner`, ou dans `%LOCALAPPDATA%\Caviar\gliner`. Il se télécharge prêt à l'emploi : [`caviar-gliner-multi-v2.1.zip`](https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip) (485 Mo, SHA-256 `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779`), à décompresser tel quel, licences comprises. Le script [`modele/preparer.py`](modele/preparer.py) le refait à l'identique depuis Hugging Face. `onnxruntime.dll` demande le redistribuable Visual C++, souvent déjà présent.
- **Ollama** ou **format OpenAI** (LM Studio, vLLM, llama.cpp…) : un modèle de conversation, utile avec une carte graphique. Une adresse sur une autre machine est admise : le texte d'origine y part alors en clair, à réserver à un serveur de confiance. Les modèles distants d'Ollama sont refusés.

Sur un processeur à 4 cœurs, GLiNER prend environ 2 s pour un court texte, chargement compris, et 20 s pour un journal de 100 Ko. Une ligne qui ne diffère d'une autre que par des nombres (heure, PID, port, adresse IP) n'est lue qu'une fois.

- Les comptes système (`root`…) sont écartés.
- Un modèle peut oublier un nom ou en signaler un de trop : relire reste nécessaire.
- En ligne de commande : `caviar-cli ia compte-rendu.txt > listes.json` (le fichier contient les valeurs en clair, à supprimer après usage).

## Sécurité

- Les textes restent en mémoire, sauf si vous activez la conservation de l'historique.
- Mots-clés, noms d'espaces, exclusions et correspondances ne sont enregistrés que dans un coffre chiffré : Argon2id sur le PIN, XChaCha20-Poly1305, puis DPAPI (compte Windows).
- Le coffre se verrouille après 15 minutes d'inactivité (réglable, 0 = jamais).
- Les copies sont exclues de l'historique du presse-papiers et de sa synchronisation.

Limites à connaître :

- Un programme lancé sous votre compte Windows peut copier le coffre et essayer des PIN sans être ralenti par l'application. Préférez une phrase à un code court.
- Coffre ouvert, les données sont en clair dans la mémoire du programme.
- Un PIN oublié n'est pas récupérable.

La configuration est dans `%APPDATA%\Caviar\caviar.json`, ou à côté de `Caviar.exe` si un fichier `caviar.json` s'y trouve déjà.

## Essayer avec des données fictives

```powershell
cargo build --release
cargo run --release --example espace_test -- dist
copy target\release\caviar.exe dist\Caviar.exe
```

**PIN de l'espace de test : `caviar`.** Il est public et ne protège que des données inventées : ne le réutilisez pas pour un vrai coffre.

L'espace « Test » contient quatre mots-clés, un motif personnalisé et trois textes dans l'historique (`Alt+4`). Les fichiers de `exemples/` servent aussi au mode Comparaison : glissez-y `config-avant.txt` et `config-apres.txt` ensemble. Un coffre étant lié au compte Windows qui l'a créé, cet espace se génère sur chaque poste.

## Ajouter une langue

1. Copier `lang/en.json` sous le code de la langue, par exemple `lang/de.json`.
2. Traduire les valeurs, jamais les clés, et garder les `{nom}` tels quels. `_name` est le nom affiché dans les réglages ; `_zero` vaut `plural` ou `singular` selon l'accord après zéro.
3. Pour l'essayer sans compiler, placer le fichier dans un dossier `lang` à côté de `Caviar.exe`, puis relancer.
4. Pour l'intégrer à l'application, proposer une *pull request* : le fichier est pris en compte à la compilation.

Un texte absent s'affiche en anglais. Les écritures que la police Segoe UI ne couvre pas (chinois, japonais, coréen) demanderaient une police supplémentaire.

## Compiler

Rust stable et les outils de compilation Visual C++ :

```powershell
cargo build --release
cargo test
```

Les résultats sont `target\release\caviar.exe` et `target\release\caviar-cli.exe`.

## Licence

[MIT](LICENSE) © Romain Chauviré
