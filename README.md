# Hearth

A local desktop app (Tauri + React) that gives all your AI agents the same memory, and later the same connectors.

## What works now

- **Memory.** Edit `~/Hearth/memory.md` in the app. It saves as you type, then copies itself into:
  - Claude Code: `~/.claude/CLAUDE.md` (or `$CLAUDE_CONFIG_DIR/CLAUDE.md`)
  - Codex: `~/.codex/AGENTS.md`, or `AGENTS.override.md` when you have one, since Codex reads that first (`$CODEX_HOME` is honored)

  The copy sits between `<!-- hearth:memory:start -->` and `<!-- hearth:memory:end -->`. Text outside those markers is yours and never changes. Before the first change in each session, the old file is backed up to `~/Hearth/backups/`. Nothing syncs while memory.md still holds only the starter template.
- **Tasks.** Send a prompt to Claude Code (`claude -p`), Codex (`codex exec`) or Muse Code (`muse exec`, untested), each on your own sign-in. Pick an agent, let Auto choose (coding goes to Codex, everything else to Claude Code), or Compare two side by side. Answers stream in; replies continue the same agent session. Tasks run in `~/Hearth/workspace` or a folder you pick, read-only unless you tick "Can edit files". When an agent hits its plan's usage limit, Hearth says so and offers to send the task to another agent.
- **Agent detection.** Finds `claude`, `codex` and `muse` using your login shell's PATH.

## Next

1. Keep task history between launches (it's in memory only for now).
2. Connectors: one MCP connector library, switched on per agent.
3. Muse Code memory sync, once its instructions file is confirmed.

## Develop

```sh
npm install
npm run tauri dev               # run the app
cd src-tauri && cargo test      # sync and parsing tests
HEARTH_LIVE_AGENT=claude cargo test live_agent -- --ignored --nocapture   # one real run on your sign-in
npm run tauri build             # build a .app / .dmg
```

Set `HEARTH_HOME` to keep memory.md somewhere other than `~/Hearth`.
