# Local models

A task can run on a model downloaded to Ollama on your Mac instead of a hosted agent. Nothing it sees (the prompt, your memory.md, a space's instructions and memory, the files it reads) leaves the machine.

## Set up

1. Install Ollama from ollama.com and open it, or run `ollama serve`.
2. Download a model that supports tool calling, for example `ollama pull qwen3:8b`. Models without tool support still answer, but can't look at files.
3. In Hearth, open the agent menu and pick **Local model**, then a model. "Default" means the first downloaded model.

Hearth finds Ollama at `http://127.0.0.1:11434`, or at `OLLAMA_HOST` when that is set. The sidebar shows a green Ollama dot while it is running.

## How it works

Hearth calls Ollama's HTTP API itself: `/api/tags` lists the downloaded models, and `/api/chat` streams each answer. There is no CLI in between.

- **Context.** Each request carries a system prompt with your memory.md (unless it is still the template) and, in a space, its instructions and memory. The context window is raised to 16,384 tokens (`num_ctx`), above Ollama's small default.
- **Conversation.** Ollama keeps no sessions, so Hearth sends the earlier turns with each request. A follow-up in a task stays on the local model unless you pick another agent.
- **Tools.** Hearth runs the tool loop: `list_files`, `read_file` and `search_files`, plus `write_file` and `append_file` when "Can edit files" is on. Paths must stay inside the task's folder (the space's `files/` in a space). Absolute paths, `..` and symlinks that lead outside are refused. A task stops after 25 tool steps.
- **Memory in spaces.** In a space set to add memory directly, the model can append to `MEMORY.md` when edits are allowed.
- **Not included.** Connectors (MCP servers) aren't offered to local models yet. Auto and Compare don't pick the local model on their own.

## Test

```sh
cd src-tauri
cargo test local                                              # parsing, paths, and a full run against a fake Ollama
HEARTH_LOCAL_MODEL=qwen3:8b cargo test live_local -- --ignored --nocapture   # one real run
```
