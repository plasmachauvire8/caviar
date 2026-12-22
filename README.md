<img src="assets/caviar.png" width="72" alt="">

# Caviar

Anonymize logs and text before sending them to an AI, a support team or a forum, then restore the reply. Everything happens on your machine: the app has no network access. Only the optional [AI proxy](#ai-proxy-preview) talks to the provider you choose.

**English** · [Français](README.fr.md)

![Anonymize mode](docs/anonymize.png)

## Download

[Latest release](https://github.com/plasmachauvire8/caviar/releases/latest): a single file, `Caviar.exe`, nothing to install (Windows 10 and 11, 64-bit).

The executable is not signed, so Windows SmartScreen may show a warning. Each release lists its SHA-256 hash.
See the [Code signing policy](CODE_SIGNING.md).

The release also holds `caviar-cli.exe` (command line) and `caviar-ia.exe` (local AI analysis, optional).

To uninstall, delete `Caviar.exe` and the `%APPDATA%\Caviar` folder.

## What it does

- **Consistent, reversible replacements**: `srv-db01` always becomes `SRV_01`. Paste the reply on the right and the real values come back on the left.
- **IPv4 addresses**: a private address stays private, a public one stays public, and two machines on the same network stay on the same network.
- **14 detections**: email, URL, secret, IPv6, MAC, SID, user folder, server, user name, domain, phone number, IBAN, French bank account, payment card. Add your own regular expressions.
- **To review**: items left as is that look like names are flagged.
- **Compare**: two texts side by side, linked blocks, changed words highlighted, copy a block from one side to the other.
- **Multiple cursors**: middle button + drag, or `Alt` + click.
- **Separate workspaces**, per client or per project.
- **Share your lists**: export the keywords and custom patterns of a workspace to a JSON file, import them elsewhere (merged without duplicates). That file is **not encrypted**.
- **English and French interface**, extensible with a single file.

![Compare mode](docs/compare.png)

Detection relies on patterns and can miss a value. Review the result before sharing it.

## Shortcuts

| Keys | Action |
| --- | --- |
| `Ctrl+Enter` | Anonymize and copy |
| `Ctrl+Shift+Enter` | Restore and copy |
| `Ctrl+F` | Search both texts (`Enter`, `Shift+Enter`: next, previous; `Esc`: close) |
| `Ctrl+1`, `Ctrl+2` | Anonymize, Compare |
| `Alt+1` to `Alt+4` | Keywords, Rules, Mappings, History |
| `F7`, `Shift+F7` | Next, previous difference |
| `Ctrl+L` | Lock the vault |

## Command line

`caviar-cli.exe` processes files in batch with the same engine. It never reads the vault and never asks for a PIN.

```powershell
caviar-cli anonymize --lists lists.json --map session.map --output out app.log sshd.log
caviar-cli restore --lists lists.json --map session.map --output back reply.txt
```

- `--lists` takes a file made with "Export lists…"; without it, only the built-in detections apply.
- `--map` keeps the mappings between runs, encrypted for your Windows account. It is required to restore.
- Without files, it reads standard input and writes to standard output.
- Existing files are only replaced with `--force`, never the originals. Output is UTF-8.

All options: `caviar-cli --help`.

## AI proxy (preview)

`caviar-proxy` sits between an AI tool and its provider: it anonymizes each request before it leaves and restores the answer, streaming included. It is a separate program, not yet part of the releases: build it with `cargo build --release -p caviar-proxy`.

```powershell
caviar-proxy --lists lists.json
```

Then point the tool at it:

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

- Anthropic `/v1/messages` and OpenAI `/v1/chat/completions`; other addresses are refused, so nothing slips through unexamined.
- It listens on `127.0.0.1` only and refuses requests coming from a web page. API keys are passed on, never stored.
- Requests with images or files are refused, unless `--allow-binary` (they then leave as they are).
- `--upstream <url>` sends to another compatible provider or to a local model.
- Mappings stay in memory, or in an encrypted file with `--map`.

**Detection relies on patterns: a value it misses is sent in clear.** Add your sensitive words as keywords, and use `--strict` to also replace what merely looks like a name.

## Local AI analysis (preview)

`caviar-ia` looks for the names no pattern describes: people, organizations, places, projects, machines, accounts. The model rewrites nothing: what it finds becomes keywords, in a file to review and then import. `caviar-ia.exe` comes with each release, to put next to `Caviar.exe`; its model is downloaded separately (below). It is a distinct program: `Caviar.exe` keeps no network code.

```powershell
caviar-ia report.txt > lists.json
```

By default it uses [GLiNER](https://huggingface.co/urchade/gliner_multi-v2.1) (multilingual, Apache 2.0 license), an entity recognition model that runs on the processor: no graphics card, no server, no network. Its folder (`model.onnx`, `tokenizer.json`, `onnxruntime.dll`, about 600 MB) goes next to the program under the name `gliner`, or in `%LOCALAPPDATA%\Caviar\gliner`. It can be downloaded ready to use: [`caviar-gliner-multi-v2.1.zip`](https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip) (485 MB, SHA-256 `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779`), to unzip as is, licenses included. The script [`ia/modele/preparer.py`](ia/modele/preparer.py) rebuilds it identically from Hugging Face. `onnxruntime.dll` needs the Visual C++ redistributable, often already installed.

On a 4-core processor: about 2 s for a short text, loading included, and 20 s for a 100 KB log. A line that differs from another only by numbers (time, PID, port, IP address) is read once.

In the interface: with `caviar-ia.exe` next to `Caviar.exe`, the « AI analysis » link of the status bar analyzes the original text. The names found and still in clear join the « To review » pane, to add to keywords one by one or all at once. The text goes through a pipe: nothing is written to disk.

- `--threads <n>` limits the cores used; `--threshold <n>` sets the minimum confidence (0.25); `-v` shows each value and its confidence.
- `--ollama [model]` goes through a chat model served by [Ollama](https://ollama.com) instead: slower, useful with a graphics card. Only a `127.0.0.1` address is accepted, and Ollama's remote models are refused.
- System accounts (`root`…) are left out.
- The lists file contains the values in clear: delete it after use.
- A model can miss a name or report one too many: reviewing is still needed.

## Security

- Texts stay in memory, unless you choose to keep the history.
- Keywords, workspace names, exclusions and mappings are only saved in an encrypted vault: Argon2id on the PIN, XChaCha20-Poly1305, then DPAPI (Windows account).
- The vault locks after 15 minutes of inactivity (adjustable, 0 = never).
- Copies are kept out of the clipboard history and its cloud sync.

Known limits:

- A program running under your Windows account can copy the vault and try PINs without being slowed down by the app. Prefer a phrase to a short code.
- While the vault is open, data is in clear in the memory of the program.
- A forgotten PIN cannot be recovered.

The configuration is in `%APPDATA%\Caviar\caviar.json`, or next to `Caviar.exe` if a `caviar.json` file is already there.

## Try it with made-up data

```powershell
cargo build --release
cargo run --release --example espace_test -- dist
copy target\release\caviar.exe dist\Caviar.exe
```

**The PIN of the test workspace is `caviar`.** It is public and only protects invented data: do not reuse it for a real vault.

A vault is tied to the Windows account that created it, so this workspace is generated on each machine. The files in `exemples/` also work with Compare mode: drop `config-avant.txt` and `config-apres.txt` together.

## Add a language

1. Copy `lang/en.json` to the language code, for example `lang/de.json`.
2. Translate the values, never the keys (the French text), and keep every `{name}` as is. `_name` is the name shown in the settings; `_zero` is `plural` or `singular`, depending on what follows zero.
3. To try it without compiling, put the file in a `lang` folder next to `Caviar.exe` and restart.
4. To ship it with the app, open a pull request: the file is picked up at build time.

Missing texts are shown in English. Scripts not covered by the Segoe UI font (Chinese, Japanese, Korean) would need an additional font.

## Build

Stable Rust and the Visual C++ build tools:

```powershell
cargo build --release
cargo test
```

The results are `target\release\caviar.exe` and `target\release\caviar-cli.exe`; `cargo build --release --workspace` adds `caviar-ia.exe` and `caviar-proxy.exe`.

## License

[MIT](LICENSE) © Romain Chauviré
