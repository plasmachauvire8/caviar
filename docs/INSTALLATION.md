# Install and set up Caviar

**English** · [Français](INSTALLATION.fr.md) · [Back to the README](../README.md)

1. [Install Caviar](#1-install-caviar)
2. [Turn on the AI analysis](#2-turn-on-the-ai-analysis) (optional)
3. [Set up the AI Gateway](#3-set-up-the-ai-gateway) (optional)
4. [Troubleshooting](#4-troubleshooting)
5. [Update, uninstall](#5-update-uninstall)

The AI analysis and the gateway are independent: each works without the other. Together, the analysis also looks for names in every gateway request.

## 1. Install Caviar

You need Windows 10 or 11, 64-bit. No administrator rights are required.

> Parts 2 and 3 need version 0.7.0 or later. `caviar-ia.exe`, shipped with 0.6.0, is no longer used: the analysis is built into `Caviar.exe`, and into `caviar-cli ia` on the command line.

### From a release

1. Create a permanent folder, for example `C:\Tools\Caviar`. Starting with Windows and the hooks both remember this location: do not move it afterwards.
2. From the [latest release](https://github.com/plasmachauvire8/caviar/releases/latest), download `Caviar.exe` and `caviar-cli.exe` into it. The second one, optional, is for the command line.
3. Compare the hashes with those on the release page:

   ```powershell
   Get-FileHash C:\Tools\Caviar\*.exe -Algorithm SHA256
   ```

4. Run `Caviar.exe`. The program is not signed: if SmartScreen appears and the hash is right, choose "More info", then "Run anyway".

### Build from source

You need Git, stable Rust and the Visual C++ build tools.

```powershell
git clone https://github.com/plasmachauvire8/caviar.git
```

```powershell
cd caviar
```

```powershell
cargo build --release
```

Then copy `target\release\caviar.exe` and `target\release\caviar-cli.exe` to the permanent folder.

### First run

1. At the bottom of the window, click "Lists not saved · set a PIN" and choose a phrase of at least 6 characters. Without a PIN, keywords, workspaces and exclusions are lost on exit. **A forgotten PIN cannot be recovered.**
2. Add your sensitive names (clients, projects, machines) in the "Keywords" panel (`Alt+1`).
3. Check: paste a text on the left, the anonymized result appears on the right.
4. For the gateway, open Settings (`Ctrl+,`), "Startup":
   - "Start with Windows (in the background)";
   - "Closing the window keeps Caviar running (notification area)", on by default.

After each start the vault is locked: open it with the PIN. Until then, the gateway refuses every request.

## 2. Turn on the AI analysis

A model looks for the names no pattern describes: people, organizations, places, projects, machines, accounts. Choose **one** of the three engines.

| Engine | For | Where the original text goes |
| --- | --- | --- |
| **GLiNER** (default) | Any computer, no graphics card | Stays on the computer |
| **Ollama** | Computer or server with a graphics card | To the server you enter |
| **OpenAI format** | LM Studio, vLLM, llama.cpp… | To the server you enter |

### GLiNER

1. Download the model (485 MB):

   ```powershell
   curl.exe -L -o "$env:TEMP\caviar-gliner.zip" https://github.com/plasmachauvire8/caviar/releases/download/gliner-multi-v2.1/caviar-gliner-multi-v2.1.zip
   ```

2. Check its hash, which must be `e53c888b33927c6ca0b113f60ae3b2630e2cf0af02f2a3dfe7be8e4d413aa779`:

   ```powershell
   Get-FileHash "$env:TEMP\caviar-gliner.zip" -Algorithm SHA256
   ```

3. Unzip it; the archive already contains the `gliner` folder:

   ```powershell
   Expand-Archive "$env:TEMP\caviar-gliner.zip" "$env:LOCALAPPDATA\Caviar"
   ```

4. Check that `model.onnx`, `tokenizer.json` and `onnxruntime.dll` are there:

   ```powershell
   dir "$env:LOCALAPPDATA\Caviar\gliner"
   ```

5. In Caviar, Settings, "AI Analysis": model "GLiNER", "Folder" left empty.

Other possible locations: a `gliner` folder next to `Caviar.exe` (portable use, takes priority), or any folder entered in "Folder".

`onnxruntime.dll` needs the [Visual C++ x64 redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe), often already installed; installing it requires administrator rights.

"Minimum confidence" is 0.25. Lowering it finds more names, with more mistakes; raising it does the opposite.

### Ollama

1. Install [Ollama](https://ollama.com), then download a model:

   ```powershell
   ollama pull qwen2.5:7b-instruct
   ```

2. Settings, "AI Analysis": model "Ollama", address `http://127.0.0.1:11434`, model `qwen2.5:7b-instruct`.

Without a graphics card, prefer GLiNER: this model is very slow there. Models that Ollama relays to its own servers are refused.

### OpenAI format

1. Start the local server and load a model. It must accept JSON schema answers (`response_format` of type `json_schema`).
2. Settings, "AI Analysis": model "OpenAI format", address of the server (`http://127.0.0.1:1234/v1` for LM Studio), exact name of the model. Caviar sends no API key.

> **Server on another machine**: the original text goes there in clear, before any anonymization. Only for a server you trust, preferably over `https://`.

### Turn it on and check

1. Turn on the "AI Analysis" switch, top right.
2. Paste a sample text on the left, for example: `Camille Durand joined the Atlas project at Nordwind in Lausanne.`
3. After a few seconds, the status bar gives the number of items "to review". The "To review" pane lists them; add them to the keywords one by one, or with "Add all".

In the window, the names found are **suggestions**: they stay in clear until you add them. In the gateway, they are replaced automatically.

## 3. Set up the AI Gateway

The gateway listens on `http://127.0.0.1:8484` as long as Caviar is running. How to connect a tool to it:

| Tool | Method |
| --- | --- |
| Claude Code in a terminal or in VS Code | [`ANTHROPIC_BASE_URL`](#claude-code-terminal-and-vs-code) |
| Claude desktop app | [Hooks](#claude-desktop-app) |
| Codex | [`config.toml`](#codex) |
| Other tools | [Environment variables](#other-tools) |

### Adjust the gateway

1. Open the vault, then choose the workspace: its keywords and patterns are the ones used.
2. Turn on the "AI Gateway" switch, top right. Its dot must be green. **When off, everything passes in clear**, without anonymization.
3. In Settings, "AI Gateway", adjust if needed:

| Setting | Default | Effect |
| --- | --- | --- |
| Also replace items "to review" | off | Safer, more needless replacements |
| Only messages and tool results | on | Instructions leave **in clear**: `CLAUDE.md`, memory, working directory, user name, git status. Turn it off to anonymize everything |
| Let images and files through | off | On, they leave unexamined; off, the request is refused |
| Projects to anonymize | empty: all | When filled in, only these folders and their subfolders are anonymized; **the others pass in clear** |
| Projects to exclude | empty | These folders pass in clear, even under a project to anonymize |
| Port on 127.0.0.1 | 8484 | Changing it means setting up the tools again |

### Claude Code (terminal and VS Code)

For the **whole account**: "Set up the tools", top right (or Settings, "AI Gateway"), then "Set up for Claude Code (CLI)". The status turns to OK. Caviar keeps a copy of the original file next to it (`settings.json.avant-caviar`). If Claude Code already goes through another address, Caviar leaves it alone: remove it by hand first.

For **a single project**: add this to `.claude\settings.local.json` in that project. If the file already exists, merge the `env` key into it:

```json
{
  "env": {
    "ANTHROPIC_BASE_URL": "http://127.0.0.1:8484"
  }
}
```

Then restart Claude Code: sessions already open keep the old setting. Your usual sign-in (account or API key) does not change.

### Claude desktop app

It ignores `ANTHROPIC_BASE_URL`. Protection is set with hooks, in the same `settings.json`:

1. Put `Caviar.exe` in its permanent folder: the hooks call it there. **If it is moved or renamed later, protection stops** until you set up again.
2. "Set up the tools", "Set up for Claude Code (Desktop)".
3. Open a new session.

This covers every project of the Code tab. **With Caviar closed or the vault locked, messages and tools are blocked there everywhere**, even in an excluded project. With Caviar open, "Projects to anonymize" and "Projects to exclude" apply. Terminal and VS Code sessions ignore these hooks: they have their own button.

In use:

- **Ctrl+Alt+A** in the input field anonymizes the message before sending. A message sent without it is blocked; its anonymized version is in the clipboard, ready to paste.
- **Ctrl+Alt+R** on a selected answer copies the restored text.
- To see the real values directly in answers: Settings, "AI Gateway", "Claude Code (Desktop): show answers with the real values" (off by default). Only the display changes: replacement values still show while the answer is being written and in a reopened conversation. Avoid it with Remote Control, which might transmit the displayed text.
- **Not protected**: files attached with `@` and the content of `CLAUDE.md`.

Hooks set project by project by an earlier version stay in place; "Remove" also removes those of the "Projects to anonymize".

The app's **chats** (outside the Code tab) need no setting per project: [what is protected, what is not](../README.md#claude-desktop-app-chats).

### Codex

"Set up the tools", "Set up for Codex (Desktop)", then restart Codex. Caviar completes `%USERPROFILE%\.codex\config.toml` according to the sign-in (ChatGPT account or API key) and keeps a copy of the original file (`config.toml.avant-caviar`). After a change of sign-in or port, the status goes back to KO: set up again.

By hand, the `model_provider` line goes at the top of the file, before any `[table]`.

With an OpenAI API key, in the `OPENAI_API_KEY` variable:

```toml
model_provider = "caviar"

[model_providers.caviar]
name = "Caviar"
base_url = "http://127.0.0.1:8484/v1"
env_key = "OPENAI_API_KEY"
wire_api = "responses"
```

With a ChatGPT account:

```toml
model_provider = "caviar"

[model_providers.caviar]
name = "Caviar"
base_url = "http://127.0.0.1:8484/backend-api/codex"
requires_openai_auth = true
wire_api = "responses"
```

### Other tools

For the current PowerShell window, before starting the tool:

```powershell
$env:ANTHROPIC_BASE_URL = "http://127.0.0.1:8484"
```

```powershell
$env:OPENAI_BASE_URL = "http://127.0.0.1:8484/v1"
```

Only `/v1/messages` (Anthropic), `/v1/chat/completions` and `/v1/responses` (OpenAI) are supported, along with the list of models. Anything else is refused.

### Check before relying on it

1. Add a made-up keyword, for example `ZEPHYR-TEST`.
2. In a new session of the tool, send "Repeat this word: ZEPHYR-TEST". In the desktop app, press Ctrl+Alt+A first.
3. In Caviar, "History" panel (`Alt+4`), "AI exchanges" tab, open the "To the model" exchange: the anonymized version must no longer contain `ZEPHYR-TEST`.

**No exchange in the list: the tool does not go through Caviar, or its project passes as is.** Do not give it sensitive data until you have found out why.

Detection can miss a value, even with the AI analysis: a missed value leaves in clear.

### Without the interface

The gateway can also run alone, with lists exported from Caviar ("Export lists…", file **not encrypted**):

```powershell
caviar-cli proxy --lists lists.json --ai
```

Quit Caviar first, or choose another port with `--port`. Here everything is anonymized, instructions included, unless you add `--messages-only`. All options: `caviar-cli proxy --help`.

## 4. Troubleshooting

| Message or symptom | Cause and fix |
| --- | --- |
| `gateway not ready: open Caviar's vault` | Vault locked since startup: open it with the PIN |
| The tool can no longer reach its provider | Caviar is stopped: start it, or remove the setting ("Set up the tools…", "Remove") |
| `Caviar is not running: nothing is passed on in clear` | Same cause, in a project protected by hooks |
| `port 8484 unavailable` | Port used by another program: free it then "Restart", or change the port and set up the tools again |
| `AI analysis failed: …` | Analysis on but the model fails: the gateway then refuses the request. Fix the model, or turn off "AI Analysis" |
| `model.onnx missing: GLiNER model not found` | Model in the wrong place: see [GLiNER](#gliner), step 4 |
| `ONNX Runtime unreadable` | Install the Visual C++ x64 redistributable, then restart Caviar |
| `model … missing: ollama pull …` | Run the command shown |
| `local model unreachable` | Start Ollama or the server, check the address |
| `unsupported address` | The tool uses an API the gateway does not know |
| `the request contains an image or a file…` | Remove the attachment, or turn on "Let images and files through" (sent in clear) |
| `caviar-cli.exe missing next to Caviar.exe` | Version 0.9.0 or earlier: update, or copy `caviar-cli.exe` to the same folder |
| `shortcut … already taken by another application` | Close the application using Ctrl+Alt+A or Ctrl+Alt+R, then restart Caviar |

## 5. Update, uninstall

**Update**: in the menu of the notification area icon, "Quit"; replace `Caviar.exe` and `caviar-cli.exe` in the same place; start again and open the vault. Settings and model are kept.

**Uninstall**, in this order:

1. "Set up the tools": "Remove" for each application. Remove by hand the settings you copied (project, environment variables).
2. Settings, "Startup": turn off "Start with Windows".
3. Icon menu, "Quit".
4. Delete the folder of `Caviar.exe`, then `%LOCALAPPDATA%\Caviar` (model) and `%APPDATA%\Caviar` (configuration and vault). Deleting the vault is permanent.
