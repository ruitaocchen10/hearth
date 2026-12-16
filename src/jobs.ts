import type { Job, Schedule } from "./api";

export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
export const HOUR_STEPS = [1, 2, 3, 4, 6, 8, 12];

/** "08:00" → "8:00 AM", in the Mac's own format. */
export function timeLabel(t: string) {
  const [h, m] = t.split(":").map(Number);
  if (Number.isNaN(h) || Number.isNaN(m)) return t;
  const d = new Date();
  d.setHours(h, m, 0, 0);
  return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

export function scheduleLabel(s: Schedule) {
  switch (s.every) {
    case "day":
      return `Every day at ${timeLabel(s.time)}`;
    case "weekdays":
      return `Weekdays at ${timeLabel(s.time)}`;
    case "week":
      return `${DAYS[s.day] ?? "Monday"}s at ${timeLabel(s.time)}`;
    case "hours":
      return s.hours === 1 ? "Every hour" : `Every ${s.hours} hours`;
  }
}

/** "Today 8:00 AM", "Tomorrow 8:00 AM", or "Mon 8:00 AM". */
export function whenLabel(ms: number) {
  const d = new Date(ms);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const day = new Date(d);
  day.setHours(0, 0, 0, 0);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const diff = Math.round((day.getTime() - today.getTime()) / 86_400_000);
  if (diff === 0) return `today ${time}`;
  if (diff === 1) return `tomorrow ${time}`;
  if (diff === -1) return `yesterday ${time}`;
  return `${d.toLocaleDateString([], { weekday: "short", month: diff < -6 || diff > 6 ? "short" : undefined, day: diff < -6 || diff > 6 ? "numeric" : undefined })} ${time}`;
}

export const CATCH_UP: { value: number | null; label: string }[] = [
  { value: 1, label: "Run it if Hearth opens within an hour" },
  { value: 12, label: "Run it if Hearth opens within 12 hours" },
  { value: 24, label: "Run it if Hearth opens within a day" },
  { value: null, label: "Always run it when Hearth opens" },
  { value: 0, label: "Skip it" },
];

export function newJob(): Job {
  return {
    id: crypto.randomUUID(),
    name: "",
    prompt: "",
    schedule: { every: "weekdays", time: "08:00" },
    agent: null,
    model: null,
    allowEdits: false,
    enabled: true,
    catchUpHours: 12,
    createdAt: Date.now(),
  };
}

/** A schedule from an agent's proposal, if it has the right shape. */
export function cleanSchedule(raw: unknown): Schedule | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const time = typeof r.time === "string" && /^([01]\d|2[0-3]):[0-5]\d$/.test(r.time) ? r.time : null;
  switch (r.every) {
    case "day":
    case "weekdays":
      return time ? { every: r.every, time } : null;
    case "week":
      return time && typeof r.day === "number" && Number.isInteger(r.day) && r.day >= 0 && r.day <= 6 ? { every: "week", day: r.day, time } : null;
    case "hours":
      return typeof r.hours === "number" && Number.isInteger(r.hours) && r.hours >= 1 && r.hours <= 24 ? { every: "hours", hours: r.hours } : null;
    default:
      return null;
  }
}
