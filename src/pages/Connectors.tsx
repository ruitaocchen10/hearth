import { useCallback, useEffect, useState } from "react";
import { appsApi, connectorsApi, type AgentId, type AgentStatus, type Connector, type McpApp } from "../api";
import { Icon } from "../components/Icon";
import { BrandLogo } from "../components/BrandLogo";

type CatalogItem = { name: string; url: string | null; about: string; note?: string };

const CATALOG: CatalogItem[] = [
  { name: "Vercel", url: "https://mcp.vercel.com", about: "Deployments, logs and projects" },
  { name: "Atlassian", url: "https://mcp.atlassian.com/v2/mcp", about: "Jira and Confluence" },
  { name: "Figma", url: "https://mcp.figma.com/mcp", about: "Designs and components" },
  { name: "Supabase", url: "https://mcp.supabase.com/mcp", about: "Databases and auth" },
  { name: "Linear", url: "https://mcp.linear.app/mcp", about: "Issues and projects" },
  { name: "Notion", url: "https://mcp.notion.com/mcp", about: "Pages and databases" },
  { name: "Sentry", url: "https://mcp.sentry.dev/mcp", about: "Errors and performance" },
  { name: "Buffer", url: "https://mcp.buffer.com/mcp", about: "Social posts, queue and analytics" },
  { name: "Canva", url: "https://mcp.canva.com/mcp", about: "Designs and brand assets" },
  { name: "Higgsfield", url: "https://mcp.higgsfield.ai/mcp", about: "AI images and video (paid plan)" },
  { name: "Zapier", url: "https://mcp.zapier.com/api/v1/connect", about: "Actions in thousands of other apps" },
  { name: "Stripe", url: "https://mcp.stripe.com", about: "Payments, customers and invoices" },
  { name: "Airtable", url: "https://mcp.airtable.com/mcp", about: "Bases and records" },
  { name: "Granola", url: "https://mcp.granola.ai/mcp", about: "Meeting notes" },
  { name: "Dropbox", url: "https://mcp.dropbox.com/mcp", about: "Files and folders" },
  { name: "Miro", url: "https://mcp.miro.com", about: "Boards and diagrams" },
  { name: "GitHub", url: null, about: "Repos, issues, pull requests", note: "Coming later: GitHub only lets apps registered in advance sign in." },
];

const AGENT_COLUMNS: { id: AgentId; name: string }[] = [
  { id: "claude", name: "Claude Code" },
  { id: "codex", name: "Codex" },
  { id: "gemini", name: "Gemini CLI" },
  { id: "muse", name: "Muse Code" },
];

const host = (url: string) => url.replace(/^https:\/\//, "").replace(/\/.*$/, "");

export function ConnectorsPage({ agents }: { agents: AgentStatus[] }) {
  const [connectors, setConnectors] = useState<Connector[] | null>(null);
  const [busy, setBusy] = useState<Record<string, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [customName, setCustomName] = useState("");
  const [customUrl, setCustomUrl] = useState("");
  const [apps, setApps] = useState<McpApp[]>([]);

  const refresh = useCallback(() => connectorsApi.list().then(setConnectors).catch((e) => setError(String(e))), []);
  useEffect(() => {
    refresh();
    appsApi.list().then(setApps).catch(() => {});
  }, [refresh]);

  // Apps on this Mac get a column too, and any app a connector is already in.
  const appColumns = apps.filter((a) => a.found || (connectors ?? []).some((c) => c.agents[a.id]));
  const columns: { id: string; name: string; app: boolean }[] = [
    ...AGENT_COLUMNS.map((a) => ({ ...a, app: false })),
    ...appColumns.map((a) => ({ id: a.id, name: a.name, app: true })),
  ];
  const colWidth = `${Math.floor(44 / columns.length)}%`;

  const installed = (a: AgentId) => agents.some((x) => x.id === a && x.installed);
  const setBusyFor = (key: string, label: string | null) =>
    setBusy((b) => {
      const next = { ...b };
      if (label) next[key] = label;
      else delete next[key];
      return next;
    });

  /** Sign in, then switch the connector on for every installed agent that can take it. */
  const signIn = async (id: string) => {
    setError(null);
    setBusyFor(id, "Finish signing in in your browser…");
    try {
      await connectorsApi.signIn(id);
      setBusyFor(id, "Adding to your agents…");
      for (const a of ["claude", "codex", "gemini"] as AgentId[]) {
        if (installed(a)) await connectorsApi.setAgent(id, a, true);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFor(id, null);
      refresh();
    }
  };

  const add = async (name: string, url: string) => {
    setError(null);
    const key = `add:${url}`;
    setBusyFor(key, "Checking…");
    try {
      const c = await connectorsApi.add(name, url);
      await refresh();
      setBusyFor(key, null);
      await signIn(c.id);
    } catch (e) {
      setError(String(e));
      setBusyFor(key, null);
    }
  };

  const toggle = async (c: Connector, agent: string, on: boolean) => {
    setError(null);
    setBusyFor(`${c.id}:${agent}`, "…");
    setConnectors((list) => list?.map((x) => (x.id === c.id ? { ...x, agents: { ...x.agents, [agent]: on } } : x)) ?? null);
    try {
      await connectorsApi.setAgent(c.id, agent, on);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFor(`${c.id}:${agent}`, null);
      refresh();
    }
  };

  const remove = async (c: Connector) => {
    setError(null);
    setBusyFor(c.id, "Removing…");
    try {
      await connectorsApi.remove(c.id);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFor(c.id, null);
      refresh();
    }
  };

  const added = new Set((connectors ?? []).map((c) => c.url));

  return (
    <main className="page">
      <header className="topbar">
        <span className="crumb">Connectors</span>
        <span className="topbar__status">
          {connectors ? `${connectors.length} connector${connectors.length === 1 ? "" : "s"}` : "Loading…"}
        </span>
      </header>
      <section className="doc doc--wide">
        <span className="doc__icon"><Icon name="plug" size={56} stroke={1.3} /></span>
        <h1 className="doc__title">Connectors</h1>
        <p className="lede">
          Sign in once here and every agent or app you tick can use it, including Cursor, Claude Desktop, Windsurf
          and VS Code. Your sign-ins stay in your Mac's Keychain; each app only gets a small helper that fetches
          them, never the tokens themselves.
        </p>

        {error && <div className="alert" role="alert">{error}</div>}

        {connectors && connectors.length > 0 && (
          <div className="table-wrap">
            <table className="t">
              <thead>
                <tr>
                  <th scope="col" style={{ width: "28%" }}>Connector</th>
                  <th scope="col" style={{ width: "30%" }}>Sign-in</th>
                  {columns.map((a) => (
                    <th key={a.id} scope="col" className="c" style={{ width: colWidth }}>{a.name}</th>
                  ))}
                  <th scope="col" style={{ width: "8%" }}><span className="visually-hidden">Actions</span></th>
                </tr>
              </thead>
              <tbody>
                {connectors.map((c) => (
                  <tr key={c.id}>
                    <th scope="row">
                      <div className="nm-row">
                        <BrandLogo url={c.url} name={c.name} />
                        <div className="nm">{c.name}<span>{host(c.url)}</span></div>
                      </div>
                    </th>
                    <td>
                      {busy[c.id] ? (
                        <span className="muted small">{busy[c.id]}</span>
                      ) : c.signedIn ? (
                        <span className="tag tag--green">Signed in</span>
                      ) : (
                        <button className="btn btn--small btn--primary" onClick={() => signIn(c.id)}>Sign in</button>
                      )}
                    </td>
                    {columns.map((a) => {
                      const supported = a.id !== "muse";
                      const present = a.app ? apps.some((x) => x.id === a.id && x.found) : installed(a.id as AgentId);
                      const on = !!c.agents[a.id];
                      // Something switched on can always be switched off, even if the app is gone.
                      const disabled = (!on && (!supported || !present || !c.signedIn)) || !!busy[c.id] || !!busy[`${c.id}:${a.id}`];
                      const title = !supported ? "Muse Code support is coming" : !present ? `${a.name} isn't on this Mac` : !c.signedIn ? "Sign in first" : a.app ? `Restart ${a.name} after changing this` : undefined;
                      return (
                        <td key={a.id} className="c">
                          <input
                            type="checkbox"
                            className="check"
                            aria-label={`${c.name} in ${a.name}`}
                            title={title}
                            checked={!!c.agents[a.id]}
                            disabled={disabled}
                            onChange={(e) => toggle(c, a.id, e.target.checked)}
                          />
                        </td>
                      );
                    })}
                    <td>
                      <button className="btn btn--small btn--ghost-quiet" onClick={() => remove(c)} disabled={!!busy[c.id]}>
                        Remove
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        <h2 className="section-title">Add a connector</h2>
        <div className="catalog">
          {CATALOG.filter((item) => !item.url || !added.has(item.url)).map((item) => (
            <div key={item.name} className="card">
              <BrandLogo url={item.url} name={item.name} size={36} />
              <div className="card__text">
                <span className="card__name">{item.name}</span>
                <span className="card__about">{item.note ?? item.about}</span>
              </div>
              {item.url ? (
                <button className="btn btn--small" onClick={() => add(item.name, item.url!)} disabled={!!busy[`add:${item.url}`]}>
                  {busy[`add:${item.url}`] ?? "Connect"}
                </button>
              ) : (
                <span className="tag tag--gray">Later</span>
              )}
            </div>
          ))}
        </div>

        <form
          className="custom"
          onSubmit={(e) => {
            e.preventDefault();
            if (customName.trim() && customUrl.trim()) add(customName, customUrl).then(() => { setCustomName(""); setCustomUrl(""); });
          }}
        >
          <div className="custom__field">
            <label htmlFor="cname">Name</label>
            <input id="cname" value={customName} onChange={(e) => setCustomName(e.target.value)} placeholder="My server" />
          </div>
          <div className="custom__field custom__field--grow">
            <label htmlFor="curl">MCP server address</label>
            <input id="curl" value={customUrl} onChange={(e) => setCustomUrl(e.target.value)} placeholder="https://…/mcp" />
          </div>
          <button className="btn" type="submit" disabled={!customName.trim() || !customUrl.trim()}>Add</button>
        </form>
      </section>
    </main>
  );
}
