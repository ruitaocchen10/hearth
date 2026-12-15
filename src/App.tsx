import { useEffect, useState } from "react";
import { api, tasksApi, type AgentStatus } from "./api";
import { useConversations } from "./conversations";
import { Sidebar, type Page } from "./components/Sidebar";
import { MemoryPage } from "./pages/Memory";
import { TaskPage } from "./pages/Task";
import { ComingSoon } from "./pages/ComingSoon";
import "./App.css";

export default function App() {
  const [page, setPage] = useState<Page>("task");
  const [agents, setAgents] = useState<AgentStatus[] | null>(null);
  const [defaultCwd, setDefaultCwd] = useState("");
  const [activeId, setActiveId] = useState<string | null>(null);
  const { conversations, send, retryIn, stop } = useConversations();

  useEffect(() => {
    api.agentStatus().then(setAgents).catch(() => setAgents([]));
    tasksApi.defaultWorkspace().then(setDefaultCwd).catch(() => {});
  }, []);

  const active = conversations.find((c) => c.id === activeId) ?? null;
  const recents = conversations.map((c) => ({
    id: c.id,
    title: c.title,
    running: c.turns.some((t) => t.runs.some((r) => r.status === "running")),
  }));

  return (
    <div className="app">
      <Sidebar
        page={page}
        onNavigate={setPage}
        agents={agents}
        recents={recents}
        activeId={activeId}
        onOpen={(id) => {
          setActiveId(id);
          setPage("task");
        }}
        onNewTask={() => {
          setActiveId(null);
          setPage("task");
        }}
      />
      {page === "task" && (
        <TaskPage
          key={active?.id ?? "new"}
          conversation={active}
          agents={agents ?? []}
          defaultCwd={defaultCwd}
          onSend={(prompt, choice, options) => setActiveId(send(activeId, prompt, choice, agents ?? [], options))}
          onRetry={(turnId, agent) => active && retryIn(active.id, turnId, agent)}
          onStop={stop}
        />
      )}
      {page === "memory" && <MemoryPage agents={agents} />}
      {page === "connectors" && <ComingSoon title="Connectors">Shared connectors come next.</ComingSoon>}
    </div>
  );
}
