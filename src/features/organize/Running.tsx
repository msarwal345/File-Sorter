import { Icon } from "../../components/Icon";
import { ProgressBar } from "../../components/ProgressBar";
import type { RunState } from "../../App";
import type { Capabilities } from "../../types/api";

const STATUS_ICON = { moved: "check", skipped: "sort", failed: "alert", notRun: "x" } as const;

export function Running({ run, caps, onCancel }: { run: RunState; caps: Capabilities; onCancel: () => void }) {
  return (
    <section className="running card" aria-live="polite">
      <h1>{caps.canMove ? "Organizing files" : "Copying files"}</h1>
      <ProgressBar value={run.done} max={run.total} label="Progress" />
      <p className="muted">
        {run.done.toLocaleString()} of {run.total.toLocaleString()} · {run.moved} done · {run.skipped} skipped · {run.failed} failed
      </p>
      <ul className="live-list">
        {run.recent.map((r) => (
          <li key={r.id} className={`st-${r.status}`}>
            <Icon name={STATUS_ICON[r.status]} size={16} />
            <span className="name">{r.fileName}</span>
            <span className="muted path">{r.destination ?? r.message}</span>
          </li>
        ))}
      </ul>
      <button className="btn" onClick={onCancel}>Stop after the current file</button>
      <p className="muted small">Stopping is safe: finished files stay organized and can be undone; the rest are left untouched.</p>
    </section>
  );
}
