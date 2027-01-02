<img src="assets/caviar.png" width="72" alt="">

# Caviar

Anonymize logs and text before sending them to an AI, a support team or a forum, then restore the reply. Everything happens on your machine, except what you turn on: the [AI Gateway](#ai-gateway) passes requests, already anonymized, to AI providers.

**English** · [Français](README.fr.md)

![Anonymize mode](docs/anonymize.png)

## Download

[Latest release](https://github.com/plasmachauvire8/caviar/releases/latest): a single file, `Caviar.exe`, nothing to install (Windows 10 and 11, 64-bit).

The executable is not signed, so Windows SmartScreen may show a warning. Each release lists its SHA-256 hash.
See the [Code signing policy](CODE_SIGNING.md).

The release also holds `caviar-cli.exe` (command line).

**[Step-by-step installation, AI analysis and AI Gateway](docs/INSTALLATION.md)**: first run, model, setup of Claude Code, Codex and other tools, troubleshooting, uninstalling.

## What it does

- **Consistent, reversible replacements**: `srv-db01` always becomes `SRV_01`. Paste the reply on the right and the real values come back on the left.
- **IPv4 addresses**: readable names that keep the logic of the network: `ip_public_1`, `ip_private_subnet_1_20` (/24 network no. 1, machine 20). Two machines on the same private network stay on the same network.
- **15 detections**: email, URL, secret, IPv6, MAC, SID, user folder, server, user name, domain, phone number, IBAN, French bank account, payment card, French social security number. Add your own regular expressions.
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

## AI Gateway

Getting started: [step-by-step guide](docs/INSTALLATION.md#3-set-up-the-ai-gateway).

Caviar sits between an AI tool (Claude Code, Codex…) and its provider: it anonymizes each request before it leaves and restores the answer, streaming included. The gateway listens on `127.0.0.1:8484` as soon as Caviar starts; the « AI Gateway » switch, top right, chooses what it does:

- **on**: requests anonymized with the lists of the active workspace (and the names found by the AI analysis, if it is on), answers restored;
- **off**: everything passes as is, both ways.

« Set up the tools », top right: a button and a status (OK or KO) for Claude Code on the command line (`ANTHROPIC_BASE_URL` in its `settings.json`), Codex (`config.toml`) and Claude Code in the desktop app (hooks). A copy of each original file is kept. For other tools:

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

- Anthropic's `/v1/messages`, OpenAI's `/v1/chat/completions` and `/v1/responses` (Codex included); other addresses are refused, so nothing passes unexamined.
- Listens on `127.0.0.1` only, refuses requests coming from a web page. API keys are passed on, never saved.
- **Projects to anonymize** (Settings, « AI Gateway »): empty list, everything is anonymized. Otherwise only the requests from those folders (and their subfolders) are, going by the working directory Claude Code and Codex state; a request from another folder passes as is, one that states none stays anonymized.
- **Projects to exclude** (same place): those folders and their subfolders pass as is, even under a project to anonymize. First list empty and exclusions filled in: everything is anonymized except them.
- **Only messages and tool results** (Settings, « AI Gateway », on by default; `--messages-only` on the command line): your messages, the text of earlier answers and what commands return to the model are anonymized; answers are restored. The model finds its commands exactly as it wrote them. If it used a replacement (`PROJECT_01`), the real value is put back for execution on this computer, and the replacement in the conversation sent back. The tool's instructions and tool definitions leave **in clear** (working directory, user name, git status), and so do the instructions Claude Code attaches to messages (`CLAUDE.md`, memory); mentioned files (`@file`) stay anonymized. A command Caviar does not recognize (it was restarted since) is anonymized like the rest.
- Vault locked at start: everything is refused until it is opened. Locked again later, the lists already given stay in use.
- Requests holding images or files are refused, unless set otherwise (they then go as they are).
- With Caviar closed, the tools can no longer reach their provider: closing the window keeps it in the background, in the notification area (« Quit » in its menu stops it), and it can start when you sign in (Settings, « Startup »).

**Detection relies on patterns: a missed value leaves in clear.** Add your sensitive words to the keywords, turn on the AI analysis, or « Also replace items to review ».

### Exchange history

« History » panel, « AI exchanges » tab: what went through the gateway, the hooks and the shortcuts, in both directions. One click shows side by side the text received and its anonymized version (to the model), or the model's text and its restored version; below the list, « Found by » tells, for each value, what spotted it: detection, keyword, IP address or AI analysis (model, category, confidence).

- A tool resends the whole conversation on every turn: only new texts are recorded. Tool definitions are not.
- What passes unchanged (gateway off, other project) is not listed.
- In memory only, 200 exchanges at most, lost when Caviar stops; hidden while the vault is locked.
- Desktop app: displayed answers do not go through Caviar; only the inputs of local tools appear in the return direction.

Without the interface: `caviar-cli proxy --lists lists.json [--ai]`.

### Claude desktop app: Code tab

The desktop app ignores `ANTHROPIC_BASE_URL`. With no API key and no account change, hooks (« Set up the tools », « Set up for Claude Code (Desktop) ») route what Claude reads and writes through Caviar:

- tool results (files read, command output, searches…) anonymized before the model reads them;
- inputs of local tools (commands, files written) restored before acting on the computer; those of network tools (web search, MCP servers) keep the replacement values;
- typed or pasted message: **Ctrl+Alt+A** anonymizes it in place before sending; a message sent without it is blocked, and its anonymized version is put in the clipboard;
- answers shown with replacement values: **Ctrl+Alt+R** on a selection restores it to the clipboard; a setting, off by default, shows the real values directly.

Caviar closed or vault locked: tools refused, messages blocked, nothing passes in clear. Files attached with `@` and the content of `CLAUDE.md` don't go through tools: they are not anonymized.

### Claude desktop app: chats

Chats go straight to claude.ai, with no hook or gateway possible. Caviar therefore acts on the input field (Settings, "AI Gateway", "Also anonymize the chats of the Claude app", on by default; no effect when the gateway's anonymization is off):

- **Enter** or a click on **Send**: the message is anonymized in place, then sent;
- **Ctrl+V**: the anonymized version is pasted, including long text turned into an attachment; the clipboard is then put back;
- vault locked, AI analysis failing or field unreadable: nothing is sent, a sound signals it;
- answers shown with replacement values: **Ctrl+Alt+R** on a selection;
- Caviar reads the field by copying it: an image in the clipboard is lost when sending, and Windows clipboard history (Win+V), if turned on, keeps the original text;
- messages appear in the history, "AI exchanges".

**Not protected**: attached files and images, text pasted from the right-click menu if it becomes an attachment, dictation and voice mode, editing a message already sent (Ctrl+Alt+A works there), sending with the keyboard from the button, claude.ai in a browser. With Caviar closed nothing is held back: everything leaves in clear. The project list does not apply to chats.

## AI Analysis

Getting started: [step-by-step guide](docs/INSTALLATION.md#2-turn-on-the-ai-analysis).

The « AI Analysis » switch looks for the names no pattern describes: people, organizations, places, projects, machines, accounts. The original text is analyzed shortly after each change; the names found and still in clear join the « To review » pane. The gateway's requests are analyzed too, each text only once. The model rewrites nothing: what it finds becomes keywords.

The model is chosen in the settings:

- **GLiNER** (default): [GLiNER](https://huggingface.co/urchade/gliner_multi-v2.1) (multilingual, Apache 2.0 license) on the processor, no graphics card, no server, no network. Its folder (`model.onnx`, `tokenizer.json`, `onnxruntime.dll`, about 600 MB) goes next to the program under the name `gliner`, or in `%LOCALAPPDATA%\Caviar\gliner`. It can be downloaded ready to use: [`caviar-gliner-multi-v2.1.zip`](https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip) (485 MB, SHA-256 `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779`), to unzip as is, licenses included. The script [`modele/preparer.py`](modele/preparer.py) rebuilds it identically from Hugging Face. `onnxruntime.dll` needs the Visual C++ redistributable, often already installed.
- **Ollama** or **OpenAI format** (LM Studio, vLLM, llama.cpp…): a chat model, useful with a graphics card. An address on another machine is accepted: the original text then goes there in clear, only for a server you trust. Ollama's remote models are refused.

On a 4-core processor, GLiNER takes about 2 s for a short text, loading included, and 20 s for a 100 KB log. A line that differs from another only by numbers (time, PID, port, IP address) is read once.

- System accounts (`root`…) are left out.
- A model can miss a name or report one too many: reviewing is still needed.
- On the command line: `caviar-cli ia report.txt > lists.json` (the file holds the values in clear, delete it after use).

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

The results are `target\release\caviar.exe` and `target\release\caviar-cli.exe`.

## License

[MIT](LICENSE) © Romain Chauviré
