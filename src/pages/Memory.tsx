import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type AgentStatus, type SyncResult } from "../api";
import { Icon } from "../components/Icon";

type SaveState = "loading" | "saved" | "unsaved" | "saving" | "error";

const SAVE_DELAY_MS = 700;

const chipClass: Record<SyncResult["status"], string> = {
  updated: "tag tag--green",
  unchanged: "tag tag--green",
  skipped: "tag tag--gray",
  error: "tag tag--red",
};

function fileName(path: string) {
  return path.replace(/^.*\//, "");
}

function homeRelative(path: string) {
  return path.replace(/^\/Users\/[^/]+/, "~");
}

export function MemoryPage({ agents }: { agents: AgentStatus[] | null }) {
  const [content, setContent] = useState("");
  const [path, setPath] = useState("");
  const [saveState, setSaveState] = useState<SaveState>("loading");
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<SyncResult[] | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [syncedAt, setSyncedAt] = useState<Date | null>(null);
  const [backups, setBackups] = useState<string[]>([]);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const pageRef = useRef<HTMLElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef("");

  useEffect(() => {
    api
      .readMemory()
      .then((m) => {
        setContent(m.content);
        setPath(m.path);
        latest.current = m.content;
        setSaveState("saved");
        // Open at the top of the page, not wherever the editor's growth left it.
        requestAnimationFrame(() => pageRef.current?.scrollTo({ top: 0 }));
      })
      .catch((e) => {
        setError(String(e));
        setSaveState("error");
      });
  }, []);

  // Grow the editor with its text so the page scrolls, not the box.
  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [content]);

  const sync = useCallback(async () => {
    setSyncing(true);
    try {
      const r = await api.syncMemory();
      setResults(r);
      setSyncedAt(new Date());
      setError(null);
      const made = r.flatMap((x) => (x.backup ? [x.backup] : []));
      if (made.length) setBackups((b) => [...b, ...made]);
    } catch (e) {
      setError(String(e));
    } finally {
      setSyncing(false);
    }
  }, []);

  const save = useCallback(
    async (text: string) => {
      setSaveState("saving");
      try {
        await api.saveMemory(text);
        // Another edit may have arrived while this one was saving.
        if (latest.current !== text) return;
        setSaveState("saved");
        await sync();
      } catch (e) {
        setError(String(e));
        setSaveState("error");
      }
    },
    [sync],
  );

  const onChange = (text: string) => {
    setContent(text);
    latest.current = text;
    setSaveState("unsaved");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => save(text), SAVE_DELAY_MS);
  };

  useEffect(() => () => window.clearTimeout(timer.current), []);

  const syncedCount = results?.filter((r) => r.status === "updated" || r.status === "unchanged").length ?? 0;
  const status =
    saveState === "loading" ? "Loading…"
    : saveState === "saving" || saveState === "unsaved" ? "Saving…"
    : saveState === "error" ? "Not saved"
    : syncing ? "Saved · syncing…"
    : results ? `Saved · synced to ${syncedCount} agent${syncedCount === 1 ? "" : "s"}`
    : "Saved";

  const muse = agents?.find((a) => a.id === "muse");

  return (
    <main className="page" ref={pageRef}>
      <header className="topbar">
        <span className="crumb">Memory</span>
        <span className="crumb-sep">/</span>
        <span>memory.md</span>
        <span className="topbar__status" role="status">{status}</span>
        <button className="btn btn--primary" onClick={sync} disabled={syncing || saveState !== "saved"}>
          Sync now
        </button>
      </header>

      <article className="doc">
        <span className="doc__icon"><Icon name="brain" size={60} stroke={1.3} /></span>
        <h1 className="doc__title">memory.md</h1>

        <div className="props">
          <div className="prop">
            <span className="prop__label">Shared with</span>
            <span className="prop__value">
              {results
                ? results.map((r) => (
                    <span key={r.agent} className={chipClass[r.status]} title={r.detail ?? r.path}>
                      {r.agent} · {r.status === "skipped" || r.status === "error" ? r.detail : fileName(r.path)}
                    </span>
                  ))
                : <span className="muted">Syncs to Claude Code, Codex and Gemini CLI when you edit</span>}
              {muse && (
                <span className="tag tag--gray">Muse Code · {muse.installed ? "support coming" : "not installed"}</span>
              )}
            </span>
          </div>
          <div className="prop">
            <span className="prop__label">Stored at</span>
            <span className="prop__value">{path ? homeRelative(path) : "…"}</span>
          </div>
          <div className="prop">
            <span className="prop__label">Last synced</span>
            <span className="prop__value">{syncedAt ? syncedAt.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "Not yet"}</span>
          </div>
        </div>

        <div className="callout">
          <Icon name="info" size={20} />
          <div>
            Every agent reads this page. Hearth copies it into each agent's own instructions file inside a marked
            block, so anything you wrote there yourself stays as it is.
            {backups.length > 0 && (
              <div className="callout__extra">
                Before the first change, your old {backups.length === 1 ? "file was" : "files were"} backed up to{" "}
                {backups.map((b, i) => (
                  <code key={b}>{homeRelative(b)}{i < backups.length - 1 ? ", " : ""}</code>
                ))}
                .
              </div>
            )}
          </div>
        </div>

        {error && <div className="alert" role="alert">{error}</div>}

        <label htmlFor="memory-editor" className="visually-hidden">memory.md</label>
        <textarea
          id="memory-editor"
          ref={textRef}
          className="editor"
          value={content}
          onChange={(e) => onChange(e.target.value)}
          disabled={saveState === "loading"}
          spellCheck
          placeholder="Write what every agent should know about you…"
        />
      </article>
    </main>
  );
}
