import { invoke } from "@tauri-apps/api/core";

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
