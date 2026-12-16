import { useEffect, useLayoutEffect, useRef, useState } from "react";
import Markdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { connectorsApi, mediaApi, type AgentId, type Attachment, type AgentStatus, type Connector, type ModelCatalog, type Space } from "../api";
import { AGENT_NAMES, type Choice, type Conversation, type Run } from "../conversations";
import { Icon } from "../components/Icon";
import { ATTACH_EXT, AnswerImage, AnswerMedia, AttachmentChip } from "../components/Media";
import { Select, selectOpen } from "../components/Select";

const isAttachable = (p: string) => ATTACH_EXT.includes(p.split(".").pop()?.toLowerCase() ?? "");
import { applyProposal, describe as describeChange, extractProposals, type Proposal } from "../proposals";
import {
  EFFORT_LABELS, effortsFor, loadCompare, loadPrefs, modelLabel, modelsFor, prettyModel, saveCompare, savePrefs,
  type Prefs, type Target,
} from "../models";

type Props = {
  conversation: Conversation | null;
  agents: AgentStatus[];
  defaultCwd: string;
  catalog: ModelCatalog | null;
  /** The space this task runs in, and its folder, or null for a task on its own. */
  space: Space | null;
  spaceFolder: string;
  onSend: (
    prompt: string,
    choice: Choice,
    setup: { cwd: string; allowEdits: boolean; prefs: Prefs; compare: [Target, Target]; spaceId: string | null },
    attachments: Attachment[],
  ) => void;
  onRetry: (turnId: string, target: Target) => void;
  onStop: (runId: string) => void;
  /** Records what the user did with a proposed setup change. */
  onProposal: (runId: string, index: number, status: "applied" | "discarded") => void;
  /** Called with the space as saved after a proposed change is applied. */
  onSpaceChange: (space: Space) => void;
  /** Opens the personal context page, from the note under the message box. */
  onOpenContext: () => void;
  /** "space": just the composer, for the top of a space's page. */
  variant?: "page" | "space";
};

const CHOICES: { id: Choice; label: string; note: (a: AgentStatus[]) => string }[] = [
  { id: "auto", label: "Auto", note: () => "Coding to Codex, everything else to Claude Code" },
  { id: "claude", label: "Claude Code", note: (a) => installedNote(a, "claude", "Your Claude subscription") },
  { id: "codex", label: "Codex", note: (a) => installedNote(a, "codex", "Your ChatGPT sign-in") },
  { id: "gemini", label: "Gemini CLI", note: (a) => installedNote(a, "gemini", "Your Google sign-in") },
  { id: "muse", label: "Muse Code", note: (a) => installedNote(a, "muse", "Your Meta developer account") },
  {
    id: "local",
    label: "Local model",
    note: (a) => (a.find((x) => x.id === "local")?.installed ? "Ollama on this Mac; nothing leaves it" : "Ollama isn't running"),
  },
  { id: "compare", label: "Compare", note: () => "Claude Code and Codex side by side" },
];

function installedNote(agents: AgentStatus[], id: AgentId, ok: string) {
  return agents.find((a) => a.id === id)?.installed ? ok : "Not installed";
}

/** A new task starts with the space's agent, or Auto. An open one carries on with the
 *  agent that last answered, so a reply to a local model doesn't leave this Mac. */
function initialChoice(conversation: Conversation | null, space: Space | null): Choice {
  const last = conversation?.turns[conversation.turns.length - 1];
  if (!last?.runs.length) return space?.defaultAgent ?? "auto";
  if (last.note?.startsWith("Auto") && last.runs.length === 1) return "auto";
  const started = last.runs.filter((r) => r.startedAt - last.runs[0].startedAt < 1000);
  if (started.length > 1) return "compare";
  return last.runs[last.runs.length - 1].agent;
}

const homeRelative = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

export function TaskPage({
  conversation, agents, defaultCwd, catalog, space, spaceFolder, onSend, onRetry, onStop, onProposal, onSpaceChange, onOpenContext, variant = "page",
}: Props) {
  const [connectors, setConnectors] = useState<Connector[]>([]);
  useEffect(() => {
    if (space) connectorsApi.list().then(setConnectors).catch(() => {});
  }, [space?.id]);
  const [prompt, setPrompt] = useState("");
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [attaching, setAttaching] = useState(0);
  const [attachError, setAttachError] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  /** Copies files into Hearth's attachments, one at a time so order is kept. */
  const attach = async (jobs: (() => Promise<Attachment>)[]) => {
    setAttachError(null);
    setAttaching((n) => n + jobs.length);
    for (const job of jobs) {
      try {
        const a = await job();
        setAttachments((all) => [...all, a]);
      } catch (e) {
        setAttachError(String(e));
      } finally {
        setAttaching((n) => n - 1);
      }
    }
  };
  const attachPaths = (paths: string[]) => attach(paths.map((p) => () => mediaApi.addFile(p)));
  // Files dragged onto the window are attached; Tauri hands over their paths.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let live = true;
    getCurrentWebview()
      .onDragDropEvent((e) => {
        const t = e.payload.type;
        if (t === "enter") setDragging(e.payload.paths.some(isAttachable));
        else if (t === "leave") setDragging(false);
        else if (t === "drop") {
          setDragging(false);
          const media = e.payload.paths.filter(isAttachable);
          if (media.length) attachPaths(media);
          else if (e.payload.paths.length) setAttachError("Only pictures and videos can be attached.");
        }
      })
      .then((u) => (live ? (unlisten = u) : u()))
      .catch(() => {});
    return () => {
      live = false;
      unlisten?.();
    };
  }, []);
  const [choice, setChoice] = useState<Choice>(() => initialChoice(conversation, space));
  const [menuOpen, setMenuOpen] = useState(false);
  const [cwd, setCwd] = useState(defaultCwd);
  const [allowEdits, setAllowEdits] = useState(false);
  const [prefs, setPrefsState] = useState<Prefs>(loadPrefs);
  const [compare, setCompareState] = useState<[Target, Target]>(loadCompare);
  const setPrefs = (agent: AgentId, model: string | null, effort: string | null) =>
    setPrefsState((p) => {
      const next = { ...p, [agent]: { model, effort } };
      savePrefs(next);
      return next;
    });
  const setCompare = (i: 0 | 1, t: Target) =>
    setCompareState((c) => {
      const next: [Target, Target] = i === 0 ? [t, c[1]] : [c[0], t];
      saveCompare(next);
      return next;
    });
  const endRef = useRef<HTMLDivElement>(null);
  /** Turns and runs started after this view opened animate in; ones already there don't. */
  const [openedAt] = useState(() => Date.now() - 1500);
  const pickerRef = useRef<HTMLDivElement>(null);

  // The menu stays open while you set the model; a click outside or Escape closes it.
  useEffect(() => {
    if (!menuOpen) return;
    // A model dropdown's list sits outside the menu; using it mustn't close the menu.
    const onDown = (e: MouseEvent) => {
      if (selectOpen() || (e.target as Element).closest?.(".select__content")) return;
      if (!pickerRef.current?.contains(e.target as Node)) setMenuOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      // A dropdown inside the menu closes first; Radix marks the key handled.
      if (e.key === "Escape" && !e.defaultPrevented && !selectOpen()) {
        setMenuOpen(false);
        inputRef.current?.focus();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);
  const inputRef = useRef<HTMLTextAreaElement>(null);

  // The menu opens toward the side with more room, and scrolls if the window is too short for it.
  const [menuPlace, setMenuPlace] = useState<{ down: boolean; max: number } | null>(null);
  useLayoutEffect(() => {
    if (!menuOpen || !pickerRef.current) return setMenuPlace(null);
    const r = pickerRef.current.getBoundingClientRect();
    const above = r.top - 16;
    const below = window.innerHeight - r.bottom - 16;
    const down = variant === "space" ? below >= 240 || below > above : above < 360 && below > above;
    setMenuPlace({ down, max: Math.max(160, down ? below : above) });
  }, [menuOpen, variant]);

  useEffect(() => setCwd(defaultCwd), [defaultCwd]);

  // A conversation keeps the folder and edit setting it started with; a space has its own folder.
  const lockedCwd = conversation?.cwd ?? (space ? spaceFolder : cwd);
  const lockedEdits = conversation?.allowEdits ?? allowEdits;
  const running = conversation?.turns.some((t) => t.runs.some((r) => r.status === "running")) ?? false;

  const lastTurn = conversation?.turns[conversation.turns.length - 1];
  const scrollKey = lastTurn ? lastTurn.runs.map((r) => r.text.length + r.tools.length + r.status).join("|") : "";
  // Braces, not an arrow that returns: newer browsers make scrollIntoView return a promise,
  // and React treats anything an effect returns as its cleanup.
  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "end" });
  }, [conversation?.turns.length, scrollKey]);
  useEffect(() => {
    inputRef.current?.focus();
  }, [conversation?.id]);

  const canSend = (!!prompt.trim() || attachments.length > 0) && !running && attaching === 0;
  const submit = () => {
    if (!canSend) return;
    onSend(prompt.trim(), choice, { cwd: lockedCwd, allowEdits: lockedEdits, prefs, compare, spaceId: conversation?.spaceId ?? space?.id ?? null }, attachments);
    setPrompt("");
    setAttachments([]);
    setAttachError(null);
  };

  const pickMedia = async () => {
    const picked = await openDialog({ multiple: true, filters: [{ name: "Pictures and videos", extensions: ATTACH_EXT }] });
    if (picked) attachPaths(Array.isArray(picked) ? picked : [picked]);
  };

  const onPaste = (e: React.ClipboardEvent) => {
    const files = [...e.clipboardData.files].filter((f) => /^(image|video)\//.test(f.type));
    if (!files.length) return;
    e.preventDefault();
    attach(files.map((f, i) => () => {
      const ext = f.type.split("/")[1]?.replace("jpeg", "jpg").replace("quicktime", "mov") ?? "png";
      const name = f.name && f.name.includes(".") ? f.name : `pasted-${i + 1}.${ext}`;
      return mediaApi.addBytes(name, f);
    }));
  };

  // Which agents will get the files, so a video doesn't go unseen without a word.
  const receivers: AgentId[] = choice === "compare" ? compare.map((t) => t.agent) : choice === "auto" ? [] : [choice];
  const mediaHint =
    attachments.some((a) => a.kind === "video") && receivers.some((a) => a !== "gemini")
      ? "Only Gemini CLI can watch videos. Other agents get the file's path."
      : attachments.some((a) => a.kind === "image") && receivers.includes("local")
        ? "A local model sees pictures only if it's a vision model, like llava or gemma3."
        : attachments.some((a) => a.kind === "video") && choice === "auto"
          ? "Auto sends videos to Gemini CLI when it's installed."
          : null;

  const pickFolder = async () => {
    const dir = await openDialog({ directory: true, defaultPath: cwd });
    if (typeof dir === "string") setCwd(dir);
  };

  // The model, with its version, says which agent too ("Opus 5.5"), so the agent's
  // name shows only when the model isn't known; that keeps the button short.
  const describe = (t: Target) =>
    [modelLabel(catalog, t.agent, t.model) ?? AGENT_NAMES[t.agent], t.effort ? EFFORT_LABELS[t.effort] ?? t.effort : null]
      .filter(Boolean)
      .join(" · ");
  const label =
    choice === "auto" ? "Auto"
    : choice === "compare" ? `Compare: ${compare.map((t) => modelLabel(catalog, t.agent, t.model) ?? AGENT_NAMES[t.agent]).join(" vs ")}`
    : describe({ agent: choice, ...prefs[choice] });

  const contextLink = (
    <button className="link" onClick={onOpenContext}>personal context</button>
  );

  const composer = (
    <div className="composer-wrap" ref={pickerRef}>
      {menuOpen && (
        <div
          className={`menu pop${menuPlace ? (menuPlace.down ? " menu--down" : " menu--up") : ""}`}
          style={menuPlace ? { maxHeight: menuPlace.max } : undefined}
          role="menu"
          aria-label="Choose an agent"
        >
          {CHOICES.map((c) => (
            <button
              key={c.id}
              role="menuitemradio"
              aria-checked={choice === c.id}
              className="menu__item"
              onClick={() => setChoice(c.id)}
            >
              <span className="menu__text">
                <span className="menu__label">{c.label}</span>
                <span className="menu__note">{c.note(agents)}</span>
              </span>
              {choice === c.id && <span className="menu__check" aria-hidden="true">✓</span>}
            </button>
          ))}
          <div className="menu__settings">
            {(choice === "claude" || choice === "codex" || choice === "gemini" || choice === "local") && (
              <ModelRow catalog={catalog} target={{ agent: choice, ...prefs[choice] }} onChange={(t) => setPrefs(t.agent, t.model, t.effort)} />
            )}
            {choice === "auto" &&
              (["claude", "codex"] as AgentId[]).map((a) => (
                <ModelRow key={a} catalog={catalog} showAgent target={{ agent: a, ...prefs[a] }} onChange={(t) => setPrefs(t.agent, t.model, t.effort)} />
              ))}
            {choice === "compare" &&
              compare.map((t, i) => (
                <ModelRow key={i} catalog={catalog} pickAgent target={t} onChange={(next) => setCompare(i as 0 | 1, next)} />
              ))}
            {choice === "muse" && <div className="menu__note">Muse Code uses its own default model.</div>}
            {choice === "local" && !modelsFor(catalog, "local").length && (
              <div className="menu__note">
                No local models yet. Install Ollama, then run <code>ollama pull qwen3:8b</code> in Terminal.
              </div>
            )}
          </div>
        </div>
      )}
      <div className={`composer${dragging ? " composer--drop" : ""}`}>
        {dragging && <div className="composer__drop">Drop to attach</div>}
        {(attachments.length > 0 || attaching > 0) && (
          <div className="attachments">
            {attachments.map((a) => (
              <AttachmentChip key={a.path} a={a} onRemove={() => setAttachments((all) => all.filter((x) => x.path !== a.path))} />
            ))}
            {attaching > 0 && <span className="muted small">Adding…</span>}
          </div>
        )}
        <label htmlFor="prompt" className="visually-hidden">Message</label>
        <textarea
          id="prompt"
          ref={inputRef}
          rows={2}
          value={prompt}
          placeholder={conversation ? "Reply…" : "Ask any of your agents…"}
          onChange={(e) => setPrompt(e.target.value)}
          onPaste={onPaste}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              submit();
            }
          }}
        />
        <div className="composer__bar">
          {space ? (
            <span className="btn btn--pill space-chip" title={homeRelative(lockedCwd)}>
              <Icon name="box" size={15} />
              {space.name}
            </span>
          ) : (
            <button className="btn btn--pill" onClick={pickFolder} disabled={!!conversation} title={lockedCwd}>
              <Icon name="folder" size={15} />
              {homeRelative(lockedCwd).split("/").pop() || "~"}
            </button>
          )}
          <button className="btn btn--pill btn--icon" onClick={pickMedia} aria-label="Attach pictures or videos" title="Attach pictures or videos">
            <Icon name="clip" size={15} />
          </button>
          <label className={`toggle${conversation ? " toggle--locked" : ""}`}>
            <input type="checkbox" checked={lockedEdits} disabled={!!conversation} onChange={(e) => setAllowEdits(e.target.checked)} />
            Can edit files
          </label>
          <span className="spacer" />
          <button className="btn btn--ghost composer__agent" aria-haspopup="menu" aria-expanded={menuOpen} onClick={() => setMenuOpen((o) => !o)} title={label}>
            <span className="composer__agent-label">{label}</span>
            <Icon name="chevron" size={14} stroke={2} />
          </button>
          <button className="send" aria-label="Send" onClick={submit} disabled={!canSend}>
            <Icon name="arrowUp" size={16} stroke={2.2} />
          </button>
        </div>
      </div>
      {attachError && <div className="alert composer__alert" role="alert">{attachError}</div>}
      {mediaHint && <div className="composer__note">{mediaHint}</div>}
      <div className="composer__note">
        {space
          ? <>Runs on this Mac in the {space.name} space, with its instructions and memory and your {contextLink}.{" "}</>
          : <>Runs on this Mac in {homeRelative(lockedCwd)}, with your {contextLink}.{" "}</>}
        {lockedEdits ? "Agents can edit files in this folder." : "Agents can read but not change files."}
      </div>
    </div>
  );

  if (variant === "space") return composer;

  if (!conversation) {
    return (
      <main className="page page--center">
        <div className="empty">
          <h1 className="empty__title enter">{space ? `What should your agents do in ${space.name}?` : "What should your agents do?"}</h1>
          <div className="enter enter--2">{composer}</div>
        </div>
      </main>
    );
  }

  return (
    <main className="page">
      <header className="topbar">
        {space && (
          <>
            <span className="crumb-sep">{space.name}</span>
            <span className="crumb-sep">/</span>
          </>
        )}
        <span className="crumb">{conversation.title}</span>
        <span className="topbar__status">{homeRelative(conversation.cwd)}</span>
      </header>
      <div className="thread">
        {conversation.turns.map((turn) => {
          const used = new Set(turn.runs.map((r) => r.agent));
          return (
            <section key={turn.id} className="turn">
              <div className={`bubble${(turn.runs[0]?.startedAt ?? Infinity) >= openedAt ? " enter" : ""}`}>
                {turn.attachments?.length ? (
                  <div className="attachments attachments--sent">
                    {turn.attachments.map((a) => <AttachmentChip key={a.path} a={a} />)}
                  </div>
                ) : null}
                {turn.prompt}
              </div>
              {turn.note && <div className="turn__note">{turn.note}</div>}
              <div className={turn.runs.length > 1 ? "runs runs--compare" : "runs"}>
                {turn.runs.map((run) => (
                  <RunView
                    key={run.id}
                    run={run}
                    fresh={run.startedAt >= openedAt}
                    cwd={conversation.cwd}
                    compare={turn.runs.length > 1}
                    alternatives={(["claude", "codex", "gemini"] as AgentId[]).filter(
                      (a) => !used.has(a) && agents.some((x) => x.id === a && x.installed),
                    )}
                    catalog={catalog}
                    onRetry={(a) => onRetry(turn.id, { agent: a, ...prefs[a] })}
                    onStop={() => onStop(run.id)}
                    setup={
                      space && run.status === "done"
                        ? {
                            space,
                            connectors,
                            onApply: async (p, i) => {
                              onSpaceChange(await applyProposal(p, space, connectors));
                              onProposal(run.id, i, "applied");
                            },
                            onDiscard: (i) => onProposal(run.id, i, "discarded"),
                          }
                        : null
                    }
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

type SetupHandlers = {
  space: Space;
  connectors: Connector[];
  onApply: (p: Proposal, index: number) => Promise<void>;
  onDiscard: (index: number) => void;
};

function RunView({ run, fresh, cwd, compare, alternatives, catalog, onRetry, onStop, setup }: {
  setup: SetupHandlers | null;
  run: Run;
  /** Started after the view opened, so it animates in. */
  fresh: boolean;
  /** The task folder, which relative paths in the answer are from. */
  cwd: string;
  compare: boolean;
  alternatives: AgentId[];
  catalog: ModelCatalog | null;
  onRetry: (agent: AgentId) => void;
  onStop: () => void;
}) {
  // The exact model the agent reported beats the alias that was picked ("Sonnet", or none for Default).
  // Older runs didn't record it, and today's meaning of an alias may not be what ran then.
  const modelName = run.resolvedModel
    ? prettyModel(run.resolvedModel)
    : run.model && (modelsFor(catalog, run.agent).find((m) => m.id === run.model)?.label ?? run.model);
  const detail = [modelName, run.effort ? EFFORT_LABELS[run.effort] ?? run.effort : null]
    .filter(Boolean)
    .join(" · ");
  // In a space, setup changes the agent proposed become cards instead of raw JSON.
  const { text: shown, proposals } = setup ? extractProposals(run.text) : { text: run.text, proposals: [] as Proposal[] };
  const seconds = run.endedAt ? Math.max(1, Math.round((run.endedAt - run.startedAt) / 1000)) : null;
  return (
    <article className={`run${compare ? " run--card" : ""}${fresh ? " enter enter--2" : ""}`} aria-busy={run.status === "running"}>
      <header className="run__head">
        <span className={`avatar avatar--${run.agent}`} aria-hidden="true">{AGENT_NAMES[run.agent][0]}</span>
        <span className="run__name">{AGENT_NAMES[run.agent]}</span>
        {detail && <span className="muted small" title={run.resolvedModel ?? undefined}>{detail}</span>}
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
              img: ({ src, alt }) => <AnswerImage src={typeof src === "string" ? src : undefined} alt={alt} cwd={cwd} />,
            }}
          >
            {shown}
          </Markdown>
        </div>
      )}
      {run.status === "running" && !run.text && <div className="thinking">Thinking…</div>}
      {run.text && <AnswerMedia text={shown} cwd={cwd} finished={run.status !== "running"} />}

      {setup &&
        proposals.map((p, i) => (
          <ProposalCard key={i} proposal={p} setup={setup} status={run.proposals?.[i] ?? null} onApply={() => setup.onApply(p, i)} onDiscard={() => setup.onDiscard(i)} />
        ))}

      {run.error && <FailureView kind={run.error.kind} message={run.error.message} agent={run.agent} />}

      <footer className="run__foot">
        {run.usage && <span className="muted small">{run.usage}</span>}
        {run.status !== "running" && run.text && (
          <CopyButton text={shown} />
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

/** Copy, then a check and "Copied" for a moment. */
function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(t);
  }, [copied]);
  return (
    <button
      className="btn btn--small"
      onClick={() => navigator.clipboard.writeText(text).then(() => setCopied(true), () => {})}
    >
      <span className="swap" data-on={copied}>
        <span className="swap__a"><Icon name="copy" size={14} /></span>
        <span className="swap__b"><Icon name="check" size={14} stroke={2.2} /></span>
      </span>
      <span aria-live="polite">{copied ? "Copied" : "Copy"}</span>
    </button>
  );
}

function toolSummary(tools: string[]) {
  return tools.length === 1 ? tools[0] : `${tools.length} steps: ${tools.slice(0, 2).join(", ")}${tools.length > 2 ? "…" : ""}`;
}

/** What to run in Terminal to sign in to each agent. */
const SIGN_IN: Partial<Record<AgentId, string>> = { claude: "claude", codex: "codex login", gemini: "gemini", muse: "muse" };

function FailureView({ kind, message, agent }: { kind: string; message: string; agent: AgentId }) {
  const name = AGENT_NAMES[agent];
  const plan = agent === "claude" ? "Claude" : agent === "codex" ? "ChatGPT" : agent === "gemini" ? "Google" : "Meta";
  if (agent === "local" && kind === "not_installed") {
    return (
      <div className="failure" role="alert">
        <strong>Ollama isn't running on this Mac.</strong>
        <div className="failure__msg">Open the Ollama app, or run <code>ollama serve</code> in Terminal, then try again.</div>
      </div>
    );
  }
  const headline =
    kind === "limit" ? `${name} hit your ${plan} plan's usage limit.`
    : kind === "auth" ? `${name} needs you to sign in.`
    : kind === "not_installed" ? `${name} isn't installed.`
    : kind === "stopped" ? "Stopped."
    : `${name} stopped with an error.`;
  const hint =
    kind === "auth" ? `Open Terminal and run \`${SIGN_IN[agent] ?? agent}\` to sign in.` : null;
  return (
    <div className={kind === "stopped" ? "failure failure--quiet" : "failure"} role={kind === "stopped" ? undefined : "alert"}>
      <strong>{headline}</strong>
      {kind !== "stopped" && message && <div className="failure__msg">{message}</div>}
      {hint && <div className="failure__msg">{hint}</div>}
    </div>
  );
}

/** Model and effort for one agent; with `pickAgent`, the agent too (for Compare). */
function ModelRow({ catalog, target, onChange, showAgent, pickAgent }: {
  catalog: ModelCatalog | null;
  target: Target;
  onChange: (t: Target) => void;
  showAgent?: boolean;
  pickAgent?: boolean;
}) {
  const models = modelsFor(catalog, target.agent);
  const known = !target.model || models.some((m) => m.id === target.model);
  const [custom, setCustom] = useState(!known);
  const efforts = effortsFor(catalog, target.agent, target.model);
  const defaultExact = modelLabel(catalog, target.agent, null);
  const defaultModel =
    defaultExact && target.agent !== "local" ? `Default (${defaultExact})`
    : target.agent === "local" ? (models[0] ? `Default (${models[0].label})` : "Default (first downloaded)")
    : "Default";
  return (
    <div className="model-row">
      {pickAgent ? (
        <Select
          small
          ariaLabel="Agent"
          value={target.agent}
          onChange={(v) => {
            setCustom(false);
            onChange({ agent: v as AgentId, model: null, effort: null });
          }}
          options={(["claude", "codex", "gemini", "local"] as AgentId[]).map((a) => ({ value: a, label: AGENT_NAMES[a] }))}
        />
      ) : showAgent ? (
        <span className="model-row__agent">{AGENT_NAMES[target.agent]}</span>
      ) : null}
      {custom ? (
        <input
          aria-label={`${AGENT_NAMES[target.agent]} model name`}
          placeholder="Model name"
          defaultValue={target.model ?? ""}
          onBlur={(e) => onChange({ ...target, model: e.target.value.trim() || null })}
          onKeyDown={(e) => {
            if (e.key === "Enter") (e.target as HTMLInputElement).blur();
          }}
        />
      ) : (
        <Select
          small
          className="model-row__model"
          ariaLabel={`${AGENT_NAMES[target.agent]} model`}
          value={target.model ?? ""}
          onChange={(v) => {
            if (v === "__custom") return setCustom(true);
            const model = v || null;
            // Keep the effort only if the new model supports it.
            const ok = target.effort && effortsFor(catalog, target.agent, model).includes(target.effort);
            onChange({ ...target, model, effort: ok ? target.effort : null });
          }}
          options={[
            { value: "", label: defaultModel },
            ...models.map((m) => ({ value: m.id, label: modelLabel(catalog, target.agent, m.id) ?? m.label, title: m.description })),
            { value: "__custom", label: "Other model…" },
          ]}
        />
      )}
      {efforts.length > 0 && (
        <Select
          small
          className="model-row__effort"
          ariaLabel={`${AGENT_NAMES[target.agent]} effort`}
          value={target.effort ?? ""}
          onChange={(v) => onChange({ ...target, effort: v || null })}
          options={[{ value: "", label: "Default effort" }, ...efforts.map((ef) => ({ value: ef, label: EFFORT_LABELS[ef] ?? ef }))]}
        />
      )}
    </div>
  );
}

function ProposalCard({ proposal, setup, status, onApply, onDiscard }: {
  proposal: Proposal;
  setup: SetupHandlers;
  status: "applied" | "discarded" | null;
  onApply: () => Promise<void>;
  onDiscard: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { lines, unknown } = describeChange(proposal, setup.space, setup.connectors);
  // Once handled, the space may already match, so name what the change covered instead.
  if (status) {
    const KEYS: Record<string, string> = {
      defaultAgent: "default agent", connectors: "connectors", memoryMode: "memory setting", instructions: "instructions", memoryAdd: "memory", jobAdd: "scheduled jobs",
    };
    const covered = Object.keys(proposal).map((k) => KEYS[k]).join(", ");
    return (
      <section className="proposal proposal--done" aria-label={`Change to ${setup.space.name}`}>
        <header className="proposal__head">
          <Icon name="box" size={15} />
          <span>Change {setup.space.name}: {covered}</span>
          <span className={status === "applied" ? "tag tag--green" : "tag"}>{status === "applied" ? "Applied" : "Discarded"}</span>
        </header>
      </section>
    );
  }
  if (lines.length === 0 && unknown.length === 0) return null;
  const apply = () => {
    setBusy(true);
    setError(null);
    onApply()
      .catch((e) => setError(String(e)))
      .finally(() => setBusy(false));
  };
  return (
    <section className={`proposal${status ? " proposal--done" : ""}`} aria-label={`Proposed change to ${setup.space.name}`}>
      <header className="proposal__head">
        <Icon name="box" size={15} />
        <span>Change {setup.space.name}</span>
        {status === "applied" && <span className="tag tag--green">Applied</span>}
        {status === "discarded" && <span className="tag">Discarded</span>}
      </header>
      <dl className="proposal__lines">
        {lines.map((l, i) => (
          <div key={`${i}-${l.label}`} className="proposal__line">
            <dt>{l.label}</dt>
            <dd>
              {l.detail}
              {l.long && (
                <details>
                  <summary>Show</summary>
                  <pre>{l.long}</pre>
                </details>
              )}
            </dd>
          </div>
        ))}
      </dl>
      {unknown.length > 0 && (
        <p className="muted small">Skipped connectors that aren't set up in Hearth: {unknown.join(", ")}.</p>
      )}
      {error && <div className="alert" role="alert">{error}</div>}
      {!status && lines.length > 0 && (
        <div className="proposal__actions">
          <button className="btn btn--primary btn--small" onClick={apply} disabled={busy}>{busy ? "Applying…" : "Apply"}</button>
          <button className="btn btn--small" onClick={onDiscard} disabled={busy}>Discard</button>
        </div>
      )}
    </section>
  );
}
