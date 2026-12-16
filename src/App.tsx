import { useEffect, useState } from "react";
import { api, localApi, localCatalog, modelsApi, spacesApi, tasksApi, type AgentStatus, type ModelCatalog, type Space } from "./api";
import { useConversations } from "./conversations";
import { Sidebar, type Page } from "./components/Sidebar";
import { ContextPage } from "./pages/Context";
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
  const { conversations, send, retryIn, stop, setProposal } = useConversations();
  const [userName, setUserName] = useState("");
  const [contextEmpty, setContextEmpty] = useState(false);
  useEffect(() => {
    api.userName().then(setUserName).catch(() => {});
  }, []);
  // Checked again on every page change, so the reminder goes once you fill it in.
  useEffect(() => {
    api.readMemory().then((m) => setContextEmpty(m.template)).catch(() => {});
  }, [page]);

  useEffect(() => {
    api.agentStatus().then(setAgents).catch(() => setAgents([]));
    tasksApi.defaultWorkspace().then(setDefaultCwd).catch(() => {});
    // Hosted models and the ones downloaded to Ollama load separately; either can arrive first.
    modelsApi
      .list()
      .then((c) => setCatalog((now) => ({ ...c, local: now?.local ?? [] })))
      .catch(() => setCatalog((now) => ({ claude: [], codex: [], gemini: [], local: now?.local ?? [] })));
    localApi
      .status()
      .then((s) => setCatalog((now) => ({ claude: now?.claude ?? [], codex: now?.codex ?? [], gemini: now?.gemini ?? [], local: localCatalog(s) })))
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

  const changeSpace = (s: Space) => setSpaces((all) => all.map((x) => (x.id === s.id ? s : x)));

  const taskProps = {
    agents: agents ?? [],
    defaultCwd,
    catalog,
    onStop: stop,
    onSpaceChange: changeSpace,
    onOpenContext: () => setPage("memory"),
  };

  const newSpace = async () => {
    const created = await spacesApi.create("Untitled space");
    setSpaces((all) => [...all, created]);
    setActiveId(null);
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
          setActiveId(null);
          setSpaceId(id);
          setPage("space");
        }}
        onNewSpace={() => newSpace().catch(() => {})}
        userName={userName}
        contextEmpty={contextEmpty}
      />
      {page === "task" && (
        <TaskPage
          key={active?.id ?? `new-${taskSpaceId ?? ""}`}
          {...taskProps}
          conversation={active}
          space={taskSpace}
          spaceFolder={spaceFolder}
          onSend={(prompt, choice, setup, attachments) => setActiveId(send(activeId, prompt, choice, agents ?? [], setup, attachments))}
          onRetry={(turnId, target) => active && retryIn(active.id, turnId, target)}
          onProposal={(runId, index, status) => active && setProposal(active.id, runId, index, status)}
        />
      )}
      {page === "space" && openSpace && (
        <SpacePage
          key={openSpace.id}
          space={openSpace}
          conversations={conversations}
          composer={
            <TaskPage
              {...taskProps}
              key={`${openSpace.id}-${openSpace.defaultAgent ?? "auto"}`}
              variant="space"
              conversation={null}
              space={openSpace}
              spaceFolder={spaceFolder}
              onSend={(prompt, choice, setup, attachments) => {
                setActiveId(send(null, prompt, choice, agents ?? [], setup, attachments));
                setPage("task");
              }}
              onRetry={() => {}}
              onProposal={() => {}}
            />
          }
          onChange={changeSpace}
          onDeleted={(id) => {
            setSpaces((all) => all.filter((x) => x.id !== id));
            setSpaceId(null);
            setPage("task");
          }}
          onOpenTask={openTask}
        />
      )}
      {page === "memory" && <ContextPage />}
      {page === "connectors" && <ConnectorsPage agents={agents ?? []} />}
    </div>
  );
}
