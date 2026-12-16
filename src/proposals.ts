import { spacesApi, type AgentId, type Connector, type MemoryMode, type Schedule, type Space } from "./api";
import { cleanSchedule, newJob, scheduleLabel } from "./jobs";

/** A change to a space's setup that an agent proposed in a ```hearth-space block. */
export type Proposal = {
  defaultAgent?: AgentId | "auto";
  connectors?: string[];
  memoryMode?: MemoryMode;
  instructions?: string;
  memoryAdd?: string[];
  jobAdd?: { name: string; prompt: string; schedule: Schedule; allowEdits: boolean }[];
};

export type ProposalStatus = "applied" | "discarded";

const BLOCK = /```hearth-space[^\n]*\n([\s\S]*?)```/g;
const AGENTS = ["auto", "claude", "codex", "gemini", "muse", "local"];

/** Keeps only the keys Hearth knows, with values of the right shape. Anything else is dropped. */
function clean(raw: unknown): Proposal | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const r = raw as Record<string, unknown>;
  const p: Proposal = {};
  if (typeof r.defaultAgent === "string" && AGENTS.includes(r.defaultAgent)) p.defaultAgent = r.defaultAgent as Proposal["defaultAgent"];
  if (Array.isArray(r.connectors) && r.connectors.every((c) => typeof c === "string")) p.connectors = [...new Set(r.connectors as string[])];
  if (r.memoryMode === "direct" || r.memoryMode === "suggest") p.memoryMode = r.memoryMode;
  if (typeof r.instructions === "string") p.instructions = r.instructions;
  if (Array.isArray(r.memoryAdd)) {
    const lines = r.memoryAdd.filter((m): m is string => typeof m === "string" && m.trim() !== "").map((m) => m.trim());
    if (lines.length) p.memoryAdd = lines;
  }
  if (Array.isArray(r.jobAdd)) {
    const jobs = r.jobAdd.flatMap((j) => {
      if (!j || typeof j !== "object") return [];
      const o = j as Record<string, unknown>;
      const schedule = cleanSchedule(o.schedule);
      if (typeof o.name !== "string" || !o.name.trim() || typeof o.prompt !== "string" || !o.prompt.trim() || !schedule) return [];
      return [{ name: o.name.trim(), prompt: o.prompt.trim(), schedule, allowEdits: o.allowEdits === true }];
    });
    if (jobs.length) p.jobAdd = jobs;
  }
  return Object.keys(p).length ? p : null;
}

/** The proposals in an answer, and the answer with their blocks taken out. */
export function extractProposals(text: string): { text: string; proposals: Proposal[] } {
  const proposals: Proposal[] = [];
  const rest = text.replace(BLOCK, (_, body: string) => {
    try {
      const p = clean(JSON.parse(body));
      if (p) proposals.push(p);
    } catch {
      return _; // Not valid JSON: leave it in the answer so nothing is silently lost.
    }
    return "";
  });
  return { text: proposals.length ? rest.trimEnd() : text, proposals };
}

const AGENT_LABELS: Record<string, string> = { auto: "Auto", claude: "Claude Code", codex: "Codex", gemini: "Gemini CLI", muse: "Muse Code", local: "Local model" };
const MODE_LABELS: Record<MemoryMode, string> = { direct: "Agents add to it", suggest: "Agents suggest, you add" };

export type ChangeLine = { label: string; detail: string; long?: string };

/** What applying a proposal would change, in words, against the space as it is now. */
export function describe(p: Proposal, space: Space, connectors: Connector[]): { lines: ChangeLine[]; unknown: string[] } {
  const lines: ChangeLine[] = [];
  const name = (id: string) => connectors.find((c) => c.id === id)?.name ?? id;
  const known = new Set(connectors.map((c) => c.id));
  const unknown = (p.connectors ?? []).filter((c) => !known.has(c));
  if (p.defaultAgent && p.defaultAgent !== (space.defaultAgent ?? "auto")) {
    lines.push({ label: "Default agent", detail: `${AGENT_LABELS[space.defaultAgent ?? "auto"]} → ${AGENT_LABELS[p.defaultAgent]}` });
  }
  if (p.connectors) {
    const next = p.connectors.filter((c) => known.has(c));
    const added = next.filter((c) => !space.connectors.includes(c));
    const removed = space.connectors.filter((c) => !next.includes(c));
    if (added.length || removed.length) {
      const parts = [...added.map((c) => `+ ${name(c)}`), ...removed.map((c) => `− ${name(c)}`)];
      lines.push({ label: "Connectors", detail: parts.join(", ") });
    }
  }
  if (p.memoryMode && p.memoryMode !== space.memoryMode) {
    lines.push({ label: "Memory", detail: `${MODE_LABELS[space.memoryMode]} → ${MODE_LABELS[p.memoryMode]}` });
  }
  if (p.instructions !== undefined) {
    lines.push({ label: "Instructions", detail: "Replace with new instructions", long: p.instructions });
  }
  if (p.memoryAdd) {
    lines.push({ label: "Add to memory", detail: p.memoryAdd.length === 1 ? p.memoryAdd[0] : `${p.memoryAdd.length} entries`, long: p.memoryAdd.length > 1 ? p.memoryAdd.map((m) => `- ${m}`).join("\n") : undefined });
  }
  for (const j of p.jobAdd ?? []) {
    lines.push({
      label: "Scheduled job",
      detail: `${j.name}: ${scheduleLabel(j.schedule).toLowerCase()}${j.allowEdits ? ", can edit files" : ""}`,
      long: j.prompt,
    });
  }
  return { lines, unknown };
}

/** Applies a proposal to the space. Returns the space as saved. */
export async function applyProposal(p: Proposal, space: Space, connectors: Connector[]): Promise<Space> {
  const known = new Set(connectors.map((c) => c.id));
  let saved = space;
  const next: Space = {
    ...space,
    defaultAgent: p.defaultAgent ?? space.defaultAgent,
    connectors: p.connectors ? p.connectors.filter((c) => known.has(c)) : space.connectors,
    memoryMode: p.memoryMode ?? space.memoryMode,
    jobs: [...space.jobs, ...(p.jobAdd ?? []).map((j) => ({ ...newJob(), ...j }))],
  };
  if (JSON.stringify(next) !== JSON.stringify(space)) saved = await spacesApi.update(next);
  if (p.instructions !== undefined) await spacesApi.saveDoc(space.id, "instructions", p.instructions.trim() + "\n");
  if (p.memoryAdd) {
    const current = await spacesApi.readDoc(space.id, "memory");
    const bullets = p.memoryAdd.map((m) => (m.startsWith("- ") ? m : `- ${m}`)).join("\n");
    await spacesApi.saveDoc(space.id, "memory", `${current.trimEnd()}\n${bullets}\n`);
  }
  return saved;
}
