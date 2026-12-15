import { useEffect, useState } from "react";
import { api, type AgentStatus } from "./api";
import { Sidebar, type Page } from "./components/Sidebar";
import { MemoryPage } from "./pages/Memory";
import { ComingSoon } from "./pages/ComingSoon";
import "./App.css";

export default function App() {
  const [page, setPage] = useState<Page>("memory");
  const [agents, setAgents] = useState<AgentStatus[] | null>(null);

  useEffect(() => {
    api.agentStatus().then(setAgents).catch(() => setAgents([]));
  }, []);

  return (
    <div className="app">
      <Sidebar page={page} onNavigate={setPage} agents={agents} />
      {page === "memory" && <MemoryPage agents={agents} />}
      {page === "task" && (
        <ComingSoon title="New task">Running tasks through Claude Code, Codex and Muse Code comes next.</ComingSoon>
      )}
      {page === "connectors" && (
        <ComingSoon title="Connectors">Shared connectors come after tasks.</ComingSoon>
      )}
    </div>
  );
}
