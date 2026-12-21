# Manifeste winget

Préparé, **pas soumis** ; la 0.5.0 ne vaut qu'une fois sa version GitHub publiée. La soumission est une pull request vers
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs), au même chemin `manifests/…`.

Pour une nouvelle version : copier le dossier de la précédente, changer version, adresse,
empreinte SHA-256 (donnée par la version GitHub) et date, puis contrôler :

```powershell
winget validate --manifest winget\manifests\r\RomainChauvire\Caviar\0.5.0
```

Le format 1.12.0 est employé plutôt que le 1.28.0, pour être contrôlé par les clients winget
encore répandus ; `winget-pkgs` accepte les deux.
