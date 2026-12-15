import type { AgentStatus } from "../api";
import { Icon } from "./Icon";

export type Page = "task" | "memory" | "connectors";

type Props = {
  page: Page;
  onNavigate: (page: Page) => void;
  agents: AgentStatus[] | null;
};

export function Sidebar({ page, onNavigate, agents }: Props) {
  const item = (id: Page, label: string, icon: Parameters<typeof Icon>[0]["name"]) => (
    <button className={`nav${page === id ? " nav--active" : ""}`} aria-current={page === id ? "page" : undefined} onClick={() => onNavigate(id)}>
      <Icon name={icon} />
      {label}
    </button>
  );

  return (
    <nav className="sidebar" aria-label="Main">
      <div className="sidebar__brand">
        <div className="logo" aria-hidden="true">S</div>
        <span>Switchboard</span>
      </div>
      {item("task", "New task", "plus")}
      {item("memory", "Memory", "doc")}
      {item("connectors", "Connectors", "plug")}

      <div className="sidebar__label">Recents</div>
      <div className="sidebar__empty">Tasks you run will show up here.</div>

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
