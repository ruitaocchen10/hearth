# Hearth

A local desktop app (Tauri + React) that gives all your AI agents the same memory, and later the same connectors.

## What works now

- **Memory.** Edit `~/Hearth/memory.md` in the app. It saves as you type, then copies itself into:
  - Claude Code: `~/.claude/CLAUDE.md` (or `$CLAUDE_CONFIG_DIR/CLAUDE.md`)
  - Codex: `~/.codex/AGENTS.md`, or `AGENTS.override.md` when you have one, since Codex reads that first (`$CODEX_HOME` is honored)
  - Gemini CLI: `~/.gemini/GEMINI.md` (`$GEMINI_CLI_HOME` is honored)

  The copy sits between `<!-- hearth:memory:start -->` and `<!-- hearth:memory:end -->`. Text outside those markers is yours and never changes. Before the first change in each session, the old file is backed up to `~/Hearth/backups/`. Nothing syncs while memory.md still holds only the starter template.
- **Tasks.** Send a prompt to Claude Code (`claude -p`), Codex (`codex exec`), Gemini CLI (`gemini --output-format stream-json`) or Muse Code (`muse exec`, untested), each on your own sign-in. Pick an agent, let Auto choose (coding goes to Codex, everything else to Claude Code), or Compare two side by side. Answers stream in; replies continue the same agent session. Tasks run in `~/Hearth/workspace` or a folder you pick, read-only unless you tick "Can edit files". When an agent hits its plan's usage limit, Hearth says so and offers to send the task to another agent.
- **Connectors.** Sign in once in Hearth to a service's official MCP server (Atlassian, Vercel, Figma, Supabase, Linear, Notion, Sentry, or any server that supports MCP sign-in). `hearth-mcp` keeps the tokens in your Keychain and is what each agent runs: Hearth adds a `hearth-<id>` entry to Claude Code, Codex and Gemini CLI with their own `mcp add` commands, so agent configs never hold a token. GitHub isn't supported yet: it only accepts apps registered in advance.
- **Spaces.** Projects with their own instructions, memory, folder, connectors and default agent (`~/Hearth/spaces/`). Tasks in a space run in its folder, and Hearth writes the instructions into `CLAUDE.md`, `AGENTS.md` and `GEMINI.md` there. See [docs/spaces.md](docs/spaces.md).
- **Local models.** Pick "Local model" to run a task on a model downloaded to [Ollama](https://ollama.com) on your Mac. Hearth talks to Ollama directly (no Codex or other CLI in between), so the prompt, your memory and your files never leave the machine. The model can list, read and search files in the task's folder, and write them when "Can edit files" is on; connectors aren't available to it. See [docs/local-models.md](docs/local-models.md).
- **Task history.** Every task is saved and comes back when Hearth reopens: in its space's `history/`, or `~/Hearth/history/`.
- **Agent detection.** Finds `claude`, `codex`, `gemini` and `muse` using your login shell's PATH, and checks whether Ollama is running.

## Next

1. Scheduled jobs in spaces, with catch-up when Hearth opens after a missed run.
2. GitHub, through a registered GitHub app or a token.
3. Muse Code: memory sync and connectors, once its config files are confirmed.
4. Ship hearth-mcp inside the app bundle (it's built separately for now: `cd hearth-mcp && cargo build --release`).

## Develop

```sh
npm install
npm run tauri dev               # run the app
cd src-tauri && cargo test      # sync and parsing tests
HEARTH_LIVE_AGENT=claude cargo test live_agent -- --ignored --nocapture   # one real run on your sign-in
HEARTH_LOCAL_MODEL=qwen3:8b cargo test live_local -- --ignored --nocapture   # one real run on Ollama
npm run tauri build             # build a .app / .dmg
```

Set `HEARTH_HOME` to keep memory.md somewhere other than `~/Hearth`.
