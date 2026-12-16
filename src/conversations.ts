import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { historyApi, tasksApi, type AgentId, type Attachment, type AgentStatus, type FailKind, type TaskEvent } from "./api";
import { rememberResolved, type Prefs, type Target } from "./models";

export type Choice = "auto" | AgentId | "compare";

export type Run = {
  id: string;
  agent: AgentId;
  model: string | null;
  /** The exact model the agent reported running, e.g. claude-sonnet-5-5. */
  resolvedModel?: string | null;
  effort: string | null;
  status: "running" | "done" | "failed";
  text: string;
  tools: string[];
  /** What the user did with each setup change the agent proposed, by its position. */
  proposals?: Record<number, "applied" | "discarded">;
  usage: string | null;
  error: { kind: FailKind; message: string } | null;
  costUsd: number | null;
  startedAt: number;
  endedAt: number | null;
};

export type Turn = { id: string; prompt: string; runs: Run[]; note: string | null; attachments?: Attachment[] };

export type Conversation = {
  id: string;
  title: string;
  /** The space the task runs in, or null for a task on its own. */
  spaceId: string | null;
  createdAt: number;
  cwd: string;
  allowEdits: boolean;
  turns: Turn[];
  /** Each agent and model's session, so the next turn continues where it left off. */
  sessions: Record<string, string>;
  /** Set when a scheduled job started this conversation. */
  job?: { id: string; name: string };
};

export const AGENT_NAMES: Record<AgentId, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  muse: "Muse Code",
  local: "Local model",
};

const id = () => crypto.randomUUID();

/** Comparing Opus with Fable is two sessions of one agent, so sessions are per model too. */
const sessionKey = (t: Target) => `${t.agent}|${t.model ?? ""}`;

const CODE_WORDS =
  /\b(code|coding|bug|fix|refactor|function|class|repo|repository|test|tests|compile|build|stack ?trace|implement|typescript|javascript|python|rust|swift|sql|script|regex|api|endpoint|commit|diff|lint)\b/i;

/** The conversation before `turn`, for a local model, which keeps no session of its own.
 *  Each earlier turn gives its prompt and the answer it got: from the same model if it
 *  answered, else from whichever agent did, so a switch to a local model keeps the thread. */
export function historyFor(conv: Conversation, turn: Turn, target: Target): { role: "user" | "assistant"; content: string }[] {
  const out: { role: "user" | "assistant"; content: string }[] = [];
  for (const t of conv.turns) {
    if (t.id === turn.id) break;
    const answered = t.runs.filter((r) => r.status === "done" && r.text);
    const answer = answered.find((r) => r.agent === target.agent && r.model === target.model) ?? answered[0];
    out.push({ role: "user", content: t.prompt });
    if (answer) out.push({ role: "assistant", content: answer.text });
  }
  return out;
}

/** Auto: coding to Codex, everything else to Claude Code, falling back to whichever is installed. */
export function chooseAuto(prompt: string, agents: AgentStatus[]): { agent: AgentId; why: string } {
  const has = (a: AgentId) => agents.some((x) => x.id === a && x.installed);
  const wantsCodex = CODE_WORDS.test(prompt);
  const first: AgentId = wantsCodex ? "codex" : "claude";
  const second: AgentId = wantsCodex ? "claude" : "codex";
  if (has(first)) return { agent: first, why: wantsCodex ? "looks like coding" : "writing, planning and questions" };
  return { agent: second, why: `${AGENT_NAMES[first]} isn't installed` };
}

function applyEvent(run: Run, e: TaskEvent): Run {
  switch (e.event) {
    case "text":
      return { ...run, text: run.text + e.data.delta };
    case "message":
      return { ...run, text: run.text ? `${run.text}\n\n${e.data.text}` : e.data.text };
    case "tool":
      return { ...run, tools: [...run.tools, e.data.label] };
    case "usage":
      return { ...run, usage: e.data.label };
    case "done":
      return { ...run, status: "done", costUsd: e.data.costUsd, endedAt: Date.now() };
    case "failed":
      return { ...run, status: "failed", error: e.data, endedAt: Date.now() };
    case "model":
      rememberResolved(run.agent, run.model, e.data.id);
      return { ...run, resolvedModel: e.data.id };
    case "session":
      return run;
  }
}

function titleFrom(prompt: string, attachments: Attachment[]) {
  const line = prompt.trim().split("\n")[0] || (attachments[0] ? attachments[0].name : "Untitled");
  return line.length > 48 ? `${line.slice(0, 46)}…` : line;
}

/** A saved task as it comes back from disk. A run that was going when Hearth
 *  closed can't be picked up again, so it shows as stopped. */
function restore(raw: unknown): Conversation | null {
  const c = raw as Partial<Conversation> | null;
  if (!c || typeof c.id !== "string" || !Array.isArray(c.turns)) return null;
  return {
    id: c.id,
    title: c.title ?? "Untitled",
    spaceId: c.spaceId ?? null,
    createdAt: c.createdAt ?? 0,
    cwd: c.cwd ?? "",
    allowEdits: c.allowEdits ?? false,
    sessions: c.sessions ?? {},
    job: c.job,
    turns: c.turns.map((t) => ({
      ...t,
      runs: t.runs.map((r) =>
        r.status === "running"
          ? { ...r, status: "failed" as const, error: { kind: "stopped" as const, message: "Hearth closed while this was running." }, endedAt: r.endedAt ?? r.startedAt }
          : r,
      ),
    })),
  };
}

/** A conversation sent while it runs: unlike one loaded from disk, its running runs are live. */
function restoreLive(raw: unknown): Conversation | null {
  const c = raw as Partial<Conversation> | null;
  if (!c || typeof c.id !== "string" || !Array.isArray(c.turns)) return null;
  return {
    id: c.id, title: c.title ?? "Untitled", spaceId: c.spaceId ?? null, createdAt: c.createdAt ?? 0, cwd: c.cwd ?? "",
    allowEdits: c.allowEdits ?? false, sessions: c.sessions ?? {}, job: c.job, turns: c.turns,
  };
}

const SAVE_DELAY_MS = 600;

export function useConversations() {
  const [conversations, setConversations] = useState<Conversation[]>([]);
  const ref = useRef(conversations);
  ref.current = conversations;

  /** The version of each task last written to disk. */
  const savedRef = useRef(new Map<string, Conversation>());
  const timers = useRef(new Map<string, number>());

  // Load saved tasks once. Ones started before loading finished stay on top.
  useEffect(() => {
    historyApi
      .list()
      .then((saved) => {
        const restored = saved.map(restore).filter((c): c is Conversation => c !== null);
        restored.sort((a, b) => b.createdAt - a.createdAt);
        setConversations((now) => [...now, ...restored.filter((r) => !now.some((c) => c.id === r.id))]);
        restored.forEach((c) => savedRef.current.set(c.id, c));
      })
      .catch(() => {});
  }, []);

  // Scheduled jobs run in the background; Hearth sends each one here as it streams.
  // What arrives is already saved, so it isn't written back.
  useEffect(() => {
    const off = listen<unknown>("conversation-saved", (e) => {
      const c = restoreLive(e.payload);
      if (!c) return;
      savedRef.current.set(c.id, c);
      setConversations((all) => (all.some((x) => x.id === c.id) ? all.map((x) => (x.id === c.id ? c : x)) : [c, ...all]));
    });
    return () => {
      off.then((f) => f());
    };
  }, []);

  // Save each task a moment after it last changed; a streaming answer changes it often.
  useEffect(() => {
    for (const c of conversations) {
      if (savedRef.current.get(c.id) === c) continue;
      window.clearTimeout(timers.current.get(c.id));
      timers.current.set(
        c.id,
        window.setTimeout(() => {
          const latest = ref.current.find((x) => x.id === c.id);
          if (!latest) return;
          savedRef.current.set(latest.id, latest);
          historyApi.save(latest.spaceId, latest).catch(() => {});
        }, SAVE_DELAY_MS),
      );
    }
  }, [conversations]);

  const update = useCallback((convId: string, fn: (c: Conversation) => Conversation) => {
    setConversations((all) => all.map((c) => (c.id === convId ? fn(c) : c)));
  }, []);

  const updateRun = useCallback(
    (convId: string, runId: string, fn: (r: Run) => Run) =>
      update(convId, (c) => ({
        ...c,
        turns: c.turns.map((t) => ({ ...t, runs: t.runs.map((r) => (r.id === runId ? fn(r) : r)) })),
      })),
    [update],
  );

  /** Starts one agent on a turn of a conversation. Takes the objects, not ids,
   *  so it works on a turn that was added in this same tick. */
  const startRun = useCallback(
    (conv: Conversation, turn: Turn, target: Target) => {
      const run: Run = {
        id: id(), agent: target.agent, model: target.model, effort: target.effort, status: "running", text: "",
        tools: [], usage: null, error: null, costUsd: null, startedAt: Date.now(), endedAt: null,
      };
      const key = sessionKey(target);
      update(conv.id, (c) => ({
        ...c,
        turns: c.turns.map((t) => (t.id === turn.id ? { ...t, runs: [...t.runs, run] } : t)),
      }));
      tasksApi
        .run(
          {
            runId: run.id, agent: target.agent, prompt: turn.prompt, cwd: conv.cwd, allowEdits: conv.allowEdits,
            resume: conv.sessions[key] ?? null, model: target.model, effort: target.effort, spaceId: conv.spaceId,
            history: target.agent === "local" ? historyFor(ref.current.find((c) => c.id === conv.id) ?? conv, turn, target) : null,
            attachments: turn.attachments?.length ? turn.attachments.map((a) => a.path) : null,
          },
          (e) => {
            if (e.event === "session") {
              update(conv.id, (c) => ({ ...c, sessions: { ...c.sessions, [key]: e.data.id } }));
            }
            updateRun(conv.id, run.id, (r) => (r.status === "running" ? applyEvent(r, e) : r));
          },
        )
        .catch((err) =>
          updateRun(conv.id, run.id, (r) => ({ ...r, status: "failed", error: { kind: "failed", message: String(err) }, endedAt: Date.now() })),
        );
    },
    [update, updateRun],
  );

  /** Sends the same turn to another agent, e.g. after a usage limit. */
  const retryIn = useCallback(
    (convId: string, turnId: string, target: Target) => {
      const conv = ref.current.find((c) => c.id === convId);
      const turn = conv?.turns.find((t) => t.id === turnId);
      if (conv && turn) startRun(conv, turn, target);
    },
    [startRun],
  );

  /** Sends a prompt, starting a new conversation when `convId` is null. Returns the conversation id. */
  const send = useCallback(
    (
      convId: string | null,
      prompt: string,
      choice: Choice,
      agents: AgentStatus[],
      setup: { cwd: string; allowEdits: boolean; prefs: Prefs; compare: [Target, Target]; spaceId: string | null },
      attachments: Attachment[] = [],
    ) => {
      let note: string | null = null;
      let targets: Target[];
      const withPrefs = (agent: AgentId): Target => ({ agent, ...setup.prefs[agent] });
      const hasVideo = attachments.some((a) => a.kind === "video");
      if (choice === "auto" && hasVideo && agents.some((a) => a.id === "gemini" && a.installed)) {
        targets = [withPrefs("gemini")];
        note = "Auto picked Gemini CLI: it's the one that can watch videos";
      } else if (choice === "auto") {
        const pick = chooseAuto(prompt, agents);
        targets = [withPrefs(pick.agent)];
        note = `Auto picked ${AGENT_NAMES[pick.agent]}: ${pick.why}`;
      } else if (choice === "compare") {
        targets = setup.compare;
      } else {
        targets = [withPrefs(choice)];
      }
      const turn: Turn = { id: id(), prompt, runs: [], note, ...(attachments.length ? { attachments } : {}) };
      const existing = convId ? ref.current.find((c) => c.id === convId) : undefined;
      let conv: Conversation;
      if (existing) {
        conv = { ...existing, turns: [...existing.turns, turn] };
        update(existing.id, (c) => ({ ...c, turns: [...c.turns, turn] }));
      } else {
        conv = {
          id: id(), title: titleFrom(prompt, attachments), spaceId: setup.spaceId, createdAt: Date.now(),
          cwd: setup.cwd, allowEdits: setup.allowEdits, turns: [turn], sessions: {},
        };
        setConversations((all) => [conv, ...all]);
      }
      targets.forEach((t) => startRun(conv, turn, t));
      return conv.id;
    },
    [startRun, update],
  );

  const stop = useCallback((runId: string) => tasksApi.stop(runId), []);

  const setProposal = useCallback(
    (convId: string, runId: string, index: number, status: "applied" | "discarded") =>
      updateRun(convId, runId, (r) => ({ ...r, proposals: { ...r.proposals, [index]: status } })),
    [updateRun],
  );

  return { conversations, send, retryIn, stop, setProposal };
}
