import type { AgentId, Model, ModelCatalog } from "./api";

/** Who runs a task, on which model, at what effort. null means the agent's own default. */
export type Target = { agent: AgentId; model: string | null; effort: string | null };

export type Prefs = Record<AgentId, { model: string | null; effort: string | null }>;

const DEFAULT_PREFS: Prefs = {
  claude: { model: null, effort: null },
  codex: { model: null, effort: null },
  gemini: { model: null, effort: null },
  muse: { model: null, effort: null },
  local: { model: null, effort: null },
};

const DEFAULT_COMPARE: [Target, Target] = [
  { agent: "claude", model: null, effort: null },
  { agent: "codex", model: null, effort: null },
];

/** Effort levels the CLIs accept when the model isn't in a known list. */
export const GENERIC_EFFORTS: Record<AgentId, string[]> = {
  claude: ["low", "medium", "high", "xhigh", "max"],
  codex: ["low", "medium", "high", "xhigh", "max"],
  gemini: [],
  muse: [],
  local: [],
};

export const EFFORT_LABELS: Record<string, string> = {
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "Extra high",
  max: "Max",
  ultra: "Ultra",
  persistent: "Persistent",
};

function read<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    return raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
  } catch {
    return fallback;
  }
}

export const loadPrefs = () => read<Prefs>("hearth.modelPrefs", DEFAULT_PREFS);
export const savePrefs = (p: Prefs) => localStorage.setItem("hearth.modelPrefs", JSON.stringify(p));

export function loadCompare(): [Target, Target] {
  try {
    const raw = localStorage.getItem("hearth.compare");
    const v = raw ? JSON.parse(raw) : null;
    return Array.isArray(v) && v.length === 2 ? (v as [Target, Target]) : DEFAULT_COMPARE;
  } catch {
    return DEFAULT_COMPARE;
  }
}
export const saveCompare = (c: [Target, Target]) => localStorage.setItem("hearth.compare", JSON.stringify(c));

export function modelsFor(catalog: ModelCatalog | null, agent: AgentId): Model[] {
  if (!catalog) return [];
  if (agent === "claude") return catalog.claude;
  if (agent === "codex") return catalog.codex;
  if (agent === "gemini") return catalog.gemini ?? [];
  if (agent === "local") return catalog.local ?? [];
  return [];
}

export function modelLabel(catalog: ModelCatalog | null, agent: AgentId, model: string | null): string | null {
  if (!model) return null;
  return modelsFor(catalog, agent).find((m) => m.id === model)?.label ?? model;
}

export function effortsFor(catalog: ModelCatalog | null, agent: AgentId, model: string | null): string[] {
  const known = model ? modelsFor(catalog, agent).find((m) => m.id === model) : null;
  return known?.efforts.length ? known.efforts : GENERIC_EFFORTS[agent];
}
