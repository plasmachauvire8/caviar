<img src="assets/caviar.png" width="72" alt="">

# Caviar

Anonymise journaux et textes avant de les envoyer à une IA, un support ou un forum, puis restaure la réponse. Tout se passe sur le poste : l'application n'a aucun accès réseau. Seul le [proxy IA](#proxy-ia-aperçu), facultatif, communique avec le fournisseur que vous choisissez.

[English](README.md) · **Français**

![Mode Anonymisation](docs/fr/anonymisation.png)

## Télécharger

[Dernière version](https://github.com/plasmachauvire8/caviar/releases/latest) : un seul fichier, `Caviar.exe`, sans installation (Windows 10 et 11, 64 bits).

L'exécutable n'est pas signé : Windows SmartScreen peut afficher un avertissement. L'empreinte SHA-256 est donnée avec chaque version.
Voir la politique de signature : [Code signing policy](CODE_SIGNING.md).

La version contient aussi `caviar-cli.exe` (ligne de commande) et `caviar-ia.exe` (analyse par IA locale, facultative).

Pour désinstaller, supprimer `Caviar.exe` et le dossier `%APPDATA%\Caviar`.

## Ce qu'il fait

- **Remplacements cohérents et réversibles** : `srv-db01` devient toujours `SRV_01`. La réponse collée à droite retrouve ses vraies valeurs à gauche.
- **Adresses IPv4** : une adresse privée reste privée, une publique reste publique, et deux machines du même réseau le restent.
- **14 détections** : email, URL, secret, IPv6, MAC, SID, dossier utilisateur, serveur, compte, domaine, téléphone, IBAN, RIB, carte bancaire. Vos propres expressions régulières s'y ajoutent.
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

## Proxy IA (aperçu)

`caviar-proxy` se place entre un outil d'IA et son fournisseur : il anonymise chaque requête avant qu'elle parte et restaure la réponse, en flux compris. C'est un programme à part, pas encore dans les versions publiées : le construire avec `cargo build --release -p caviar-proxy`.

```powershell
caviar-proxy --lists listes.json
```

Puis lui adresser l'outil :

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

- `/v1/messages` d'Anthropic et `/v1/chat/completions` d'OpenAI ; les autres adresses sont refusées, pour que rien ne passe sans être examiné.
- Écoute sur `127.0.0.1` seulement, refuse les requêtes venant d'une page web. Les clés d'API sont transmises, jamais enregistrées.
- Les requêtes contenant des images ou des fichiers sont refusées, sauf `--allow-binary` (ils partent alors tels quels).
- `--upstream <url>` envoie vers un autre fournisseur compatible ou un modèle local.
- Les correspondances restent en mémoire, ou dans un fichier chiffré avec `--map`.

**La détection repose sur des motifs : une valeur manquée part en clair.** Ajoutez vos mots sensibles aux mots-clés, et `--strict` remplace aussi ce qui ressemble seulement à un nom.

## Analyse par IA locale (aperçu)

`caviar-ia` cherche les noms qu'aucun motif ne décrit : personnes, organisations, lieux, projets, machines, comptes. Le modèle ne réécrit rien : ses trouvailles deviennent des mots-clés, dans un fichier à relire puis à importer. `caviar-ia.exe` est fourni avec chaque version, à placer à côté de `Caviar.exe` ; son modèle se télécharge à part (ci-dessous). C'est un programme distinct : `Caviar.exe` reste sans code réseau.

```powershell
caviar-ia compte-rendu.txt > listes.json
```

Par défaut, il utilise [GLiNER](https://huggingface.co/urchade/gliner_multi-v2.1) (multilingue, licence Apache 2.0), un modèle de reconnaissance d'entités qui tourne sur le processeur : ni carte graphique, ni serveur, ni réseau. Son dossier (`model.onnx`, `tokenizer.json`, `onnxruntime.dll`, environ 600 Mo) se place à côté du programme sous le nom `gliner`, ou dans `%LOCALAPPDATA%\Caviar\gliner`. Il se télécharge prêt à l'emploi : [`caviar-gliner-multi-v2.1.zip`](https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip) (485 Mo, SHA-256 `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779`), à décompresser tel quel, licences comprises. Le script [`ia/modele/preparer.py`](ia/modele/preparer.py) le refait à l'identique depuis Hugging Face. `onnxruntime.dll` demande le redistribuable Visual C++, souvent déjà présent.

Sur un processeur à 4 cœurs : environ 2 s pour un court texte, chargement compris, et 20 s pour un journal de 100 Ko. Une ligne qui ne diffère d'une autre que par des nombres (heure, PID, port, adresse IP) n'est lue qu'une fois.

Dans l'interface : avec `caviar-ia.exe` à côté de `Caviar.exe`, le lien « Analyse par IA » de la barre d'état analyse le texte d'origine. Les noms trouvés et restés en clair s'ajoutent au volet « À vérifier », à ajouter aux mots-clés un par un ou tous ensemble. Le texte passe par un tube : rien n'est écrit sur le disque.

- `--threads <n>` limite les cœurs utilisés ; `--threshold <n>` règle la confiance minimale (0,25) ; `-v` affiche chaque valeur et sa confiance.
- `--ollama [modèle]` passe plutôt par un modèle de conversation servi par [Ollama](https://ollama.com) : plus lent, utile avec une carte graphique. Seule une adresse `127.0.0.1` est acceptée, et les modèles distants d'Ollama sont refusés.
- Les comptes système (`root`…) sont écartés.
- Le fichier de listes contient les valeurs en clair : à supprimer après usage.
- Un modèle peut oublier un nom ou en signaler un de trop : relire reste nécessaire.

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

Les résultats sont `target\release\caviar.exe` et `target\release\caviar-cli.exe` ; `cargo build --release --workspace` ajoute `caviar-ia.exe` et `caviar-proxy.exe`.

## Licence

[MIT](LICENSE) © Romain Chauviré
