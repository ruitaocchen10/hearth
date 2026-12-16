# Hearth

A local desktop app (Tauri + React) that gives all your AI agents the same memory, and later the same connectors.

## What works now

- **Personal context.** One page about you, `~/Hearth/memory.md`, that every AI app gets. Edit it in the app; it saves as you type and reaches apps three ways:
  - **Loaded every time**, for apps that read an instruction file: Claude Code (`~/.claude/CLAUDE.md`, or `$CLAUDE_CONFIG_DIR`), Codex (`~/.codex/AGENTS.md`, or `AGENTS.override.md` when you have one; `$CODEX_HOME` is honored), Gemini CLI (`~/.gemini/GEMINI.md`; `$GEMINI_CLI_HOME` is honored), Windsurf (`~/.codeium/windsurf/memories/global_rules.md`), and any other file you add, such as a project's `AGENTS.md`. The copy sits between `<!-- hearth:memory:start -->` and `<!-- hearth:memory:end -->`; text outside those markers is yours and never changes, and each file is backed up to `~/Hearth/backups/` before Hearth first changes it.
  - **Apps that ask Hearth**, over MCP: Cursor, Claude Desktop, Windsurf and VS Code. Switch one on and Hearth adds a `hearth-context` server to its MCP config, which runs `hearth-mcp context`. It hands the app the current file each time: in the server's instructions (which apps like Claude Code put straight into the prompt), as a `get_personal_context` tool, as a resource, and as a prompt. See [docs/personal-context.md](docs/personal-context.md).
  - **Copy and paste**, for ChatGPT, Claude and Gemini on the web.

  Nothing goes anywhere while the page still holds only the starter template.
- **Tasks.** Send a prompt to Claude Code (`claude -p`), Codex (`codex exec`), Gemini CLI (`gemini --output-format stream-json`) or Muse Code (`muse exec`, untested), each on your own sign-in. Pick an agent, let Auto choose (coding goes to Codex, everything else to Claude Code), or Compare two side by side. Answers stream in; replies continue the same agent session. Tasks run in `~/Hearth/workspace` or a folder you pick, read-only unless you tick "Can edit files". When an agent hits its plan's usage limit, Hearth says so and offers to send the task to another agent.
- **Connectors.** Sign in once in Hearth to a service's official MCP server (Atlassian, Vercel, Figma, Supabase, Linear, Notion, Sentry, or any server that supports MCP sign-in). `hearth-mcp` keeps the tokens in your Keychain and is what each agent runs: Hearth adds a `hearth-<id>` entry to Claude Code, Codex and Gemini CLI with their own `mcp add` commands, and to the MCP config files of Cursor, Claude Desktop, Windsurf and VS Code when you tick them, so no config ever holds a token. GitHub isn't supported yet: it only accepts apps registered in advance.
- **Spaces.** Projects with their own instructions, memory, folder, connectors, default agent and scheduled jobs (`~/Hearth/spaces/`). Tasks in a space run in its folder, and Hearth writes the instructions into `CLAUDE.md`, `AGENTS.md` and `GEMINI.md` there. See [docs/spaces.md](docs/spaces.md).
- **Scheduled jobs.** Prompts that run in a space every day, on weekdays, weekly or every few hours, while Hearth is open (closing its window keeps it running). Runs missed while the Mac slept run once when Hearth opens, if they're recent enough. Each run is a conversation you can open and reply to.
- **Local models.** Pick "Local model" to run a task on a model downloaded to [Ollama](https://ollama.com) on your Mac. Hearth talks to Ollama directly (no Codex or other CLI in between), so the prompt, your memory and your files never leave the machine. The model can list, read and search files in the task's folder, and write them when "Can edit files" is on; connectors aren't available to it. See [docs/local-models.md](docs/local-models.md).
- **Pictures and videos.** Drop, paste or attach them (📎) in the composer. Hearth copies them into `~/Hearth/attachments` and hands them to the agent its own way: Codex gets images with `-i`, Claude Code opens them from the folder (`--add-dir`), Gemini CLI loads them with `@path` (videos too), and a local model gets pictures inline if it's a vision model. Only Gemini CLI can watch videos, so Auto sends a video there when it's installed. In answers, markdown images show inline, and pictures or videos an answer names (like `out/chart.png`) appear under it once it finishes; click one to see it large.
- **Task history.** Every task is saved and comes back when Hearth reopens: in its space's `history/`, or `~/Hearth/history/`.
- **Agent detection.** Finds `claude`, `codex`, `gemini` and `muse` using your login shell's PATH, and checks whether Ollama is running.

## Install

Hearth runs on macOS. You build it on your own Mac from this repo, which takes about five minutes the first time.

**You need**
- Xcode Command Line Tools: `xcode-select --install`
- Rust 1.89 or newer: install from [rustup.rs](https://rustup.rs), or run `rustup update`
- Node.js 20 or newer: from [nodejs.org](https://nodejs.org) or `brew install node`
- At least one agent, installed and signed in: [Claude Code](https://docs.claude.com/en/docs/claude-code) (`claude`), [Codex](https://github.com/openai/codex) (`codex`) or [Gemini CLI](https://github.com/google-gemini/gemini-cli) (`gemini`). Hearth uses your own subscriptions through them. [Ollama](https://ollama.com) is optional, for local models.

**Build and install**

```sh
git clone https://github.com/ruitaocchen10/hearth.git
cd hearth
npm run install-app
```

This builds `Hearth.app` with its sign-in helper inside, quits Hearth if it's open, and puts the new copy in `/Applications`, or in `~/Applications` if your Mac account isn't an administrator. Open it from Applications or Spotlight.

**First launch**
- Hearth makes `~/Hearth` for your personal context (memory.md), spaces, task history and connector list. Sign-ins for connectors go in your Keychain.
- The first time you use a connector, macOS asks whether `hearth-mcp` may use your Keychain. Choose **Always Allow**.
- An app you build yourself opens normally. If someone sends you a built `Hearth.app` instead, macOS may say it can't check it, because it isn't signed: right-click it and choose **Open**, or allow it in System Settings → Privacy & Security.

## Update

To get changes, pull them and install again:

```sh
cd hearth
git pull
npm run install-app
```

- The installed app doesn't change until you run `npm run install-app` again; pulling or editing the code alone does nothing to it.
- Your data is never touched by an update: memory.md, spaces, task history and connectors stay in `~/Hearth`, and sign-ins stay in the Keychain.
- If an update changes the sign-in helper, macOS may ask about the Keychain again. Choose **Always Allow**.
- The development app (`npm run tauri dev`) and the installed app use the same `~/Hearth`, so they see the same data. Run one at a time.

## Next

1. Images and video: attach them to prompts, and see the ones agents make.
2. GitHub, through a registered GitHub app or a token.
3. Muse Code: memory sync and connectors, once its config files are confirmed.
4. Sign and notarize the app, so it can be downloaded without building, and update itself.

## Develop

```sh
npm install
npm run build:mcp               # build the sign-in helper (once, and after changing hearth-mcp/)
npm run tauri dev               # run the app
cd src-tauri && cargo test      # sync and parsing tests
HEARTH_LIVE_AGENT=claude cargo test live_agent -- --ignored --nocapture   # one real run on your sign-in
HEARTH_LOCAL_MODEL=qwen3:8b cargo test live_local -- --ignored --nocapture   # one real run on Ollama
npm run tauri build             # build Hearth.app and a .dmg in src-tauri/target/release/bundle/
```

Set `HEARTH_HOME` to keep memory.md somewhere other than `~/Hearth`.
