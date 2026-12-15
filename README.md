# Switchboard

A local desktop app (Tauri + React) that gives all your AI agents the same memory, and later the same connectors.

## What works now

- **Memory.** Edit `~/Switchboard/memory.md` in the app. It saves as you type, then copies itself into:
  - Claude Code: `~/.claude/CLAUDE.md` (or `$CLAUDE_CONFIG_DIR/CLAUDE.md`)
  - Codex: `~/.codex/AGENTS.md`, or `AGENTS.override.md` when you have one, since Codex reads that first (`$CODEX_HOME` is honored)

  The copy sits between `<!-- switchboard:memory:start -->` and `<!-- switchboard:memory:end -->`. Text outside those markers is yours and never changes. Before the first change in each session, the old file is backed up to `~/Switchboard/backups/`. Nothing syncs while memory.md still holds only the starter template.
- **Agent detection.** Finds `claude`, `codex` and `muse` using your login shell's PATH.

## Next

1. Tasks: run a prompt through `claude -p`, `codex exec` or `muse exec`, with an agent picker and compare mode.
2. Connectors: one MCP connector library, switched on per agent.
3. Muse Code memory sync, once its instructions file is confirmed.

## Develop

```sh
npm install
npm run tauri dev               # run the app
cd src-tauri && cargo test      # sync logic tests
npm run tauri build             # build a .app / .dmg
```

Set `SWITCHBOARD_HOME` to keep memory.md somewhere other than `~/Switchboard`.
