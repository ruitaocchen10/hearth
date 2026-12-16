# Spaces

Status: first version and scheduled jobs built. Add-ons are next.

## What a space is

A space is a project you set up once and come back to, like a project in Claude or ChatGPT. It holds the instructions, memory, files, connectors and schedule for one area of your life or work, so every task you run in it starts with that context already in place.

Spaces aren't built for any one use. A social media space, a workout space, a job search space and a codebase space are all set up the same way. What makes them different is what you put in them and which add-ons you turn on.

## Core: what every space has

| Part | What it is | Where it lives |
|---|---|---|
| **Name and icon** | How it shows up in the sidebar. | `space.json` |
| **Instructions** | How agents should work in this space: goals, tone, rules, what to ask before doing. You write and own them. | `instructions.md` |
| **Memory** | What the space has learned: decisions, facts, what worked. By default agents add to it themselves; a space can switch to "agents suggest, you add". You can edit or remove anything. | `files/MEMORY.md` |
| **Files** | Reference material and work in progress. It's also the folder tasks run in. | `files/` |
| **Connectors** | Which of your signed-in connectors this space can use. A space gets none until you turn them on. | `space.json` |
| **Default agent** | Which agent and model the space's tasks use unless you pick another (Claude Code, Codex, Gemini CLI, Muse, a local model or Auto). | `space.json` |
| **Scheduled jobs** | Prompts that run on a schedule inside the space, such as "every weekday at 8am, draft three posts from this week's notes". | `space.json` |
| **History** | Every task run in the space, saved so you can reopen it. | `history/` |

Your personal memory (`~/Hearth/memory.md`) still applies everywhere. A space adds to it and never replaces it.

### On disk

```
~/Hearth/spaces/<space-id>/
  space.json        name, connectors, default agent, memory mode, scheduled jobs
  jobs-state.json   when each job last ran, and how it went
  instructions.md
  files/            tasks run here
    MEMORY.md       the space's memory, in the folder so agents can update it
    CLAUDE.md       Hearth writes the instructions into a marked block here
    AGENTS.md       and here; your own text outside the block is kept
  history/          one file per task
```

Everything is plain files you can open, back up or put in git.

## How it fits what Hearth does today

- **Instructions and memory reach the agents through files they already read.** A task in a space runs with `files/` as its folder. Before it starts, Hearth writes the space's instructions, and how to use its memory, into `files/CLAUDE.md`, `files/AGENTS.md` and `files/GEMINI.md` inside a marked block (`<!-- hearth:space:start -->`). Claude Code, Codex and Gemini CLI read those as project instructions on their own, on top of your global files, so agents need no special handling and nothing global changes.
- **Memory is a file in the space's folder.** The block tells agents to read `MEMORY.md` and, in the default mode, to add short bullets to it. An agent can only write it when the task has "Can edit files" on. In suggest mode, agents end their answer with "Memory suggestions" and leave the file alone.
- **Connectors stay signed in once.** A space only decides which ones its tasks may use. Today `entries_for(agent)` picks the connectors switched on for an agent. In a space that becomes: switched on for the agent *and* allowed in the space. Claude Code's run already allows tools by name (`--allowedTools`); a Gemini CLI run gets a policy file (`--policy`) that allows just those servers. Codex and Muse need checking (see Open questions).
- **Tasks keep working as they do now.** "New task" outside any space works as today. Inside a space it uses the space's folder, agent and connectors.
- **History.** Spaces need saved history, which is already the first item under "Next" in the README. Build it for all tasks, store it per space, and keep tasks run outside any space in `~/Hearth/history/`.

## Add-ons (later)

Add-ons are optional features you turn on for a single space. The core stays small, and add-ons let a space grow into a small app for what it's used for. Examples:

- **Approval queue:** scheduled jobs put their output up for review instead of acting. This matters for anything that posts or sends.
- **Dashboard:** charts from data the space keeps, such as workout progress or post performance.
- **Visual preview:** shows what a post, page or video will look like before it goes out.
- **Library:** drafts, approved items and an archive, for content spaces.
- **Guardrails:** limits such as "at most 2 posts a day" or "never post without approval".

An add-on is a piece of interface plus, where it needs one, a convention for files in the space (for example `queue/` for the approval queue). The add-on design waits until two or three have been built by hand.

## Example: a social media space

- Instructions: voice, topics, what each platform is for, "never post without my approval".
- Connectors: Buffer for X and YouTube, a different Instagram connector, a video editing connector.
- Jobs: weekdays at 8am, draft posts from new notes in `files/notes/`.
- Add-ons: approval queue, preview.

A workout space would use the same core with different contents: a training plan in the instructions, logs in `files/`, a weekly review job, and the dashboard add-on.

## First version (built)

1. Create, rename and delete spaces, in their own sidebar section above Recents. Deleting moves the space to `~/Hearth/trash/`.
2. A space page with its settings (default agent, connectors, memory mode), its tasks, and editors for instructions and memory that save as you type.
3. Tasks run inside a space, with its folder, default agent and connectors.
4. Saved history for every task: in the space's `history/`, or `~/Hearth/history/` for tasks outside a space. A task that was running when Hearth closed shows as stopped.

## Scheduled jobs (built)

A job is a prompt that runs in the space on a schedule: every day, weekdays, one day a week, or every 1 to 12 hours, at a local time. Each has its own agent (or the space's default), "Can edit files" setting, and on/off switch. Add one under **Scheduled jobs** on the space's page, or ask in the space ("every Monday at 9, summarize last week's notes") and apply the card the agent proposes (`jobAdd`).

- **Where it runs.** On this Mac, through Hearth, while Hearth is open. Closing the window keeps Hearth running so jobs still run; Quit (⌘Q) stops it, and clicking the Dock icon brings the window back.
- **How a run looks.** Each run is a conversation in the space, marked "Scheduled", that streams like any task and can be replied to. The job's row shows when it's next due and how the last run went, with a link to it. **Run now** runs it outside the schedule.
- **Catch-up.** Hearth checks every 20 seconds and once a few seconds after it opens. If runs were due while the Mac slept or Hearth was closed, only the most recent one runs, and only if it's not older than the job allows (within an hour, 12 hours (the default), a day, always, or never). Older ones are marked skipped. A new job waits for its first time instead of firing for one that passed before it was made. A paused job skips its times quietly, so switching it back on doesn't set off an old one.
- **On disk.** Jobs are in `space.json`; what happened last is in `jobs-state.json`, so saving the space from the UI never overwrites it.

Not yet: notifications when a job finishes, running while Hearth is quit (a launch agent), and jobs outside spaces.

## Open questions

1. **Limiting connectors per space for Codex and Muse.** Hearth registers connectors with each agent globally (`mcp add`). Claude Code can be held to a set per run. Codex and Muse may need a per-run config override instead, which needs checking against each CLI.
2. **Running one space with several agents.** Is one default agent per space enough, or should a job be able to name its own?

## Setting up a space by asking

A space's page leads with a message box and its conversations; settings, instructions and memory sit in a side panel.

Any conversation in a space can change its setup. The space's block in `CLAUDE.md` and `AGENTS.md` lists the current setup (default agent, allowed connectors, the connectors set up in Hearth, memory mode) and tells the agent to propose changes as a fenced `hearth-space` JSON block at the end of its answer. Keys: `defaultAgent`, `connectors` (the full allowed list), `memoryMode`, `instructions` (the full new text), `memoryAdd` (bullets).

Hearth removes the block from the answer and shows it as a card listing each change against the space as it is now, with **Apply** and **Discard**. Nothing changes until the user applies it. Unknown keys and values are dropped, connectors that aren't set up in Hearth are skipped and named, and a block that isn't valid JSON stays visible in the answer. This works the same with every agent, since it needs no tools.
