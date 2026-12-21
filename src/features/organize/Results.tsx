import { useState } from "react";
import { Icon } from "../../components/Icon";
import { backend, errorText } from "../../services";
import type { Capabilities, OperationReport, UndoReport } from "../../types/api";
import { UndoResult } from "../history/UndoResult";

export function Results({ report, caps, onDone, onHistory }: { report: OperationReport; caps: Capabilities; onDone: () => void; onHistory: () => void }) {
  const [undo, setUndo] = useState<UndoReport | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const problems = report.items.filter((i) => i.status === "failed" || i.status === "notRun");
  const notes = report.items.filter((i) => i.status === "moved" && i.message);

  const doUndo = async (withSuffix: boolean) => {
    setBusy(true);
    setErr(null);
    try {
      setUndo(await backend.undoOperation(report.opId, withSuffix));
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="results">
      <div className={`result-head ${report.failed ? "warn" : "ok"}`}>
        <Icon name={report.failed ? "alert" : "check"} size={32} />
        <div>
          <h1>{report.cancelled ? "Stopped" : report.failed ? "Finished with some problems" : "All done"}</h1>
          <p className="muted">
            {caps.canMove ? "Moved" : "Copied"} {report.moved} · skipped {report.skipped} · failed {report.failed}
            {report.notRun ? ` · not started ${report.notRun}` : ""}
          </p>
        </div>
      </div>

      {report.copiedAcrossVolumes > 0 && (
        <p className="muted small">{report.copiedAcrossVolumes} file(s) were on another disk, so they were copied, verified, and only then removed from the original location.</p>
      )}
      {report.metadataNotPreserved > 0 && caps.canMove && (
        <p className="banner warn small">{report.metadataNotPreserved} file(s) were moved but their timestamps or permissions could not be fully kept on this disk.</p>
      )}

      {problems.length > 0 && (
        <div className="card">
          <h2 className="section-title">Not moved</h2>
          <ul className="report-list">
            {problems.map((p) => (
              <li key={p.id}><strong>{p.fileName}</strong><span className="muted">{p.message}</span></li>
            ))}
          </ul>
        </div>
      )}
      {notes.length > 0 && !caps.canMove && <p className="muted small">{notes[0].message}</p>}

      {err && <p className="banner error">{err}</p>}
      {undo && <UndoResult report={undo} onRetryWithSuffix={() => doUndo(true)} busy={busy} />}

      <div className="row-actions">
        <button className="btn primary" onClick={onDone}>Organize another folder</button>
        {caps.canUndo && report.moved > 0 && !undo && (
          <button className="btn" disabled={busy} onClick={() => doUndo(false)}>
            <Icon name="undo" size={16} /> {busy ? "Undoing..." : "Undo this operation"}
          </button>
        )}
        {caps.canUndo && <button className="btn ghost" onClick={onHistory}>View history</button>}
      </div>
    </section>
  );
}
