import { Channel, invoke } from "@tauri-apps/api/core";

export type MemoryFile = { path: string; content: string };

export type SyncStatus = "updated" | "unchanged" | "skipped" | "error";

export type SyncResult = {
  agent: string;
  path: string;
  status: SyncStatus;
  detail: string | null;
  backup: string | null;
};

export type AgentStatus = {
  id: string;
  name: string;
  command: string;
  installed: boolean;
  path: string | null;
};

export const api = {
  readMemory: () => invoke<MemoryFile>("read_memory"),
  saveMemory: (content: string) => invoke<void>("save_memory", { content }),
  syncMemory: () => invoke<SyncResult[]>("sync_memory"),
  agentStatus: () => invoke<AgentStatus[]>("agent_status"),
};

export type AgentId = "claude" | "codex" | "muse";

export type FailKind = "limit" | "auth" | "not_installed" | "stopped" | "failed";

export type TaskEvent =
  | { event: "session"; data: { id: string } }
  | { event: "text"; data: { delta: string } }
  | { event: "message"; data: { text: string } }
  | { event: "tool"; data: { label: string } }
  | { event: "usage"; data: { label: string } }
  | { event: "done"; data: { costUsd: number | null } }
  | { event: "failed"; data: { kind: FailKind; message: string } };

export type RunRequest = {
  runId: string;
  agent: AgentId;
  prompt: string;
  cwd: string;
  allowEdits: boolean;
  resume: string | null;
  model: string | null;
  effort: string | null;
};

export type Model = {
  id: string;
  label: string;
  description: string;
  efforts: string[];
  defaultEffort: string | null;
};

export type ModelCatalog = { claude: Model[]; codex: Model[] };

export const modelsApi = {
  list: () => invoke<ModelCatalog>("list_models"),
};

export const tasksApi = {
  defaultWorkspace: () => invoke<string>("default_workspace"),
  run: (req: RunRequest, onEvent: (e: TaskEvent) => void) => {
    const channel = new Channel<TaskEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("run_task", { ...req, onEvent: channel });
  },
  stop: (runId: string) => invoke<void>("stop_task", { runId }),
};

export type Connector = {
  id: string;
  name: string;
  url: string;
  agents: Partial<Record<AgentId, boolean>>;
  signedIn: boolean;
  error: string | null;
};

export const connectorsApi = {
  list: () => invoke<Connector[]>("list_connectors"),
  add: (name: string, url: string) => invoke<Omit<Connector, "signedIn" | "error">>("add_connector", { name, url }),
  signIn: (id: string) => invoke<void>("sign_in_connector", { id }),
  setAgent: (id: string, agent: AgentId, on: boolean) => invoke<void>("set_connector_agent", { id, agent, on }),
  remove: (id: string) => invoke<void>("remove_connector", { id }),
};
