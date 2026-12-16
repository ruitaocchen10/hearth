import { useEffect, useState } from "react";
import { jobsApi, spacesApi, type AgentId, type Job, type JobStatus, type Schedule, type Space } from "../api";
import { AGENT_NAMES, type Conversation } from "../conversations";
import { CATCH_UP, DAYS, HOUR_STEPS, newJob, scheduleLabel, whenLabel } from "../jobs";
import { Icon } from "./Icon";

type Props = {
  space: Space;
  /** Every conversation, so the list refreshes as job runs stream in. */
  conversations: Conversation[];
  onChange: (space: Space) => void;
  onOpenTask: (id: string) => void;
};

const AGENTS: (AgentId | "auto")[] = ["auto", "claude", "codex", "gemini", "muse", "local"];

/** A space's scheduled jobs: what runs when, and how the last run went. */
export function Jobs({ space, conversations, onChange, onOpenTask }: Props) {
  const [statuses, setStatuses] = useState<JobStatus[]>([]);
  const [editing, setEditing] = useState<Job | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);

  // A job run changes its conversation as it streams; re-read the status then.
  const jobRuns = conversations.filter((c) => c.spaceId === space.id && c.job).map((c) => c.turns[0]?.runs[0]?.status).join();
  useEffect(() => {
    jobsApi.status(space.id).then(setStatuses).catch(() => {});
  }, [space.id, space.jobs, jobRuns]);
  // Refresh "next run" times as the clock moves on.
  useEffect(() => {
    const t = window.setInterval(() => jobsApi.status(space.id).then(setStatuses).catch(() => {}), 60_000);
    return () => window.clearInterval(t);
  }, [space.id]);

  const save = async (jobs: Job[]) => {
    try {
      const saved = await spacesApi.update({ ...space, jobs });
      setError(null);
      onChange(saved);
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    }
  };

  const saveEdit = async (job: Job) => {
    const exists = space.jobs.some((j) => j.id === job.id);
    const jobs = exists ? space.jobs.map((j) => (j.id === job.id ? job : j)) : [...space.jobs, job];
    if (await save(jobs)) setEditing(null);
  };

  const runNow = async (job: Job) => {
    setError(null);
    try {
      const id = await jobsApi.runNow(space.id, job.id);
      onOpenTask(id);
    } catch (e) {
      setError(String(e));
    }
  };

  const statusOf = (id: string) => statuses.find((s) => s.id === id);

  return (
    <section className="jobs">
      <h2 className="section-title section-title--row">
        Scheduled jobs
        {!editing && (
          <button className="btn btn--small section__action" onClick={() => setEditing(newJob())}>
            <Icon name="plus" size={14} />
            New job
          </button>
        )}
      </h2>
      {error && <div className="alert" role="alert">{error}</div>}

      {space.jobs.length === 0 && !editing && (
        <p className="muted">
          Prompts that run here on a schedule, like “every weekday at 8am, draft three posts from this week's notes”.
          They run on this Mac while Hearth is open, even with its window closed.
        </p>
      )}

      {space.jobs.length > 0 && (
        <ul className="list">
          {space.jobs.map((job) => {
            const st = statusOf(job.id);
            if (editing?.id === job.id) return null;
            return (
              <li key={job.id} className="job">
                <div className="job__main">
                  <span className="job__name">
                    {st?.status === "running" && <span className="dot dot--busy" aria-label="Running" />}
                    {job.name}
                    {!job.enabled && <span className="tag tag--gray">Paused</span>}
                  </span>
                  <span className="muted small">
                    {scheduleLabel(job.schedule)}
                    {job.enabled && st?.nextAt ? ` · next ${whenLabel(st.nextAt)}` : ""}
                  </span>
                  <LastRun status={st} onOpen={onOpenTask} />
                </div>
                <div className="job__actions">
                  <button className="btn btn--small" onClick={() => runNow(job)} disabled={st?.status === "running"}>Run now</button>
                  <button className="btn btn--small btn--ghost-quiet" onClick={() => setEditing(job)}>Edit</button>
                  {confirmDelete === job.id ? (
                    <>
                      <button className="btn btn--small btn--danger" onClick={() => save(space.jobs.filter((j) => j.id !== job.id)).then(() => setConfirmDelete(null))}>Delete</button>
                      <button className="btn btn--small" onClick={() => setConfirmDelete(null)}>Keep</button>
                    </>
                  ) : (
                    <button className="btn btn--small btn--ghost-quiet" onClick={() => setConfirmDelete(job.id)} aria-label={`Delete ${job.name}`}>
                      <Icon name="trash" size={14} />
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {editing && (
        <JobEditor
          job={editing}
          spaceAgent={space.defaultAgent}
          isNew={!space.jobs.some((j) => j.id === editing.id)}
          onSave={saveEdit}
          onCancel={() => setEditing(null)}
        />
      )}
    </section>
  );
}

function LastRun({ status, onOpen }: { status: JobStatus | undefined; onOpen: (id: string) => void }) {
  if (!status?.status || status.status === "running") return null;
  const when = status.lastRunAt ? whenLabel(status.lastRunAt) : null;
  const label =
    status.status === "done" ? `Last run ${when}`
    : status.status === "failed" ? `Last run failed ${when ?? ""}`
    : "Last time was skipped";
  const cls = status.status === "failed" ? "job__last job__last--bad" : "job__last";
  return (
    <span className={`small ${cls}`} title={status.message ?? undefined}>
      {status.conversationId && status.status !== "skipped" ? (
        <button className="link" onClick={() => onOpen(status.conversationId!)}>{label}</button>
      ) : (
        label
      )}
      {status.message && status.status !== "done" ? `: ${status.message}` : ""}
    </span>
  );
}

function JobEditor({ job, spaceAgent, isNew, onSave, onCancel }: {
  job: Job;
  spaceAgent: Space["defaultAgent"];
  isNew: boolean;
  onSave: (job: Job) => Promise<void>;
  onCancel: () => void;
}) {
  const [draft, setDraft] = useState(job);
  const [busy, setBusy] = useState(false);
  const set = (patch: Partial<Job>) => setDraft((d) => ({ ...d, ...patch }));
  const s = draft.schedule;
  const time = s.every === "hours" ? "08:00" : s.time;

  const setKind = (every: Schedule["every"]) =>
    set({
      schedule:
        every === "hours" ? { every, hours: 3 }
        : every === "week" ? { every, day: 0, time }
        : { every, time },
    });

  const spaceDefault = `Space default (${spaceAgent && spaceAgent !== "auto" ? AGENT_NAMES[spaceAgent] : "Auto"})`;
  const ready = draft.name.trim() && draft.prompt.trim();

  return (
    <form
      className="job-editor"
      onSubmit={(e) => {
        e.preventDefault();
        if (!ready) return;
        setBusy(true);
        onSave({ ...draft, name: draft.name.trim(), prompt: draft.prompt.trim() }).finally(() => setBusy(false));
      }}
    >
      <label className="field">
        <span>Name</span>
        <input value={draft.name} onChange={(e) => set({ name: e.target.value })} placeholder="Morning drafts" autoFocus />
      </label>
      <label className="field">
        <span>What should it do each time?</span>
        <textarea
          rows={3}
          value={draft.prompt}
          onChange={(e) => set({ prompt: e.target.value })}
          placeholder="Draft three posts from the notes added this week, and save them in drafts/."
        />
      </label>
      <div className="field-row">
        <label className="field">
          <span>Repeat</span>
          <select className="select" value={s.every} onChange={(e) => setKind(e.target.value as Schedule["every"])}>
            <option value="day">Every day</option>
            <option value="weekdays">Weekdays</option>
            <option value="week">Every week</option>
            <option value="hours">Every few hours</option>
          </select>
        </label>
        {s.every === "week" && (
          <label className="field">
            <span>On</span>
            <select className="select" value={s.day} onChange={(e) => set({ schedule: { ...s, day: Number(e.target.value) } })}>
              {DAYS.map((d, i) => <option key={d} value={i}>{d}</option>)}
            </select>
          </label>
        )}
        {s.every === "hours" ? (
          <label className="field">
            <span>Every</span>
            <select className="select" value={s.hours} onChange={(e) => set({ schedule: { every: "hours", hours: Number(e.target.value) } })}>
              {HOUR_STEPS.map((h) => <option key={h} value={h}>{h === 1 ? "hour" : `${h} hours`}</option>)}
            </select>
          </label>
        ) : (
          <label className="field">
            <span>At</span>
            <input type="time" value={s.time} onChange={(e) => e.target.value && set({ schedule: { ...s, time: e.target.value } })} />
          </label>
        )}
      </div>
      <div className="field-row">
        <label className="field">
          <span>Agent</span>
          <select className="select" value={draft.agent ?? ""} onChange={(e) => set({ agent: (e.target.value || null) as Job["agent"], model: null })}>
            <option value="">{spaceDefault}</option>
            {AGENTS.map((a) => <option key={a} value={a}>{a === "auto" ? "Auto" : AGENT_NAMES[a]}</option>)}
          </select>
        </label>
        <label className="field">
          <span>If Hearth was closed when it was due</span>
          <select className="select" value={draft.catchUpHours ?? "always"} onChange={(e) => set({ catchUpHours: e.target.value === "always" ? null : Number(e.target.value) })}>
            {CATCH_UP.map((c) => <option key={c.label} value={c.value ?? "always"}>{c.label}</option>)}
          </select>
        </label>
      </div>
      <label className="toggle">
        <input type="checkbox" checked={draft.allowEdits} onChange={(e) => set({ allowEdits: e.target.checked })} />
        Can edit files in this space (needed to save its work)
      </label>
      {!isNew && (
        <label className="toggle">
          <input type="checkbox" checked={draft.enabled} onChange={(e) => set({ enabled: e.target.checked })} />
          On (untick to pause it)
        </label>
      )}
      <div className="proposal__actions">
        <button className="btn btn--primary btn--small" type="submit" disabled={!ready || busy}>{isNew ? "Add job" : "Save"}</button>
        <button className="btn btn--small" type="button" onClick={onCancel}>Cancel</button>
      </div>
    </form>
  );
}
