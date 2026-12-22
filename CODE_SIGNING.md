# Code signing policy

**Status: the executables are not signed yet.** No application has been submitted. This page
describes the policy that applies once signing is in place.

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

## Team roles

| Role | Trusted to | Members |
| --- | --- | --- |
| Authors | change the source code without additional review | [Romain Chauviré](https://github.com/plasmachauvire8) |
| Reviewers | review every change proposed by anyone else | [Romain Chauviré](https://github.com/plasmachauvire8) |
| Approvers | approve each signing request | [Romain Chauviré](https://github.com/plasmachauvire8) |

Every member uses multi-factor authentication for GitHub and SignPath.

## What gets signed

- Only `Caviar.exe`, `caviar-cli.exe` and `caviar-ia.exe`, built from the source code of
  [this repository](https://github.com/plasmachauvire8/caviar) by its
  [GitHub Actions workflow](.github/workflows/build.yml), from a `v*` tag. Builds made on a
  personal computer are never signed.
- All three carry the product name `Caviar` and the version of the release.
- Each release is approved by hand before signing.
- Third-party libraries are open source, listed in [`Cargo.lock`](Cargo.lock) and compiled from
  source into the executables. The model used by `caviar-ia.exe`, with its `onnxruntime.dll`
  (Microsoft ONNX Runtime, MIT license), is downloaded separately and is not signed.

## Privacy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it. `Caviar.exe` and `caviar-cli.exe`
have no network code: no telemetry, no update check. `caviar-ia.exe` runs its model on this
computer; only with its `--ollama` option does it connect, and only to an Ollama server on this
computer (`127.0.0.1`). The optional `caviar-proxy`, not part of the
releases, forwards the requests you send it, anonymized, to the AI provider you use.

## System changes and removal

Caviar has no installer and does not change the system configuration. It writes its settings and
encrypted vault to `%APPDATA%\Caviar` (or next to `Caviar.exe` if a `caviar.json` file is already
there), and only the files you ask it to save. To remove it, delete the executables and that
folder or file, and the `gliner` model folder if you downloaded it.

## Reporting a problem

Open an [issue](https://github.com/plasmachauvire8/caviar/issues).
