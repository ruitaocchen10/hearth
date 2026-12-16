import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, appsApi, type McpApp, type SyncResult } from "../api";
import { Icon } from "../components/Icon";

type SaveState = "loading" | "saved" | "unsaved" | "saving" | "error";

const SAVE_DELAY_MS = 700;
/** ChatGPT's custom instruction fields each hold about this many characters. */
const CHATGPT_FIELD = 1500;

const homeRelative = (path: string) => path.replace(/^\/Users\/[^/]+/, "~");
const fileName = (path: string) => path.replace(/^.*\//, "");

/** Copies text, falling back to a hidden text box where the clipboard API isn't allowed. */
async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    const el = document.createElement("textarea");
    el.value = text;
    document.body.appendChild(el);
    el.select();
    document.execCommand("copy");
    el.remove();
  }
}

/**
 * Your personal context: one page about you that every AI app gets.
 * Apps that read an instruction file get it written there; apps that speak MCP
 * ask Hearth for it; web apps get a copy to paste.
 */
export function ContextPage() {
  const [content, setContent] = useState("");
  const [path, setPath] = useState("");
  const [saveState, setSaveState] = useState<SaveState>("loading");
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<SyncResult[] | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [backups, setBackups] = useState<string[]>([]);
  const [apps, setApps] = useState<McpApp[] | null>(null);
  const [busyApp, setBusyApp] = useState<string | null>(null);
  const [restart, setRestart] = useState<string[]>([]);
  const [newFile, setNewFile] = useState("");
  const [copied, setCopied] = useState(false);
  const [isTemplate, setIsTemplate] = useState(false);
  const textRef = useRef<HTMLTextAreaElement>(null);
  const pageRef = useRef<HTMLElement>(null);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef("");

  const keepBackups = (r: SyncResult[]) => {
    const made = r.flatMap((x) => (x.backup ? [x.backup] : []));
    if (made.length) setBackups((b) => [...b, ...made]);
  };

  const sync = useCallback(async () => {
    setSyncing(true);
    try {
      const r = await api.syncMemory();
      setResults(r);
      setError(null);
      keepBackups(r);
    } catch (e) {
      setError(String(e));
    } finally {
      setSyncing(false);
    }
  }, []);

  useEffect(() => {
    api
      .readMemory()
      .then((m) => {
        setContent(m.content);
        setPath(m.path);
        setIsTemplate(m.template);
        latest.current = m.content;
        setSaveState("saved");
        requestAnimationFrame(() => pageRef.current?.scrollTo({ top: 0 }));
        // Show where it goes right away; a blank template reports that it's waiting.
        api.syncMemory().then(setResults).catch((e) => setError(String(e)));
      })
      .catch((e) => {
        setError(String(e));
        setSaveState("error");
      });
    appsApi.list().then(setApps).catch(() => setApps([]));
  }, []);

  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [content]);

  const save = useCallback(
    async (text: string) => {
      setSaveState("saving");
      try {
        const template = await api.saveMemory(text);
        if (latest.current !== text) return;
        setIsTemplate(template);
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

  const toggleApp = async (app: McpApp, on: boolean) => {
    setBusyApp(app.id);
    setError(null);
    try {
      await appsApi.setContext(app.id, on);
      if (on) setRestart((r) => (r.includes(app.name) ? r : [...r, app.name]));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyApp(null);
      appsApi.list().then(setApps).catch(() => {});
    }
  };

  const addFile = async () => {
    setError(null);
    try {
      const r = await api.addContextFile(newFile);
      setNewFile("");
      setResults(r);
      keepBackups(r);
    } catch (e) {
      setError(String(e));
    }
  };

  const removeFile = async (file: string) => {
    setError(null);
    try {
      await api.removeContextFile(file);
      setResults((r) => r?.filter((x) => x.path !== file) ?? null);
    } catch (e) {
      setError(String(e));
    }
  };

  const copyForWeb = async () => {
    await copy(content.trim());
    setCopied(true);
    window.setTimeout(() => setCopied(false), 2000);
  };

  const fileTargets = results ?? [];
  const reached =
    fileTargets.filter((r) => r.status === "updated" || r.status === "unchanged").length +
    (apps ?? []).filter((a) => a.context).length;

  const status =
    saveState === "loading" ? "Loading…"
    : saveState === "saving" || saveState === "unsaved" ? "Saving…"
    : saveState === "error" ? "Not saved"
    : syncing ? "Saved · updating apps…"
    : reached > 0 ? `Saved · in ${reached} app${reached === 1 ? "" : "s"}`
    : "Saved";

  const chars = content.trim().length;

  return (
    <main className="page" ref={pageRef}>
      <header className="topbar">
        <span className="crumb">Personal context</span>
        <span className="topbar__status" role="status">{status}</span>
      </header>

      <div className="space-layout space-layout--panel">
        <article className="space-main">
          <span className="doc__icon"><Icon name="user" size={48} stroke={1.3} /></span>
          <h1 className="doc__title">Personal context</h1>
          <p className="lede">
            What every AI should know about you. Write it once here, and Hearth keeps it up to date in each app you
            use, listed on the right. Spaces add their own context on top of this.
          </p>

          {error && <div className="alert" role="alert">{error}</div>}
          {isTemplate && (
            <div className="callout">
              <Icon name="info" size={20} />
              <div>Replace the bracketed lines with your own. Nothing goes to any app until you do.</div>
            </div>
          )}

          <label htmlFor="memory-editor" className="visually-hidden">Personal context</label>
          <textarea
            id="memory-editor"
            ref={textRef}
            className="editor"
            value={content}
            onChange={(e) => onChange(e.target.value)}
            disabled={saveState === "loading"}
            spellCheck
            placeholder="Who you are, how you like to work, what you're working on…"
          />
          <p className="muted small">Saved in {path ? homeRelative(path) : "…"}, a plain file you can back up or edit anywhere.</p>
        </article>

        <aside className="space-panel" aria-label="Where your context goes">
          <h2 className="section-title">Where it goes</h2>

          <section className="dest">
            <h3 className="dest__title">Loaded every time</h3>
            <p className="muted small">
              Hearth writes it into the file each of these reads at the start of every conversation, inside a marked
              block. Your own text in those files stays as it is.
            </p>
            <ul className="dest__list">
              {fileTargets.map((r) => (
                <li key={r.path} className="dest__row">
                  <span className="dest__name" title={r.path}>
                    {r.custom ? fileName(r.path) : r.agent}
                    <span className="muted small">{homeRelative(r.path)}</span>
                  </span>
                  {r.status === "updated" || r.status === "unchanged" ? (
                    <span className="tag tag--green">Up to date</span>
                  ) : r.status === "error" ? (
                    <span className="tag tag--red" title={r.detail ?? ""}>Error</span>
                  ) : (
                    <span className="tag tag--gray">{r.detail ?? "Skipped"}</span>
                  )}
                  {r.custom && (
                    <button className="btn btn--small btn--ghost-quiet" onClick={() => removeFile(r.path)} aria-label={`Stop copying into ${r.path}`}>
                      Remove
                    </button>
                  )}
                </li>
              ))}
            </ul>
            {fileTargets.some((r) => r.status === "error") && (
              <p className="small tag--red dest__error">
                {fileTargets.filter((r) => r.status === "error").map((r) => `${r.agent}: ${r.detail}`).join(" ")}
              </p>
            )}
            <form
              className="dest__add"
              onSubmit={(e) => {
                e.preventDefault();
                if (newFile.trim()) addFile();
              }}
            >
              <label htmlFor="context-file" className="visually-hidden">Another file to keep up to date</label>
              <input
                id="context-file"
                value={newFile}
                onChange={(e) => setNewFile(e.target.value)}
                placeholder="Another file, e.g. ~/code/app/AGENTS.md"
              />
              <button className="btn btn--small" type="submit" disabled={!newFile.trim()}>Add</button>
            </form>
          </section>

          <section className="dest">
            <h3 className="dest__title">Apps that ask Hearth</h3>
            <p className="muted small">
              These apps start Hearth's helper over MCP and can ask it for your context, always the current version.
              Most do on their own; some only when you attach it. Your connectors can go to them too, on the
              Connectors page.
            </p>
            <ul className="dest__list">
              {apps === null && <li className="muted small">Looking for apps…</li>}
              {apps?.map((a) => (
                <li key={a.id} className={`dest__row${a.found ? "" : " dest__row--off"}`}>
                  <label className="dest__name" htmlFor={`app-${a.id}`}>
                    {a.name}
                    <span className="muted small">{a.found ? homeRelative(a.configPath) : "Not on this Mac"}</span>
                  </label>
                  <input
                    id={`app-${a.id}`}
                    type="checkbox"
                    className="check"
                    checked={a.context}
                    disabled={(!a.found && !a.context) || busyApp === a.id || (!!a.error && !a.context)}
                    title={a.error ?? undefined}
                    onChange={(e) => toggleApp(a, e.target.checked)}
                  />
                </li>
              ))}
            </ul>
            {apps?.filter((a) => a.found && a.error).map((a) => (
              <p key={a.id} className="small muted">{a.name}: {a.error}</p>
            ))}
            {restart.length > 0 && (
              <p className="small muted">Restart {restart.join(" and ")} to pick it up.</p>
            )}
          </section>

          <section className="dest">
            <h3 className="dest__title">Copy and paste</h3>
            <p className="muted small">
              ChatGPT, Claude and Gemini on the web can't be set up from your Mac. Paste your context into their
              personalization settings, and paste it again after you change it here.
            </p>
            <button className="btn btn--small" onClick={copyForWeb} disabled={!chars}>
              {copied ? "Copied" : "Copy personal context"}
            </button>
            <p className="muted small">
              {chars.toLocaleString()} characters.
              {chars > CHATGPT_FIELD && ` ChatGPT's fields take about ${CHATGPT_FIELD.toLocaleString()} each, so split it across them.`}
            </p>
          </section>

          {backups.length > 0 && (
            <p className="muted small">
              Before the first change, Hearth backed up {backups.map((b) => homeRelative(b)).join(", ")}.
            </p>
          )}
        </aside>
      </div>
    </main>
  );
}
