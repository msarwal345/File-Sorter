import { useEffect, useState } from "react";
import { Icon } from "../../components/Icon";
import { Dialog } from "../../components/Dialog";
import { formatDateTime } from "../../components/format";
import { backend, errorText } from "../../services";
import type { Capabilities, OperationSummary, UndoReport } from "../../types/api";
import { UndoResult } from "./UndoResult";

export function History({ caps }: { caps: Capabilities }) {
  const [ops, setOps] = useState<OperationSummary[] | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<OperationSummary | null>(null);
  const [result, setResult] = useState<{ op: string; report: UndoReport } | null>(null);
  const [busy, setBusy] = useState(false);

  const [reload, setReload] = useState(0);

  useEffect(() => {
    let live = true;
    backend
      .listHistory()
      .then((o) => live && setOps(o))
      .catch((e) => live && setErr(errorText(e)));
    return () => {
      live = false;
    };
  }, [reload]);

  const undo = async (opId: string, withSuffix: boolean) => {
    setBusy(true);
    setErr(null);
    try {
      setResult({ op: opId, report: await backend.undoOperation(opId, withSuffix) });
      setReload((n) => n + 1);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  if (!caps.canUndo) {
    return (
      <section className="hero">
        <h1>History</h1>
        <p className="muted">History and undo are available in the desktop and mobile apps. In the browser, originals are never changed.</p>
      </section>
    );
  }

  return (
    <section>
      <h1>History</h1>
      <p className="muted">Every operation is logged on this device only. Undo puts files back where they were, without overwriting anything.</p>
      {err && <p className="banner error">{err}</p>}
      {result && <UndoResult report={result.report} busy={busy} onRetryWithSuffix={() => undo(result.op, true)} />}
      {ops === null ? (
        <p className="muted">Loading...</p>
      ) : ops.length === 0 ? (
        <p className="empty">No operations yet.</p>
      ) : (
        <ul className="history">
          {ops.map((o) => {
            const remaining = o.moved - o.restored;
            return (
              <li key={o.opId} className="card history-item">
                <div className="grow">
                  <strong>{formatDateTime(o.createdAt)}</strong>
                  <p className="muted path" title={o.sourceRoot}>{o.sourceRoot}</p>
                  <p className="small">
                    Moved {o.moved} · skipped {o.skipped} · failed {o.failed}
                    {o.cancelled && " · stopped early"}
                    {o.interrupted && " · recovered after interruption"}
                    {o.restored > 0 && ` · ${o.restored} restored`}
                  </p>
                </div>
                {o.undone || remaining <= 0 ? (
                  <span className="badge">{o.moved === 0 ? "Nothing to undo" : "Undone"}</span>
                ) : (
                  <button className="btn" disabled={busy || !o.finished} onClick={() => setConfirm(o)}>
                    <Icon name="undo" size={16} /> Undo
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <Dialog
        open={confirm !== null}
        title="Undo this operation?"
        onClose={() => setConfirm(null)}
        actions={
          <>
            <button className="btn" onClick={() => setConfirm(null)} autoFocus>Cancel</button>
            <button
              className="btn primary"
              onClick={() => {
                const op = confirm!;
                setConfirm(null);
                undo(op.opId, false);
              }}
            >
              Undo
            </button>
          </>
        }
      >
        <p>
          {confirm && confirm.moved - confirm.restored} file(s) will go back to their original folders. Files that
          were changed or moved since, or whose original name is now taken, are left where they are and listed.
        </p>
      </Dialog>
    </section>
  );
}
