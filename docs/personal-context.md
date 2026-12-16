# Personal context

Your personal context is one page about you: who you are, how you like to work, what you're working on, and what no AI should ever do. You write it once in Hearth (`~/Hearth/memory.md`) and every AI app you use gets it. Spaces add their own context on top of it and never replace it.

## How it reaches each app

| Apps | How | Loaded |
|---|---|---|
| Claude Code, Codex, Gemini CLI, Windsurf, files you add | Hearth writes it into the instruction file the app reads | Every conversation, always |
| Cursor, Claude Desktop, Windsurf, VS Code | The app runs `hearth-mcp context` over MCP and asks Hearth for it | Usually; depends on the app |
| ChatGPT, Claude and Gemini on the web | You copy it from Hearth and paste it into their settings | Until you change it |

Windsurf appears twice on purpose: its global rules file is loaded every time, and its MCP config can also run your connectors.

### Instruction files

Hearth writes the page between `<!-- hearth:memory:start -->` and `<!-- hearth:memory:end -->`. Text outside those markers is yours and never changes. Each file is backed up to `~/Hearth/backups/` before Hearth first changes it in a session. Removing a file you added takes Hearth's block out of it and leaves the rest.

Files you add are listed in `~/Hearth/context-files.json`.

### Over MCP

Switching an app on adds this to its MCP config file:

```json
"hearth-context": { "command": "/Users/you/Hearth/bin/hearth-mcp", "args": ["context"] }
```

(VS Code's `mcp.json` uses `"servers"` and adds `"type": "stdio"`; other apps use `"mcpServers"`.) Hearth backs the file up before it first changes it, and leaves alone a file that isn't plain JSON, such as one with comments.

`hearth-mcp context` reads `memory.md` fresh for every request, so the app always gets the current version. It offers it four ways, since apps support different parts of MCP:

1. **Server instructions.** Sent when the app connects. Apps that use them, such as Claude Code, put them in the model's prompt, so the context is there without the model asking. Pages over 6,000 characters are cut here and the model is told to fetch the rest.
2. **The `get_personal_context` tool,** described as "call this at the start of a conversation". Models usually do, but they decide.
3. **The `hearth://personal-context` resource,** for apps that let you attach resources (Claude Desktop does this by hand).
4. **The `personal-context` prompt,** which some apps show as a slash command.

Restart an app after switching it on: apps read their MCP config when they start.

### Connectors in these apps

The same apps can use your Hearth connectors. Tick them on the Connectors page and Hearth adds `hearth-<id>` entries that run `hearth-mcp serve <id>`, the same helper Claude Code, Codex and Gemini CLI use, with the sign-in kept in your Keychain.

## Not yet

- Zed: its settings file usually has comments, which Hearth won't rewrite.
- Cursor and Copilot rules inside a project: add the file by path (for example `.github/copilot-instructions.md`) under "Loaded every time".
