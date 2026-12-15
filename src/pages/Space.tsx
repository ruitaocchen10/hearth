import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { connectorsApi, spacesApi, type AgentId, type Connector, type Space, type SpaceDoc } from "../api";
import { AGENT_NAMES, type Conversation } from "../conversations";
import { Icon } from "../components/Icon";

const SAVE_DELAY_MS = 700;

type Props = {
  space: Space;
  conversations: Conversation[];
  onChange: (space: Space) => void;
  onDeleted: (id: string) => void;
  onNewTask: () => void;
  onOpenTask: (id: string) => void;
};

const homeRelative = (p: string) => p.replace(/^\/Users\/[^/]+/, "~");

const AGENT_CHOICES: { id: AgentId | "auto"; label: string }[] = [
  { id: "auto", label: "Auto" },
  { id: "claude", label: AGENT_NAMES.claude },
  { id: "codex", label: AGENT_NAMES.codex },
  { id: "muse", label: AGENT_NAMES.muse },
  { id: "local", label: AGENT_NAMES.local },
];

export function SpacePage({ space, conversations, onChange, onDeleted, onNewTask, onOpenTask }: Props) {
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

  return (
    <main className="page">
      <header className="topbar">
        <span className="crumb">Spaces</span>
        <span className="crumb-sep">/</span>
        <span>{space.name}</span>
        <span className="spacer" />
        <button className="btn btn--primary" onClick={onNewTask}>
          <Icon name="plus" size={15} />
          New task
        </button>
      </header>

      <article className="doc">
        <span className="doc__icon"><Icon name="box" size={60} stroke={1.3} /></span>
        <label htmlFor="space-name" className="visually-hidden">Space name</label>
        <input
          id="space-name"
          className="doc__title doc__title--input"
          value={name}
          onChange={(e) => setName(e.target.value)}
          onBlur={rename}
          onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
        />

        <div className="props">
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
            <span className="prop__value">{folder ? homeRelative(folder) : "…"}</span>
          </div>
        </div>

        {error && <div className="alert" role="alert">{error}</div>}

        <h2 className="section-title">Tasks</h2>
        {tasks.length === 0 ? (
          <p className="muted">No tasks yet. Tasks here run in this space's folder, with its instructions and memory.</p>
        ) : (
          <ul className="list">
            {tasks.map((t) => (
              <li key={t.id}>
                <button className="list__item" onClick={() => onOpenTask(t.id)}>
                  <span className="nav__text">{t.title}</span>
                  {t.createdAt > 0 && <span className="muted">{new Date(t.createdAt).toLocaleDateString()}</span>}
                </button>
              </li>
            ))}
          </ul>
        )}

        <DocEditor spaceId={space.id} doc="instructions" title="Instructions" hint="How agents should work in this space. Every task here starts with these." />
        <DocEditor
          spaceId={space.id}
          doc="memory"
          title="Memory"
          hint={
            space.memoryMode === "direct"
              ? "What this space has learned. Agents add to it when they're allowed to edit files; you can change anything."
              : "What this space has learned. Agents suggest additions at the end of their answers; you decide what goes here."
          }
        />

        <div className="danger">
          {confirmDelete ? (
            <>
              <span>Delete {space.name}? It moves to ~/Hearth/trash, with its files and tasks.</span>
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
      </article>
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
