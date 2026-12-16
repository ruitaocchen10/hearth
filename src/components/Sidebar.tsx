import * as Menu from "@radix-ui/react-dropdown-menu";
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
  /** The name on this Mac's account, for the profile button. */
  userName: string;
  /** Personal context is still the blank starter template. */
  contextEmpty: boolean;
};

export function Sidebar({
  page, onNavigate, agents, recents, activeId, onOpen, onNewTask, spaces, activeSpaceId, onOpenSpace, onNewSpace, userName, contextEmpty,
}: Props) {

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
        <ProfileMenu page={page} onNavigate={onNavigate} agents={agents} userName={userName} contextEmpty={contextEmpty} />
      </div>
    </nav>
  );
}

const initials = (name: string) =>
  name.split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0]!.toUpperCase()).join("") || "?";

/** You, at the bottom of the sidebar: your personal context, your connectors and
 *  the agents on this Mac, in a menu that opens upward. */
function ProfileMenu({ page, onNavigate, agents, userName, contextEmpty }: {
  page: Page;
  onNavigate: (page: Page) => void;
  agents: AgentStatus[] | null;
  userName: string;
  contextEmpty: boolean;
}) {
  const ready = (agents ?? []).filter((a) => a.installed).length;
  const total = agents?.length ?? 0;
  const here = page === "memory" || page === "connectors";
  return (
    <Menu.Root>
      <Menu.Trigger className={`profile${here ? " profile--active" : ""}`} aria-label={`${userName || "You"}: personal context, connectors and agents`}>
        <span className="profile__avatar" aria-hidden="true">
          {initials(userName)}
          {contextEmpty && <span className="profile__badge" />}
        </span>
        <span className="profile__text">
          <span className="profile__name">{userName || "You"}</span>
          <span className="profile__sub">{agents ? `${ready} of ${total} agents ready` : "Checking agents…"}</span>
        </span>
        <Icon name="chevron" size={14} stroke={2} />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content className="profile-menu" side="top" align="start" sideOffset={6} collisionPadding={8}>
          <Menu.Item className={`profile-menu__item${page === "memory" ? " profile-menu__item--on" : ""}`} onSelect={() => onNavigate("memory")}>
            <Icon name="user" size={16} />
            <span className="profile-menu__text">
              <span>Personal context</span>
              <span className="profile-menu__note">{contextEmpty ? "Not filled in yet" : "What every agent knows about you"}</span>
            </span>
            {contextEmpty && <span className="profile__badge profile__badge--inline" aria-label="Not filled in yet" />}
          </Menu.Item>
          <Menu.Item className={`profile-menu__item${page === "connectors" ? " profile-menu__item--on" : ""}`} onSelect={() => onNavigate("connectors")}>
            <Icon name="plug" size={16} />
            <span className="profile-menu__text">
              <span>Connectors</span>
              <span className="profile-menu__note">Apps your agents can use</span>
            </span>
          </Menu.Item>
          <Menu.Separator className="profile-menu__sep" />
          <Menu.Label className="profile-menu__label">Agents on this Mac</Menu.Label>
          <div className="profile-menu__agents">
            {(agents ?? []).map((a) => (
              <span key={a.id} className="agent" title={a.installed ? a.path ?? "" : `${a.command} isn't installed`}>
                <span className={`dot${a.installed ? " dot--on" : ""}`} />
                {a.name}
                {!a.installed && <span className="profile-menu__note">{a.id === "local" ? "not running" : "not installed"}</span>}
              </span>
            ))}
          </div>
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
