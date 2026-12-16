import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { connectorsApi, spacesApi, type AgentId, type Connector, type Space, type SpaceDoc } from "../api";
import { AGENT_NAMES, type Conversation } from "../conversations";
import { Icon } from "../components/Icon";
import { Jobs } from "../components/Jobs";

const SAVE_DELAY_MS = 700;

type Props = {
  space: Space;
  conversations: Conversation[];
  /** The message box that starts a conversation in this space. */
  composer: ReactNode;
  onChange: (space: Space) => void;
  onDeleted: (id: string) => void;
  onOpenTask: (id: string) => void;
};

const homeRelative = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

const AGENT_CHOICES: { id: AgentId | "auto"; label: string }[] = [
  { id: "auto", label: "Auto" },
  { id: "claude", label: AGENT_NAMES.claude },
  { id: "codex", label: AGENT_NAMES.codex },
  { id: "gemini", label: AGENT_NAMES.gemini },
  { id: "muse", label: AGENT_NAMES.muse },
  { id: "local", label: AGENT_NAMES.local },
];

const PANEL_KEY = "hearth.spacePanel";

export function SpacePage({ space, conversations, composer, onChange, onDeleted, onOpenTask }: Props) {
  const [panel, setPanel] = useState(() => localStorage.getItem(PANEL_KEY) !== "closed");
  const togglePanel = () =>
    setPanel((open) => {
      localStorage.setItem(PANEL_KEY, open ? "closed" : "open");
      return !open;
    });
  const [name, setName] = useState(space.name);
  const [folder, setFolder] = useState("");
  const [connectors, setConnectors] = useState<Connector[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => setName(space.name), [space.name]);
  useEffect(() => {
    spacesApi.folder(space.id).then(setFolder).catch(() => {});
    connectorsApi.list().then(setConnectors).catch(() => setConnectors([]));
  }, [space.id]);

  const save = (next: Space) =>
    spacesApi
      .update(next)
      .then((saved) => {
        setError(null);
        onChange(saved);
      })
      .catch((e) => setError(String(e)));

  const rename = () => {
    const trimmed = name.trim();
    if (!trimmed) return setName(space.name);
    if (trimmed !== space.name) save({ ...space, name: trimmed });
  };

  const toggleConnector = (id: string, on: boolean) =>
    save({ ...space, connectors: on ? [...space.connectors, id] : space.connectors.filter((c) => c !== id) });

  const remove = () =>
    spacesApi
      .remove(space.id)
      .then(() => onDeleted(space.id))
      .catch((e) => setError(String(e)));

  const tasks = conversations.filter((c) => c.spaceId === space.id);

  const running = (c: Conversation) => c.turns.some((t) => t.runs.some((r) => r.status === "running"));

  return (
    <main className="page">
      <header className="topbar">
        <span className="crumb">Spaces</span>
        <span className="crumb-sep">/</span>
        <span>{space.name}</span>
        <span className="spacer" />
        <button className={`btn${panel ? " btn--active" : ""}`} onClick={togglePanel} aria-expanded={panel} aria-controls="space-panel">
          <Icon name="sidebar" size={15} />
          Space settings
        </button>
      </header>

      <div className={`space-layout${panel ? " space-layout--panel" : ""}`}>
        <div className="space-main">
          <span className="doc__icon"><Icon name="box" size={48} stroke={1.3} /></span>
          <label htmlFor="space-name" className="visually-hidden">Space name</label>
          <input
            id="space-name"
            className="doc__title doc__title--input"
            value={name}
            onChange={(e) => setName(e.target.value)}
            onBlur={rename}
            onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
          />

          {composer}
          <p className="muted small space-hint">
            You can set up the space by asking, too: “use Codex by default here”, “only allow Notion”, or “every Monday at 9, summarize last week's notes”. Hearth shows each change for you to apply.
          </p>

          {error && <div className="alert" role="alert">{error}</div>}

          <Jobs space={space} conversations={conversations} onChange={onChange} onOpenTask={onOpenTask} />

          <h2 className="section-title">Conversations</h2>
          {tasks.length === 0 ? (
            <p className="muted">No conversations yet. They run in this space's folder, with its instructions and memory.</p>
          ) : (
            <ul className="list">
              {tasks.map((t) => (
                <li key={t.id}>
                  <button className="list__item" onClick={() => onOpenTask(t.id)}>
                    {running(t) && <span className="dot dot--busy" aria-label="Running" />}
                    <span className="nav__text">{t.title}</span>
                    {t.job && <span className="tag tag--gray">Scheduled</span>}
                    <span className="muted small">{t.turns.length === 1 ? "1 message" : `${t.turns.length} messages`}</span>
                    {t.createdAt > 0 && <span className="muted small">{new Date(t.createdAt).toLocaleDateString()}</span>}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>

        {panel && (
          <aside className="space-panel" id="space-panel" aria-label="Space settings">
            <div className="props props--stacked">
              <div className="prop">
                <span className="prop__label">Default agent</span>
                <span className="prop__value">
                  <select
                    className="select"
                    aria-label="Default agent"
                    value={space.defaultAgent ?? "auto"}
                    onChange={(e) => save({ ...space, defaultAgent: e.target.value as Space["defaultAgent"] })}
                  >
                    {AGENT_CHOICES.map((a) => <option key={a.id} value={a.id}>{a.label}</option>)}
                  </select>
                </span>
              </div>
              <div className="prop">
                <span className="prop__label">Connectors</span>
                <span className="prop__value">
                  {connectors === null ? <span className="muted">Loading…</span>
                  : connectors.length === 0 ? <span className="muted">Add connectors on the Connectors page first.</span>
                  : connectors.map((c) => (
                      <label key={c.id} className="pick">
                        <input type="checkbox" className="check" checked={space.connectors.includes(c.id)} onChange={(e) => toggleConnector(c.id, e.target.checked)} />
                        {c.name}
                      </label>
                    ))}
                </span>
              </div>
              <div className="prop">
                <span className="prop__label">Memory</span>
                <span className="prop__value">
                  <select
                    className="select"
                    aria-label="How agents use memory"
                    value={space.memoryMode}
                    onChange={(e) => save({ ...space, memoryMode: e.target.value as Space["memoryMode"] })}
                  >
                    <option value="direct">Agents add to it</option>
                    <option value="suggest">Agents suggest, you add</option>
                  </select>
                </span>
              </div>
              <div className="prop">
                <span className="prop__label">Folder</span>
                <span className="prop__value small">{folder ? homeRelative(folder) : "…"}</span>
              </div>
            </div>

            <DocEditor spaceId={space.id} doc="instructions" title="Instructions" hint="How agents should work in this space. Every conversation here starts with these." />
            <DocEditor
              spaceId={space.id}
              doc="memory"
              title="Memory"
              hint={
                space.memoryMode === "direct"
                  ? "What this space has learned. Agents add to it when they're allowed to edit files; you can change anything."
                  : "What this space has learned. Agents suggest additions; you decide what goes here."
              }
            />

            <div className="danger">
              {confirmDelete ? (
                <>
                  <span>Delete {space.name}? It moves to ~/Hearth/trash, with its files and conversations.</span>
                  <button className="btn btn--danger" onClick={remove}>Delete</button>
                  <button className="btn" onClick={() => setConfirmDelete(false)}>Cancel</button>
                </>
              ) : (
                <button className="btn" onClick={() => setConfirmDelete(true)}>
                  <Icon name="trash" size={15} />
                  Delete space
                </button>
              )}
            </div>
          </aside>
        )}
      </div>
    </main>
  );
}

/** A markdown file of the space, saved as you type. */
function DocEditor({ spaceId, doc, title, hint }: { spaceId: string; doc: SpaceDoc; title: string; hint: string }) {
  const [content, setContent] = useState("");
  const [state, setState] = useState<"loading" | "saved" | "saving" | "error">("loading");
  const textRef = useRef<HTMLTextAreaElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef("");

  useEffect(() => {
    setState("loading");
    spacesApi
      .readDoc(spaceId, doc)
      .then((text) => {
        setContent(text);
        latest.current = text;
        setState("saved");
      })
      .catch(() => setState("error"));
    return () => window.clearTimeout(timer.current);
  }, [spaceId, doc]);

  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [content]);

  const save = useCallback(
    (text: string) =>
      spacesApi
        .saveDoc(spaceId, doc, text)
        .then(() => latest.current === text && setState("saved"))
        .catch(() => setState("error")),
    [spaceId, doc],
  );

  const onChange = (text: string) => {
    setContent(text);
    latest.current = text;
    setState("saving");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => save(text), SAVE_DELAY_MS);
  };

  const id = `space-${doc}`;
  return (
    <section>
      <h2 className="section-title section-title--row">
        <label htmlFor={id}>{title}</label>
        <span className="section__status" role="status">
          {state === "loading" ? "Loading…" : state === "saving" ? "Saving…" : state === "error" ? "Not saved" : "Saved"}
        </span>
      </h2>
      <p className="muted section__hint">{hint}</p>
      <textarea
        id={id}
        ref={textRef}
        className="editor editor--section"
        value={content}
        onChange={(e) => onChange(e.target.value)}
        disabled={state === "loading"}
        spellCheck
      />
    </section>
  );
}
