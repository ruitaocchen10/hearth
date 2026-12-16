import { Channel, invoke } from "@tauri-apps/api/core";

export type MemoryFile = { path: string; content: string; template: boolean };

export type SyncStatus = "updated" | "unchanged" | "skipped" | "error";

export type SyncResult = {
  agent: string;
  path: string;
  status: SyncStatus;
  detail: string | null;
  backup: string | null;
  /** A file the user added, which they can remove. */
  custom: boolean;
};

/** An app that gets the personal context and connectors over MCP. */
export type McpApp = {
  id: string;
  name: string;
  /** Installed, or set up on this Mac at some point. */
  found: boolean;
  configPath: string;
  /** Set to load the personal context. */
  context: boolean;
  /** Why Hearth can't change the app's config file, if it can't. */
  error: string | null;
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
  /** Resolves to whether it is still the starter template. */
  saveMemory: (content: string) => invoke<boolean>("save_memory", { content }),
  syncMemory: () => invoke<SyncResult[]>("sync_memory"),
  agentStatus: () => invoke<AgentStatus[]>("agent_status"),
  userName: () => invoke<string>("user_name"),
  addContextFile: (path: string) => invoke<SyncResult[]>("add_context_file", { path }),
  removeContextFile: (path: string) => invoke<void>("remove_context_file", { path }),
};

export const appsApi = {
  list: () => invoke<McpApp[]>("list_apps"),
  setContext: (id: string, on: boolean) => invoke<void>("set_app_context", { id, on }),
};

/** "local" is a model on this Mac, run through Ollama. */
export type AgentId = "claude" | "codex" | "gemini" | "muse" | "local";

export type FailKind = "limit" | "auth" | "not_installed" | "stopped" | "failed";

export type TaskEvent =
  | { event: "session"; data: { id: string } }
  | { event: "model"; data: { id: string } }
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
  /** Runs the task in this space: its folder, instructions and connectors. */
  spaceId: string | null;
  /** For a local model: the conversation so far, since Ollama keeps no sessions. */
  history: { role: "user" | "assistant"; content: string }[] | null;
  /** Paths of pictures and videos attached to this turn, from `mediaApi`. */
  attachments: string[] | null;
};

export type Model = {
  id: string;
  label: string;
  description: string;
  efforts: string[];
  defaultEffort: string | null;
};

export type ModelCatalog = { claude: Model[]; codex: Model[]; gemini: Model[]; local?: Model[] };

export const modelsApi = {
  list: () => invoke<ModelCatalog>("list_models"),
};

export type LocalStatus = {
  running: boolean;
  host: string;
  models: { name: string; parameters: string | null; sizeBytes: number }[];
};

export const localApi = {
  /** Whether Ollama is running on this Mac, and the models downloaded to it. */
  status: () => invoke<LocalStatus>("local_models"),
};

/** Local models in the shape the model menus use. */
export function localCatalog(status: LocalStatus): Model[] {
  return status.models.map((m) => ({
    id: m.name,
    label: m.name,
    description: [m.parameters, `${(m.sizeBytes / 1e9).toFixed(1)} GB`].filter(Boolean).join(" · "),
    efforts: [],
    defaultEffort: null,
  }));
}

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
  /** Agent or app id → switched on. */
  agents: Partial<Record<string, boolean>>;
  signedIn: boolean;
  error: string | null;
};

export const connectorsApi = {
  list: () => invoke<Connector[]>("list_connectors"),
  add: (name: string, url: string) => invoke<Omit<Connector, "signedIn" | "error">>("add_connector", { name, url }),
  signIn: (id: string) => invoke<void>("sign_in_connector", { id }),
  setAgent: (id: string, agent: string, on: boolean) => invoke<void>("set_connector_agent", { id, agent, on }),
  remove: (id: string) => invoke<void>("remove_connector", { id }),
};

export type MemoryMode = "direct" | "suggest";

/** When a job runs, in local time. `day` 0 is Monday. */
export type Schedule =
  | { every: "day"; time: string }
  | { every: "weekdays"; time: string }
  | { every: "week"; day: number; time: string }
  | { every: "hours"; hours: number };

export type Job = {
  id: string;
  name: string;
  prompt: string;
  schedule: Schedule;
  /** null uses the space's default agent. */
  agent: AgentId | "auto" | null;
  model: string | null;
  allowEdits: boolean;
  enabled: boolean;
  /** How late a missed run may still start: null always, 0 never. */
  catchUpHours: number | null;
  createdAt: number;
};

export type JobStatus = {
  id: string;
  handled: number | null;
  status: "running" | "done" | "failed" | "skipped" | null;
  lastRunAt: number | null;
  conversationId: string | null;
  message: string | null;
  nextAt: number | null;
};

export type Space = {
  id: string;
  name: string;
  /** null means Auto. */
  defaultAgent: AgentId | "auto" | null;
  /** Connector ids this space's tasks may use. */
  connectors: string[];
  memoryMode: MemoryMode;
  createdAt: number;
  jobs: Job[];
};

export type SpaceDoc = "instructions" | "memory";

export const spacesApi = {
  list: () => invoke<Space[]>("list_spaces"),
  create: (name: string) => invoke<Space>("create_space", { name }),
  update: (space: Space) => invoke<Space>("update_space", { space }),
  remove: (id: string) => invoke<void>("delete_space", { id }),
  readDoc: (id: string, doc: SpaceDoc) => invoke<string>("read_space_doc", { id, doc }),
  saveDoc: (id: string, doc: SpaceDoc, content: string) => invoke<void>("save_space_doc", { id, doc, content }),
  folder: (id: string) => invoke<string>("space_folder", { id }),
};

export const jobsApi = {
  status: (spaceId: string) => invoke<JobStatus[]>("job_status", { spaceId }),
  /** Runs a job now, outside its schedule. Resolves to the conversation's id. */
  runNow: (spaceId: string, jobId: string) => invoke<string>("run_job_now", { spaceId, jobId }),
};

export const historyApi = {
  save: (spaceId: string | null, conversation: unknown) => invoke<void>("save_conversation", { spaceId, conversation }),
  list: () => invoke<unknown[]>("list_conversations"),
};

/** A picture or video attached to a prompt, copied into ~/Hearth/attachments. */
export type Attachment = { path: string; name: string; kind: "image" | "video" };

export const mediaApi = {
  /** Copies a file you dropped or picked. */
  addFile: (path: string) => invoke<Attachment>("add_attachment", { path }),
  /** Saves a picture you pasted. */
  addBytes: async (name: string, data: Blob) =>
    invoke<Attachment>("add_attachment_bytes", new Uint8Array(await data.arrayBuffer()), {
      headers: { "x-name": encodeURIComponent(name) },
    }),
  /** Which of these paths, as an answer wrote them, are pictures or videos on this Mac. */
  find: (cwd: string, candidates: string[]) => invoke<string[]>("find_media", { cwd, candidates }),
};
