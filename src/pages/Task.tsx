import { useEffect, useRef, useState } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { AgentId, AgentStatus } from "../api";
import { AGENT_NAMES, type Choice, type Conversation, type Run } from "../conversations";
import { Icon } from "../components/Icon";

type Props = {
  conversation: Conversation | null;
  agents: AgentStatus[];
  defaultCwd: string;
  onSend: (prompt: string, choice: Choice, options: { cwd: string; allowEdits: boolean }) => void;
  onRetry: (turnId: string, agent: AgentId) => void;
  onStop: (runId: string) => void;
};

const CHOICES: { id: Choice; label: string; note: (a: AgentStatus[]) => string }[] = [
  { id: "auto", label: "Auto", note: () => "Coding to Codex, everything else to Claude Code" },
  { id: "claude", label: "Claude Code", note: (a) => installedNote(a, "claude", "Your Claude subscription") },
  { id: "codex", label: "Codex", note: (a) => installedNote(a, "codex", "Your ChatGPT sign-in") },
  { id: "muse", label: "Muse Code", note: (a) => installedNote(a, "muse", "Your Meta developer account") },
  { id: "compare", label: "Compare", note: () => "Claude Code and Codex side by side" },
];

function installedNote(agents: AgentStatus[], id: AgentId, ok: string) {
  return agents.find((a) => a.id === id)?.installed ? ok : "Not installed";
}

const homeRelative = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

export function TaskPage({ conversation, agents, defaultCwd, onSend, onRetry, onStop }: Props) {
  const [prompt, setPrompt] = useState("");
  const [choice, setChoice] = useState<Choice>("auto");
  const [menuOpen, setMenuOpen] = useState(false);
  const [cwd, setCwd] = useState(defaultCwd);
  const [allowEdits, setAllowEdits] = useState(false);
  const endRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  useEffect(() => setCwd(defaultCwd), [defaultCwd]);

  // A conversation keeps the folder and edit setting it started with.
  const lockedCwd = conversation?.cwd ?? cwd;
  const lockedEdits = conversation?.allowEdits ?? allowEdits;
  const running = conversation?.turns.some((t) => t.runs.some((r) => r.status === "running")) ?? false;

  const lastTurn = conversation?.turns[conversation.turns.length - 1];
  const scrollKey = lastTurn ? lastTurn.runs.map((r) => r.text.length + r.tools.length + r.status).join("|") : "";
  useEffect(() => endRef.current?.scrollIntoView({ block: "end" }), [conversation?.turns.length, scrollKey]);
  useEffect(() => inputRef.current?.focus(), [conversation?.id]);

  const submit = () => {
    const text = prompt.trim();
    if (!text || running) return;
    onSend(text, choice, { cwd: lockedCwd, allowEdits: lockedEdits });
    setPrompt("");
  };

  const pickFolder = async () => {
    const dir = await openDialog({ directory: true, defaultPath: cwd });
    if (typeof dir === "string") setCwd(dir);
  };

  const label = CHOICES.find((c) => c.id === choice)?.label ?? "Auto";

  const composer = (
    <div className="composer-wrap">
      {menuOpen && (
        <div className="menu" role="menu" aria-label="Choose an agent">
          {CHOICES.map((c) => (
            <button
              key={c.id}
              role="menuitemradio"
              aria-checked={choice === c.id}
              className="menu__item"
              onClick={() => {
                setChoice(c.id);
                setMenuOpen(false);
                inputRef.current?.focus();
              }}
            >
              <span className="menu__text">
                <span className="menu__label">{c.label}</span>
                <span className="menu__note">{c.note(agents)}</span>
              </span>
              {choice === c.id && <span className="menu__check" aria-hidden="true">✓</span>}
            </button>
          ))}
        </div>
      )}
      <div className="composer">
        <label htmlFor="prompt" className="visually-hidden">Message</label>
        <textarea
          id="prompt"
          ref={inputRef}
          rows={2}
          value={prompt}
          placeholder={conversation ? "Reply…" : "Ask any of your agents…"}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              submit();
            }
          }}
        />
        <div className="composer__bar">
          <button className="btn btn--pill" onClick={pickFolder} disabled={!!conversation} title={lockedCwd}>
            <Icon name="folder" size={15} />
            {homeRelative(lockedCwd).split("/").pop() || "~"}
          </button>
          <label className={`toggle${conversation ? " toggle--locked" : ""}`}>
            <input type="checkbox" checked={lockedEdits} disabled={!!conversation} onChange={(e) => setAllowEdits(e.target.checked)} />
            Can edit files
          </label>
          <span className="spacer" />
          <button className="btn btn--ghost" aria-haspopup="menu" aria-expanded={menuOpen} onClick={() => setMenuOpen((o) => !o)}>
            {label}
            <Icon name="chevron" size={14} stroke={2} />
          </button>
          <button className="send" aria-label="Send" onClick={submit} disabled={!prompt.trim() || running}>
            <Icon name="arrowUp" size={16} stroke={2.2} />
          </button>
        </div>
      </div>
      <div className="composer__note">
        Runs on this Mac in {homeRelative(lockedCwd)}, with your memory.md.{" "}
        {lockedEdits ? "Agents can edit files in this folder." : "Agents can read but not change files."}
      </div>
    </div>
  );

  if (!conversation) {
    return (
      <main className="page page--center">
        <div className="empty">
          <h1 className="empty__title">What should your agents do?</h1>
          {composer}
        </div>
      </main>
    );
  }

  return (
    <main className="page">
      <header className="topbar">
        <span className="crumb">{conversation.title}</span>
        <span className="topbar__status">{homeRelative(conversation.cwd)}</span>
      </header>
      <div className="thread">
        {conversation.turns.map((turn) => {
          const used = new Set(turn.runs.map((r) => r.agent));
          return (
            <section key={turn.id} className="turn">
              <div className="bubble">{turn.prompt}</div>
              {turn.note && <div className="turn__note">{turn.note}</div>}
              <div className={turn.runs.length > 1 ? "runs runs--compare" : "runs"}>
                {turn.runs.map((run) => (
                  <RunView
                    key={run.id}
                    run={run}
                    compare={turn.runs.length > 1}
                    alternatives={(["claude", "codex"] as AgentId[]).filter(
                      (a) => !used.has(a) && agents.some((x) => x.id === a && x.installed),
                    )}
                    onRetry={(a) => onRetry(turn.id, a)}
                    onStop={() => onStop(run.id)}
                  />
                ))}
              </div>
            </section>
          );
        })}
        <div ref={endRef} />
      </div>
      <div className="dock">{composer}</div>
    </main>
  );
}

function RunView({ run, compare, alternatives, onRetry, onStop }: {
  run: Run;
  compare: boolean;
  alternatives: AgentId[];
  onRetry: (agent: AgentId) => void;
  onStop: () => void;
}) {
  const seconds = run.endedAt ? Math.max(1, Math.round((run.endedAt - run.startedAt) / 1000)) : null;
  return (
    <article className={compare ? "run run--card" : "run"} aria-busy={run.status === "running"}>
      <header className="run__head">
        <span className={`avatar avatar--${run.agent}`} aria-hidden="true">{AGENT_NAMES[run.agent][0]}</span>
        <span className="run__name">{AGENT_NAMES[run.agent]}</span>
        {run.status === "running" && <span className="tag tag--blue">Working…</span>}
        {run.status === "done" && seconds && <span className="muted small">{seconds}s</span>}
        {run.status === "running" && (
          <button className="btn btn--small" onClick={onStop}>Stop</button>
        )}
      </header>

      {run.tools.length > 0 && (
        <details className="tools">
          <summary>{toolSummary(run.tools)}</summary>
          <ul>
            {run.tools.map((t, i) => (
              <li key={i}><code>{t}</code></li>
            ))}
          </ul>
        </details>
      )}

      {run.text && (
        <div className="prose">
          <Markdown
            remarkPlugins={[remarkGfm]}
            components={{
              a: ({ href, children }) => (
                <a
                  href={href}
                  onClick={(e) => {
                    e.preventDefault();
                    if (href) openUrl(href);
                  }}
                >
                  {children}
                </a>
              ),
            }}
          >
            {run.text}
          </Markdown>
        </div>
      )}
      {run.status === "running" && !run.text && <div className="muted">Thinking…</div>}

      {run.error && <FailureView kind={run.error.kind} message={run.error.message} agent={run.agent} />}

      <footer className="run__foot">
        {run.usage && <span className="muted small">{run.usage}</span>}
        {run.status !== "running" && run.text && (
          <button className="btn btn--small" onClick={() => navigator.clipboard.writeText(run.text)}>Copy</button>
        )}
        {run.status !== "running" &&
          alternatives.map((a) => (
            <button key={a} className={`btn btn--small${run.error?.kind === "limit" ? " btn--primary" : ""}`} onClick={() => onRetry(a)}>
              {run.error ? `Send to ${AGENT_NAMES[a]} instead` : `Try in ${AGENT_NAMES[a]}`}
            </button>
          ))}
      </footer>
    </article>
  );
}

function toolSummary(tools: string[]) {
  return tools.length === 1 ? tools[0] : `${tools.length} steps: ${tools.slice(0, 2).join(", ")}${tools.length > 2 ? "…" : ""}`;
}

function FailureView({ kind, message, agent }: { kind: string; message: string; agent: AgentId }) {
  const name = AGENT_NAMES[agent];
  const plan = agent === "claude" ? "Claude" : agent === "codex" ? "ChatGPT" : "Meta";
  const headline =
    kind === "limit" ? `${name} hit your ${plan} plan's usage limit.`
    : kind === "auth" ? `${name} needs you to sign in.`
    : kind === "not_installed" ? `${name} isn't installed.`
    : kind === "stopped" ? "Stopped."
    : `${name} stopped with an error.`;
  const hint =
    kind === "auth" ? `Open Terminal and run \`${agent === "claude" ? "claude" : agent === "codex" ? "codex login" : "muse"}\` to sign in.` : null;
  return (
    <div className={kind === "stopped" ? "failure failure--quiet" : "failure"} role={kind === "stopped" ? undefined : "alert"}>
      <strong>{headline}</strong>
      {kind !== "stopped" && message && <div className="failure__msg">{message}</div>}
      {hint && <div className="failure__msg">{hint}</div>}
    </div>
  );
}
