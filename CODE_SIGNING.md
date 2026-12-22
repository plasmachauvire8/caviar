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

- Only `Caviar.exe` and `caviar-cli.exe`, built from the source code of
  [this repository](https://github.com/plasmachauvire8/caviar) by its
  [GitHub Actions workflow](.github/workflows/build.yml), from a `v*` tag. Builds made on a
  personal computer are never signed.
- Both carry the product name `Caviar` and the version of the release.
- Each release is approved by hand before signing.
- Third-party libraries are open source, listed in [`Cargo.lock`](Cargo.lock) and compiled from
  source into the executables. The model used by the AI analysis, with its `onnxruntime.dll`
  (Microsoft ONNX Runtime, MIT license), is downloaded separately and is not signed.

## Privacy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it. There is no telemetry and no
update check. Network use is limited to features the user turns on:

- **AI Gateway**: Caviar listens on this computer only (`127.0.0.1`). AI tools the user points
  at it send their requests there; Caviar forwards them, anonymized, to the AI provider those
  tools use, and restores the answers.
- **AI Analysis**: by default the GLiNER model runs on this computer, with no network. If the
  user chooses an Ollama or OpenAI-compatible server instead, the text is sent to the address
  the user entered, on this computer or, by explicit choice, on another one.

## System changes and removal

Caviar has no installer. The only system setting it changes is, when the user turns on « start
with Windows », a `Caviar` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`,
removed when the user turns it off. On request it also sets `ANTHROPIC_BASE_URL` in Claude
Code's `settings.json`, keeping a copy of the original file. It writes its settings and
encrypted vault to `%APPDATA%\Caviar` (or next to `Caviar.exe` if a `caviar.json` file is already
there), and only the files you ask it to save. To remove it, turn off « start with Windows », delete the executables and
that folder or file, and the `gliner` model folder if you downloaded it.

## Reporting a problem

Open an [issue](https://github.com/plasmachauvire8/caviar/issues).
