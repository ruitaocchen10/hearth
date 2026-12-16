import type { AgentStatus, Space } from "../api";
import { Icon } from "./Icon";

export type Page = "task" | "memory" | "connectors" | "space";

type Props = {
  page: Page;
  onNavigate: (page: Page) => void;
  agents: AgentStatus[] | null;
  recents: { id: string; title: string; running: boolean }[];
  activeId: string | null;
  onOpen: (id: string) => void;
  onNewTask: () => void;
  spaces: Space[];
  activeSpaceId: string | null;
  onOpenSpace: (id: string) => void;
  onNewSpace: () => void;
};

export function Sidebar({ page, onNavigate, agents, recents, activeId, onOpen, onNewTask, spaces, activeSpaceId, onOpenSpace, onNewSpace }: Props) {
  const item = (id: Page, label: string, icon: Parameters<typeof Icon>[0]["name"]) => (
    <button className={`nav${page === id ? " nav--active" : ""}`} aria-current={page === id ? "page" : undefined} onClick={() => onNavigate(id)}>
      <Icon name={icon} />
      {label}
    </button>
  );

  return (
    <nav className="sidebar" aria-label="Main">
      <div className="sidebar__brand">
        <div className="logo" aria-hidden="true">H</div>
        <span>Hearth</span>
      </div>
      <button className={`nav${page === "task" && !activeId ? " nav--active" : ""}`} onClick={onNewTask}>
        <Icon name="plus" />
        New task
      </button>
      {item("memory", "Personal context", "user")}
      {item("connectors", "Connectors", "plug")}

      <div className="sidebar__label">Spaces</div>
      {spaces.map((s) => {
        const active = page === "space" && activeSpaceId === s.id;
        return (
          <button key={s.id} className={`nav${active ? " nav--active" : ""}`} aria-current={active ? "page" : undefined} onClick={() => onOpenSpace(s.id)} title={s.name}>
            <Icon name="box" />
            <span className="nav__text">{s.name}</span>
          </button>
        );
      })}
      <button className="nav nav--quiet" onClick={onNewSpace}>
        <Icon name="plus" />
        New space
      </button>

      <div className="sidebar__label">Recents</div>
      {recents.length === 0 && <div className="sidebar__empty">Tasks you run will show up here.</div>}
      {recents.map((r) => (
        <button
          key={r.id}
          className={`nav nav--recent${page === "task" && activeId === r.id ? " nav--active" : ""}`}
          aria-current={page === "task" && activeId === r.id ? "page" : undefined}
          onClick={() => onOpen(r.id)}
          title={r.title}
        >
          <span className="nav__text">{r.title}</span>
          {r.running && <span className="dot dot--busy" aria-label="Running" />}
        </button>
      ))}

      <div className="sidebar__footer">
        <div className="agents" aria-label="Agents on this Mac">
          {(agents ?? []).map((a) => (
            <span key={a.id} className="agent" title={a.installed ? a.path ?? "" : `${a.command} isn't installed`}>
              <span className={`dot${a.installed ? " dot--on" : ""}`} />
              {a.name}
            </span>
          ))}
        </div>
      </div>
    </nav>
  );
}
