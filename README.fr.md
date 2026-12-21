<img src="assets/caviar.png" width="72" alt="">

# Caviar

Anonymise journaux et textes avant de les envoyer à une IA, un support ou un forum, puis restaure la réponse. Tout se passe sur le poste : aucun accès réseau.

[English](README.md) · **Français**

![Mode Anonymisation](docs/fr/anonymisation.png)

## Télécharger

[Dernière version](https://github.com/plasmachauvire8/caviar/releases/latest) : un seul fichier, `Caviar.exe`, sans installation (Windows 10 et 11, 64 bits).

L'exécutable n'est pas signé : Windows SmartScreen peut afficher un avertissement. L'empreinte SHA-256 est donnée avec chaque version.
Voir la politique de signature : [Code signing policy](CODE_SIGNING.md).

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
