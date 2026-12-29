# Installer et configurer Caviar

[English](INSTALLATION.md) · **Français** · [Retour au README](../README.fr.md)

1. [Installer Caviar](#1-installer-caviar)
2. [Activer l'analyse IA](#2-activer-lanalyse-ia) (facultatif)
3. [Configurer la passerelle IA](#3-configurer-la-passerelle-ia) (facultatif)
4. [Dépannage](#4-dépannage)
5. [Mettre à jour, désinstaller](#5-mettre-à-jour-désinstaller)

L'analyse IA et la passerelle sont indépendantes : l'une fonctionne sans l'autre. Ensemble, l'analyse cherche aussi les noms dans chaque requête de la passerelle.

## 1. Installer Caviar

Il faut Windows 10 ou 11, 64 bits. Aucun droit d'administrateur n'est nécessaire.

> Les parties 2 et 3 demandent la version 0.7.0 ou une plus récente. `caviar-ia.exe`, fourni avec la 0.6.0, ne sert plus : l'analyse est intégrée à `Caviar.exe`, et à `caviar-cli ia` en ligne de commande.

### Avec une version publiée

1. Créer un dossier définitif, par exemple `C:\Outils\Caviar`. Le démarrage avec Windows et les hooks retiennent cet emplacement : ne plus le déplacer ensuite.
2. Depuis la [dernière version](https://github.com/plasmachauvire8/caviar/releases/latest), y télécharger `Caviar.exe` et `caviar-cli.exe`. Le second, facultatif, sert à la ligne de commande.
3. Comparer les empreintes à celles de la page de la version :

   ```powershell
   Get-FileHash C:\Outils\Caviar\*.exe -Algorithm SHA256
   ```

4. Lancer `Caviar.exe`. Le programme n'est pas signé : si SmartScreen s'affiche et que l'empreinte est bonne, « Informations complémentaires », puis « Exécuter quand même ».

### Compiler depuis les sources

Il faut Git, Rust stable et les outils de compilation Visual C++.

```powershell
git clone https://github.com/plasmachauvire8/caviar.git
```

```powershell
cd caviar
```

```powershell
cargo build --release
```

Copier ensuite `target\release\caviar.exe` et `target\release\caviar-cli.exe` dans le dossier définitif.

### Premier lancement

1. En bas de la fenêtre, cliquer sur « Listes non enregistrées · définir un PIN » et choisir une phrase d'au moins 6 caractères. Sans PIN, mots-clés, espaces et exclusions sont perdus à la fermeture. **Un PIN oublié n'est pas récupérable.**
2. Ajouter vos noms sensibles (clients, projets, machines) dans le panneau « Mots-clés » (`Alt+1`).
3. Vérifier : coller un texte à gauche, le résultat anonymisé apparaît à droite.
4. Pour la passerelle, ouvrir Réglages (`Ctrl+,`), « Démarrage » :
   - « Démarrer avec Windows (en arrière-plan) » ;
   - « Fermer la fenêtre garde Caviar ouvert (zone de notification) », allumé par défaut.

Après chaque démarrage, le coffre est fermé : l'ouvrir avec le PIN. Jusque-là, la passerelle refuse toutes les requêtes.

## 2. Activer l'analyse IA

Un modèle cherche les noms qu'aucun motif ne décrit : personnes, organisations, lieux, projets, machines, comptes. Choisir **un** des trois moteurs.

| Moteur | Pour qui | Où va le texte d'origine |
| --- | --- | --- |
| **GLiNER** (par défaut) | Tout poste, sans carte graphique | Reste sur le poste |
| **Ollama** | Poste ou serveur avec carte graphique | Au serveur indiqué |
| **Format OpenAI** | LM Studio, vLLM, llama.cpp… | Au serveur indiqué |

### GLiNER

1. Télécharger le modèle (485 Mo) :

   ```powershell
   curl.exe -L -o "$env:TEMP\caviar-gliner.zip" https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip
   ```

2. Vérifier son empreinte, qui doit être `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779` :

   ```powershell
   Get-FileHash "$env:TEMP\caviar-gliner.zip" -Algorithm SHA256
   ```

3. Décompresser ; l'archive contient déjà le dossier `gliner` :

   ```powershell
   Expand-Archive "$env:TEMP\caviar-gliner.zip" "$env:LOCALAPPDATA\Caviar"
   ```

4. Contrôler que `model.onnx`, `tokenizer.json` et `onnxruntime.dll` sont bien là :

   ```powershell
   dir "$env:LOCALAPPDATA\Caviar\gliner"
   ```

5. Dans Caviar, Réglages, « Analyse IA » : modèle « GLiNER », « Dossier » laissé vide.

Autres emplacements possibles : un dossier `gliner` à côté de `Caviar.exe` (usage portable, prioritaire), ou tout autre dossier indiqué dans « Dossier ».

`onnxruntime.dll` demande le [redistribuable Visual C++ x64](https://aka.ms/vs/17/release/vc_redist.x64.exe), souvent déjà présent ; son installation demande les droits d'administrateur.

« Confiance minimale » vaut 0,25. La baisser trouve plus de noms, avec plus d'erreurs ; la monter fait l'inverse.

### Ollama

1. Installer [Ollama](https://ollama.com), puis télécharger un modèle :

   ```powershell
   ollama pull qwen2.5:7b-instruct
   ```

2. Réglages, « Analyse IA » : modèle « Ollama », adresse `http://127.0.0.1:11434`, modèle `qwen2.5:7b-instruct`.

Sans carte graphique, préférer GLiNER : ce modèle y est très lent. Les modèles qu'Ollama relaie vers ses serveurs sont refusés.

### Format OpenAI

1. Démarrer le serveur local et y charger un modèle. Il doit accepter les réponses à schéma JSON (`response_format` de type `json_schema`).
2. Réglages, « Analyse IA » : modèle « Format OpenAI », adresse du serveur (`http://127.0.0.1:1234/v1` pour LM Studio), nom exact du modèle. Caviar n'envoie pas de clé d'API.

> **Serveur sur une autre machine** : le texte d'origine y part en clair, avant toute anonymisation. À réserver à un serveur de confiance, de préférence en `https://`.

### Allumer et vérifier

1. Allumer l'interrupteur « Analyse IA », en haut à droite.
2. Coller à gauche un texte d'essai, par exemple : `Camille Durand a rejoint le projet Atlas chez Nordwind à Lausanne.`
3. Après quelques secondes, la barre d'état annonce le nombre d'éléments « à vérifier ». Le volet « À vérifier » les liste ; les ajouter aux mots-clés un par un, ou avec « Tout ajouter ».

Dans la fenêtre, les noms trouvés sont **proposés** : ils restent en clair tant qu'ils ne sont pas ajoutés. Dans la passerelle, ils sont remplacés d'office.

## 3. Configurer la passerelle IA

La passerelle écoute sur `http://127.0.0.1:8484` tant que Caviar est lancé. Trois façons d'y relier un outil :

| Outil | Méthode |
| --- | --- |
| Claude Code en terminal ou dans VS Code | [`ANTHROPIC_BASE_URL`](#claude-code-terminal-et-vs-code) |
| Application de bureau Claude | [Hooks](#application-de-bureau-claude) |
| Codex | [`config.toml`](#codex) |
| Autres outils | [Variables d'environnement](#autres-outils) |

### Régler la passerelle

1. Ouvrir le coffre, puis choisir l'espace de travail : ce sont ses mots-clés et ses motifs qui servent.
2. Allumer l'interrupteur « Passerelle IA », en haut à droite. Sa pastille doit être verte. **Éteint, tout passe en clair**, sans anonymisation.
3. Dans Réglages, « Passerelle IA », adapter si besoin :

| Réglage | Par défaut | Effet |
| --- | --- | --- |
| Remplacer aussi les éléments « à vérifier » | éteint | Plus prudent, plus de remplacements inutiles |
| Seulement les messages et les résultats d'outils | allumé | Les consignes partent **en clair** : `CLAUDE.md`, mémoire, dossier de travail, nom d'utilisateur, état git. L'éteindre pour tout anonymiser |
| Laisser passer images et fichiers | éteint | Allumé, ils partent sans être examinés ; éteint, la requête est refusée |
| Projets à anonymiser | vide : tous | Rempli, seuls ces dossiers et leurs sous-dossiers sont anonymisés ; **les autres passent en clair** |
| Projets à exclure | vide | Ces dossiers passent en clair, même sous un projet à anonymiser |
| Port sur 127.0.0.1 | 8484 | Le changer oblige à refaire la configuration des outils |

### Claude Code (terminal et VS Code)

Pour **tout le compte** : « Configurer les outils », en haut à droite (ou Réglages, « Passerelle IA »), puis « Configurer pour Claude Code (CLI) ». L'état passe à OK. Caviar garde une copie du fichier d'origine à côté (`settings.json.avant-caviar`). Si Claude Code passe déjà par une autre adresse, Caviar n'y touche pas : la retirer d'abord à la main.

Pour **un seul projet** : ajouter ceci à `.claude\settings.local.json` dans ce projet. Si le fichier existe déjà, y fusionner la clé `env` :

```json
{
  "env": {
    "ANTHROPIC_BASE_URL": "http://127.0.0.1:8484"
  }
}
```

Relancer ensuite Claude Code : les sessions déjà ouvertes gardent l'ancien réglage. La connexion habituelle (compte ou clé d'API) ne change pas.

### Application de bureau Claude

Elle ignore `ANTHROPIC_BASE_URL`. La protection se pose avec des hooks, dans le même `settings.json` :

1. Mettre `Caviar.exe` dans son dossier définitif : les hooks l'appellent à cet endroit. **Déplacé ou renommé ensuite, la protection cesse** jusqu'à une nouvelle configuration.
2. « Configurer les outils », « Configurer pour Claude Code (Desktop) ».
3. Ouvrir une nouvelle session.

Tous les projets de l'onglet Code sont concernés. **Caviar fermé ou coffre verrouillé, messages et outils y sont bloqués partout**, même dans un projet exclu. Caviar ouvert, « Projets à anonymiser » et « Projets à exclure » s'appliquent. Les sessions en terminal et dans VS Code ignorent ces hooks : elles ont leur propre bouton.

À l'usage :

- **Ctrl+Alt+A** dans le champ de saisie anonymise le message avant l'envoi. Un message envoyé sans l'être est bloqué ; sa version anonymisée est dans le presse-papiers, prête à coller.
- **Ctrl+Alt+R** sur une réponse sélectionnée copie le texte restauré.
- Pour voir directement les vraies valeurs dans les réponses : Réglages, « Passerelle IA », « Claude Code (Desktop) : afficher les réponses avec les vraies valeurs » (éteint par défaut). Seul l'affichage change : les remplaçants restent visibles pendant l'écriture et dans une conversation rouverte. À éviter avec Remote Control, qui pourrait transmettre le texte affiché.
- **Non protégés** : les fichiers joints avec `@` et le contenu de `CLAUDE.md`.

Les hooks posés projet par projet par une version précédente restent en place ; « Retirer » enlève aussi ceux des « Projets à anonymiser ».

Les **discussions** de l'application (hors onglet Code) n'ont besoin d'aucun réglage par projet : [ce qui est protégé, ce qui ne l'est pas](../README.fr.md#application-de-bureau-claude--discussions).

### Codex

« Configurer les outils », « Configurer pour Codex (Desktop) », puis relancer Codex. Caviar complète `%USERPROFILE%\.codex\config.toml` selon la connexion (compte ChatGPT ou clé d'API) et garde une copie du fichier d'origine (`config.toml.avant-caviar`). Après un changement de connexion ou de port, l'état repasse à KO : configurer à nouveau.

À la main, la ligne `model_provider` va en tête du fichier, avant tout `[tableau]`.

Avec une clé d'API OpenAI, dans la variable `OPENAI_API_KEY` :

```toml
model_provider = "caviar"

[model_providers.caviar]
name = "Caviar"
base_url = "http://127.0.0.1:8484/v1"
env_key = "OPENAI_API_KEY"
wire_api = "responses"
```

Avec un compte ChatGPT :

```toml
model_provider = "caviar"

[model_providers.caviar]
name = "Caviar"
base_url = "http://127.0.0.1:8484/backend-api/codex"
requires_openai_auth = true
wire_api = "responses"
```

### Autres outils

Pour la fenêtre PowerShell en cours, avant de lancer l'outil :

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

Seuls `/v1/messages` (Anthropic), `/v1/chat/completions` et `/v1/responses` (OpenAI) sont pris en charge, avec la liste des modèles. Le reste est refusé.

### Vérifier avant de s'en servir

1. Ajouter un mot-clé inventé, par exemple `ZEPHYR-TEST`.
2. Dans une nouvelle session de l'outil, envoyer « Répète ce mot : ZEPHYR-TEST ». Dans l'application de bureau, faire d'abord Ctrl+Alt+A.
3. Dans Caviar, panneau « Historique » (`Alt+4`), onglet « Échanges IA », ouvrir l'échange « Vers le modèle » : la version anonymisée ne doit plus contenir `ZEPHYR-TEST`.

**Aucun échange dans la liste : l'outil ne passe pas par Caviar, ou son projet passe tel quel.** Ne pas lui confier de données sensibles avant d'avoir trouvé pourquoi.

La détection peut manquer une valeur, même avec l'analyse IA : une valeur manquée part en clair.

### Sans l'interface

La passerelle peut aussi tourner seule, avec des listes exportées de Caviar (« Exporter les listes… », fichier **non chiffré**) :

```powershell
caviar-cli proxy --lists listes.json --ai
```

Quitter Caviar d'abord, ou choisir un autre port avec `--port`. Ici, tout est anonymisé, consignes comprises, sauf avec `--messages-only`. Toutes les options : `caviar-cli proxy --help`.

## 4. Dépannage

| Message ou symptôme | Cause et remède |
| --- | --- |
| `passerelle pas prête : ouvrir le coffre de Caviar` | Coffre fermé depuis le démarrage : l'ouvrir avec le PIN |
| L'outil ne joint plus son fournisseur | Caviar est arrêté : le relancer, ou retirer le réglage (« Configurer les outils… », « Retirer ») |
| `Caviar n'est pas lancé : rien n'est transmis en clair` | Même cause, dans un projet protégé par hooks |
| `port 8484 indisponible` | Port pris par un autre programme : le libérer puis « Relancer », ou changer de port et refaire la configuration des outils |
| `analyse par IA impossible : …` | Analyse allumée mais modèle en échec : la passerelle refuse alors la requête. Corriger le modèle, ou éteindre « Analyse IA » |
| `model.onnx absent : modèle GLiNER introuvable` | Modèle mal placé : revoir [GLiNER](#gliner), étape 4 |
| `ONNX Runtime illisible` | Installer le redistribuable Visual C++ x64, puis relancer Caviar |
| `modèle … absent : ollama pull …` | Lancer la commande indiquée |
| `modèle local injoignable` | Démarrer Ollama ou le serveur, vérifier l'adresse |
| `adresse non prise en charge` | L'outil utilise une API que la passerelle ne connaît pas |
| `la requête contient une image ou un fichier…` | Retirer la pièce jointe, ou allumer « Laisser passer images et fichiers » (envoi en clair) |
| `caviar-cli.exe absent à côté de Caviar.exe` | Version 0.9.0 ou antérieure : mettre à jour, ou copier `caviar-cli.exe` dans le même dossier |
| `raccourci … déjà pris par une autre application` | Fermer l'application qui utilise Ctrl+Alt+A ou Ctrl+Alt+R, puis relancer Caviar |

## 5. Mettre à jour, désinstaller

**Mettre à jour** : menu de l'icône de la zone de notification, « Quitter » ; remplacer `Caviar.exe` et `caviar-cli.exe` au même endroit ; relancer et ouvrir le coffre. Réglages et modèle sont conservés.

**Désinstaller**, dans cet ordre :

1. « Configurer les outils » : « Retirer » pour chaque application. Enlever à la main les réglages copiés (projet, variables d'environnement).
2. Réglages, « Démarrage » : éteindre « Démarrer avec Windows ».
3. Menu de l'icône, « Quitter ».
4. Supprimer le dossier de `Caviar.exe`, puis `%LOCALAPPDATA%\Caviar` (modèle) et `%APPDATA%\Caviar` (configuration et coffre). La suppression du coffre est définitive.
