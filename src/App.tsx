import { useEffect, useState } from "react";
import { api, localApi, localCatalog, modelsApi, spacesApi, tasksApi, type AgentStatus, type ModelCatalog, type Space } from "./api";
import { useConversations } from "./conversations";
import { Sidebar, type Page } from "./components/Sidebar";
import { MemoryPage } from "./pages/Memory";
import { TaskPage } from "./pages/Task";
import { ConnectorsPage } from "./pages/Connectors";
import { SpacePage } from "./pages/Space";
import "./App.css";

export default function App() {
  const [page, setPage] = useState<Page>("task");
  const [agents, setAgents] = useState<AgentStatus[] | null>(null);
  const [defaultCwd, setDefaultCwd] = useState("");
  const [catalog, setCatalog] = useState<ModelCatalog | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [spaces, setSpaces] = useState<Space[]>([]);
  /** The space open on the space page, or the one a new task starts in. */
  const [spaceId, setSpaceId] = useState<string | null>(null);
  const [spaceFolder, setSpaceFolder] = useState("");
  const { conversations, send, retryIn, stop } = useConversations();

  useEffect(() => {
    api.agentStatus().then(setAgents).catch(() => setAgents([]));
    tasksApi.defaultWorkspace().then(setDefaultCwd).catch(() => {});
    // Hosted models and the ones downloaded to Ollama load separately; either can arrive first.
    modelsApi
      .list()
      .then((c) => setCatalog((now) => ({ ...c, local: now?.local ?? [] })))
      .catch(() => setCatalog((now) => ({ claude: [], codex: [], local: now?.local ?? [] })));
    localApi
      .status()
      .then((s) => setCatalog((now) => ({ claude: now?.claude ?? [], codex: now?.codex ?? [], local: localCatalog(s) })))
      .catch(() => {});
    spacesApi.list().then(setSpaces).catch(() => {});
  }, []);

  const active = conversations.find((c) => c.id === activeId) ?? null;
  // An open task shows its own space; a new one starts in the space it was started from.
  const taskSpaceId = active ? active.spaceId : spaceId;
  const taskSpace = spaces.find((s) => s.id === taskSpaceId) ?? null;
  const openSpace = spaces.find((s) => s.id === spaceId) ?? null;

  useEffect(() => {
    if (!taskSpaceId) return setSpaceFolder("");
    spacesApi.folder(taskSpaceId).then(setSpaceFolder).catch(() => setSpaceFolder(""));
  }, [taskSpaceId]);

  const recents = conversations.map((c) => ({
    id: c.id,
    title: c.title,
    running: c.turns.some((t) => t.runs.some((r) => r.status === "running")),
  }));

  const openTask = (id: string) => {
    setActiveId(id);
    setPage("task");
  };

  const newSpace = async () => {
    const created = await spacesApi.create("Untitled space");
    setSpaces((all) => [...all, created]);
    setSpaceId(created.id);
    setPage("space");
  };

  return (
    <div className="app">
      <Sidebar
        page={page}
        onNavigate={setPage}
        agents={agents}
        recents={recents}
        activeId={activeId}
        onOpen={openTask}
        onNewTask={() => {
          setActiveId(null);
          setSpaceId(null);
          setPage("task");
        }}
        spaces={spaces}
        activeSpaceId={spaceId}
        onOpenSpace={(id) => {
          setSpaceId(id);
          setPage("space");
        }}
        onNewSpace={() => newSpace().catch(() => {})}
      />
      {page === "task" && (
        <TaskPage
          key={active?.id ?? `new-${taskSpaceId ?? ""}`}
          conversation={active}
          agents={agents ?? []}
          defaultCwd={defaultCwd}
          catalog={catalog}
          space={taskSpace}
          spaceFolder={spaceFolder}
          onSend={(prompt, choice, setup) => setActiveId(send(activeId, prompt, choice, agents ?? [], setup))}
          onRetry={(turnId, target) => active && retryIn(active.id, turnId, target)}
          onStop={stop}
        />
      )}
      {page === "space" && openSpace && (
        <SpacePage
          key={openSpace.id}
          space={openSpace}
          conversations={conversations}
          onChange={(s) => setSpaces((all) => all.map((x) => (x.id === s.id ? s : x)))}
          onDeleted={(id) => {
            setSpaces((all) => all.filter((x) => x.id !== id));
            setSpaceId(null);
            setPage("task");
          }}
          onNewTask={() => {
            setActiveId(null);
            setPage("task");
          }}
          onOpenTask={openTask}
        />
      )}
      {page === "memory" && <MemoryPage agents={agents} />}
      {page === "connectors" && <ConnectorsPage agents={agents ?? []} />}
    </div>
  );
}
