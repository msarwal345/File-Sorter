import type { UndoReport } from "../../types/api";

export function UndoResult({ report, onRetryWithSuffix, busy }: { report: UndoReport; onRetryWithSuffix: () => void; busy: boolean }) {
  const failed = report.items.filter((i) => i.error);
  return (
    <div className={`banner ${report.failed ? "warn" : "ok"}`} role="status">
      <div>
        <strong>
          Restored {report.restored} file(s){report.failed ? `, ${report.failed} could not be restored safely` : ""}.
        </strong>
        {failed.length > 0 && (
          <ul className="small">
            {failed.slice(0, 20).map((f, i) => (
              <li key={i}>{f.fileName}: {f.error}</li>
            ))}
          </ul>
        )}
        {report.blockedByExisting > 0 && (
          <>
            <p className="small">
              {report.blockedByExisting} file(s) could not go back because another file now has the same name in the
              original folder. Nothing was overwritten.
            </p>
            <button className="btn small" disabled={busy} onClick={onRetryWithSuffix}>
              Restore them with a new name, e.g. "report (1).pdf"
            </button>
          </>
        )}
      </div>
    </div>
  );
}
