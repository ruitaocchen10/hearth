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

/** What each alias, and each agent's default (""), last turned out to be, keyed agent|alias.
 *  Starts from what the aliases meant when this was written; every run that reports its
 *  exact model updates it, so the names follow new releases. */
const RESOLVED_SEED: Record<string, string> = {
  "claude|": "claude-opus-5-5",
  "claude|fable": "claude-fable-5-2",
  "claude|opus": "claude-opus-5-5",
  "claude|sonnet": "claude-sonnet-5-5",
};
const RESOLVED_KEY = "hearth.resolvedModels";

function resolvedModels(): Record<string, string> {
  try {
    return { ...RESOLVED_SEED, ...JSON.parse(localStorage.getItem(RESOLVED_KEY) ?? "{}") };
  } catch {
    return RESOLVED_SEED;
  }
}

/** Remembers the exact model an agent ran for the alias (or default) it was given. */
export function rememberResolved(agent: AgentId, model: string | null, exact: string) {
  const all = resolvedModels();
  const key = `${agent}|${model ?? ""}`;
  if (all[key] === exact) return;
  localStorage.setItem(RESOLVED_KEY, JSON.stringify({ ...all, [key]: exact }));
}

/** The exact model an alias or the default currently means, if known. */
export function resolvedModel(agent: AgentId, model: string | null): string | null {
  return resolvedModels()[`${agent}|${model ?? ""}`] ?? null;
}

/** A model's name with its exact version where known: "Sonnet 5.5", not "Sonnet".
 *  null for the agent's default when what it means isn't known. */
export function modelLabel(catalog: ModelCatalog | null, agent: AgentId, model: string | null): string | null {
  const exact = resolvedModel(agent, model);
  if (exact) return prettyModel(exact);
  if (!model) return null;
  return modelsFor(catalog, agent).find((m) => m.id === model)?.label ?? model;
}

/** An exact model id as a name: claude-sonnet-5-5 → Sonnet 5.5, gemini-3-pro → Gemini 3 Pro.
 *  Anything else shows as it is. */
export function prettyModel(id: string): string {
  const bare = id.replace(/\[.*\]$/, "").replace(/-\d{8}$/, "");
  const cap = (w: string) => w.charAt(0).toUpperCase() + w.slice(1);
  const claude = /^claude-([a-z]+)-(\d+(?:-\d+)*)$/.exec(bare);
  if (claude) return `${cap(claude[1])} ${claude[2].replace(/-/g, ".")}`;
  if (bare.startsWith("gemini-")) return bare.split("-").map(cap).join(" ");
  return id;
}

export function effortsFor(catalog: ModelCatalog | null, agent: AgentId, model: string | null): string[] {
  const known = model ? modelsFor(catalog, agent).find((m) => m.id === model) : null;
  return known?.efforts.length ? known.efforts : GENERIC_EFFORTS[agent];
}
