import { useMemo, useState } from "react";
import { Icon } from "../../components/Icon";
import { Dialog } from "../../components/Dialog";
import { formatBytes, formatDate, plural } from "../../components/format";
import { validateFolderName } from "../../services/classify";
import type { Capabilities, CategoryConfig, ConflictPolicy, FolderInfo, Plan, PlanItem, PlanOptions } from "../../types/api";

type SortKey = "fileName" | "category" | "size" | "modified" | "relativeSource";
type Show = "all" | "selected" | "conflicts" | "unknown" | "notMoving";
const PAGE = 200;

export function Preview(props: {
  plan: Plan;
  caps: Capabilities;
  categories: CategoryConfig;
  options: PlanOptions;
  destination: FolderInfo | null;
  selected: Set<number>;
  planning: boolean;
  scanNotes: string[];
  onSelect: (s: Set<number>) => void;
  onOptions: (o: PlanOptions) => void;
  onCategories: (c: CategoryConfig) => void;
  onChooseDestination: () => void;
  onClearDestination: () => void;
  onRescan: () => void;
  onBack: () => void;
  onOrganize: (confirmReplace: boolean) => void;
}) {
  const { plan, caps, categories, options, selected, onSelect } = props;
  const [query, setQuery] = useState("");
  const [catFilter, setCatFilter] = useState<string>("");
  const [show, setShow] = useState<Show>("all");
  const [sort, setSort] = useState<{ key: SortKey; asc: boolean }>({ key: "category", asc: true });
  const [limit, setLimit] = useState(PAGE);
  const [confirming, setConfirming] = useState(false);
  const [replaceAck, setReplaceAck] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [editValue, setEditValue] = useState("");
  const [editError, setEditError] = useState<string | null>(null);

  const iconFor = (cat: string) => categories.categories.find((c) => c.name === cat)?.icon || "other";
  const movable = useMemo(() => plan.items.filter((i) => i.willMove), [plan]);
  const selectedItems = useMemo(() => plan.items.filter((i) => selected.has(i.id)), [plan, selected]);
  const selectedBytes = selectedItems.reduce((s, i) => s + i.size, 0);
  const selectedConflicts = selectedItems.filter((i) => i.conflict).length;

  const rows = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = plan.items.filter((i) => {
      if (catFilter && i.category !== catFilter) return false;
      if (show === "selected" && !selected.has(i.id)) return false;
      if (show === "conflicts" && !i.conflict) return false;
      if (show === "unknown" && i.category !== categories.otherCategory) return false;
      if (show === "notMoving" && i.willMove) return false;
      return !q || i.fileName.toLowerCase().includes(q) || i.relativeSource.toLowerCase().includes(q);
    });
    const dir = sort.asc ? 1 : -1;
    return list.sort((a, b) => {
      const x = a[sort.key] ?? 0;
      const y = b[sort.key] ?? 0;
      return (typeof x === "string" ? x.localeCompare(String(y)) : Number(x) - Number(y)) * dir;
    });
  }, [plan, query, catFilter, show, sort, selected, categories.otherCategory]);

  const toggle = (ids: number[], on: boolean) => {
    const next = new Set(selected);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    onSelect(next);
  };
  const movableIn = (items: PlanItem[]) => items.filter((i) => i.willMove).map((i) => i.id);
  const categoryState = (name: string) => {
    const ids = movableIn(plan.items.filter((i) => i.category === name));
    const n = ids.filter((id) => selected.has(id)).length;
    return { ids, all: n === ids.length && n > 0, some: n > 0 && n < ids.length };
  };

  const commitRename = (oldName: string) => {
    const name = editValue.trim();
    if (name === oldName) return setEditing(null);
    const err = validateFolderName(name);
    const taken = [categories.otherCategory, ...categories.categories.map((c) => c.name)].some(
      (n) => n.toLowerCase() === name.toLowerCase() && n !== oldName,
    );
    if (err || taken) {
      setEditError(err ?? "Another category already uses this name");
      return;
    }
    const next: CategoryConfig = {
      otherCategory: categories.otherCategory === oldName ? name : categories.otherCategory,
      categories: categories.categories.map((c) => (c.name === oldName ? { ...c, name } : c)),
    };
    setEditing(null);
    setEditError(null);
    props.onCategories(next);
  };

  const header = (key: SortKey, label: string) => (
    <th scope="col" aria-sort={sort.key === key ? (sort.asc ? "ascending" : "descending") : "none"}>
      <button className="th-btn" onClick={() => setSort({ key, asc: sort.key === key ? !sort.asc : true })}>
        {label} {sort.key === key ? (sort.asc ? "↑" : "↓") : ""}
      </button>
    </th>
  );

  const verb = caps.canMove ? "Move" : "Copy";
  const policyText: Record<ConflictPolicy, string> = {
    keepBoth: "Keep both (add a number to the new file)",
    skip: "Skip the file",
    replace: "Replace the existing file",
  };

  return (
    <section className="preview" aria-busy={props.planning}>
      <div className="page-head">
        <button className="btn ghost" onClick={props.onBack}>Back</button>
        <div className="grow">
          <h1>Preview</h1>
          <p className="muted path" title={plan.sourceRoot}>{plan.sourceRoot}</p>
        </div>
        <button className="btn ghost" onClick={props.onRescan}>Rescan</button>
      </div>

      <div className="stats" role="list">
        <Stat label="Files found" value={plan.totalFiles.toLocaleString()} />
        <Stat label="Total size" value={formatBytes(plan.totalBytes)} />
        <Stat label="Will move" value={movable.length.toLocaleString()} />
        <Stat label="Unknown type" value={plan.unknownCount.toLocaleString()} tone={plan.unknownCount ? "warn" : undefined} />
        <Stat label="Name conflicts" value={plan.conflictCount.toLocaleString()} tone={plan.conflictCount ? "warn" : undefined} />
        <Stat label="Already sorted" value={plan.alreadyInPlace.toLocaleString()} />
      </div>

      {props.scanNotes.length > 0 && (
        <details className="banner warn">
          <summary>{plural(props.scanNotes.length, "item")} could not be read and will be left alone</summary>
          <ul className="small">{props.scanNotes.map((n, i) => <li key={i}>{n}</li>)}</ul>
        </details>
      )}

      <div className="options card">
        <div className="option">
          <span className="option-label">Put folders in</span>
          <div className="option-value">
            {props.destination ? (
              <>
                <span className="path" title={props.destination.path}>{props.destination.path}</span>
                <button className="link" onClick={props.onClearDestination}>Use the scanned folder</button>
              </>
            ) : (
              <>
                <span>The scanned folder</span>
                {caps.canChooseDestination && <button className="link" onClick={props.onChooseDestination}>Choose another folder</button>}
              </>
            )}
          </div>
        </div>
        <label className="option">
          <span className="option-label">If a name is taken</span>
          <select
            value={options.conflictPolicy}
            onChange={(e) => props.onOptions({ ...options, conflictPolicy: e.target.value as ConflictPolicy })}
          >
            <option value="keepBoth">{policyText.keepBoth}</option>
            <option value="skip">{policyText.skip}</option>
            {caps.canMove && <option value="replace">{policyText.replace}</option>}
          </select>
        </label>
        <label className="option check">
          <input type="checkbox" checked={options.byDate} onChange={(e) => props.onOptions({ ...options, byDate: e.target.checked })} />
          <span>Sub-folders by year and month (Images/2026/12)</span>
        </label>
        <label className="option check">
          <input type="checkbox" checked={options.bySize} onChange={(e) => props.onOptions({ ...options, bySize: e.target.checked })} />
          <span>Sub-folders by file size</span>
        </label>
      </div>

      <h2 className="section-title">Categories</h2>
      <p className="muted small">Click a name to rename its folder for this run. Untick a category to leave its files where they are.</p>
      <div className="cards">
        {plan.categories.map((c) => {
          const st = categoryState(c.name);
          return (
            <div key={c.name} className={`cat-card ${catFilter === c.name ? "focused" : ""}`}>
              <div className="cat-top">
                <span className={`cat-icon ic-${iconFor(c.name)}`}><Icon name={iconFor(c.name)} /></span>
                <input
                  type="checkbox"
                  aria-label={`Include ${c.name}`}
                  checked={st.all}
                  ref={(el) => {
                    if (el) el.indeterminate = st.some;
                  }}
                  disabled={st.ids.length === 0}
                  onChange={(e) => toggle(st.ids, e.target.checked)}
                />
              </div>
              {editing === c.name ? (
                <div>
                  <input
                    className="cat-rename"
                    value={editValue}
                    autoFocus
                    aria-label={`New folder name for ${c.name}`}
                    aria-invalid={!!editError}
                    onChange={(e) => {
                      setEditValue(e.target.value);
                      setEditError(null);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") commitRename(c.name);
                      if (e.key === "Escape") setEditing(null);
                    }}
                    onBlur={() => commitRename(c.name)}
                  />
                  {editError && <p className="field-error">{editError}</p>}
                </div>
              ) : (
                <button
                  className="cat-name"
                  onClick={() => {
                    setEditing(c.name);
                    setEditValue(c.name);
                    setEditError(null);
                  }}
                  title="Rename this folder"
                >
                  {c.name}
                </button>
              )}
              <button className="cat-meta link" onClick={() => setCatFilter(catFilter === c.name ? "" : c.name)}>
                {plural(c.count, "file")} · {formatBytes(c.bytes)}
              </button>
            </div>
          );
        })}
      </div>

      <h2 className="section-title">Files</h2>
      <div className="toolbar">
        <label className="search">
          <Icon name="search" size={16} />
          <input type="search" placeholder="Search file names" value={query} onChange={(e) => { setQuery(e.target.value); setLimit(PAGE); }} aria-label="Search file names" />
        </label>
        <select value={catFilter} onChange={(e) => setCatFilter(e.target.value)} aria-label="Filter by category">
          <option value="">All categories</option>
          {plan.categories.map((c) => <option key={c.name} value={c.name}>{c.name}</option>)}
        </select>
        <select value={show} onChange={(e) => setShow(e.target.value as Show)} aria-label="Show">
          <option value="all">All files</option>
          <option value="selected">Selected</option>
          <option value="conflicts">Name conflicts</option>
          <option value="unknown">Unknown types</option>
          <option value="notMoving">Not moving</option>
        </select>
        <button className="btn small" onClick={() => toggle(movableIn(rows), true)}>Select shown</button>
        <button className="btn small" onClick={() => toggle(rows.map((r) => r.id), false)}>Clear shown</button>
      </div>

      <div className="table-wrap">
        <table className="files">
          <thead>
            <tr>
              <th scope="col" className="col-check"><span className="sr-only">Include</span></th>
              {header("fileName", "Name")}
              {header("category", "Category")}
              {header("size", "Size")}
              {header("modified", "Modified")}
              {header("relativeSource", "Current location")}
              <th scope="col">Will go to</th>
            </tr>
          </thead>
          <tbody>
            {rows.slice(0, limit).map((i) => (
              <tr key={i.id} className={!i.willMove ? "dim" : selected.has(i.id) ? "" : "unselected"}>
                <td className="col-check">
                  <input
                    type="checkbox"
                    aria-label={`Include ${i.fileName}`}
                    checked={selected.has(i.id)}
                    disabled={!i.willMove}
                    onChange={(e) => toggle([i.id], e.target.checked)}
                  />
                </td>
                <td className="name" title={i.fileName}>{i.fileName}</td>
                <td><span className="tag"><Icon name={iconFor(i.category)} size={14} /> {i.category}</span></td>
                <td className="num">{formatBytes(i.size)}</td>
                <td className="nowrap">{formatDate(i.modified)}</td>
                <td className="path" title={i.relativeSource}>{i.relativeSource}</td>
                <td className="path" title={i.relativeDestination}>
                  {i.willMove ? i.relativeDestination : <span className="muted">{i.note}</span>}
                  {i.willMove && i.conflict && <span className="badge warn" title={i.note ?? ""}>renamed</span>}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {rows.length === 0 && <p className="empty">No files match these filters.</p>}
        {rows.length > limit && (
          <button className="btn block" onClick={() => setLimit(limit + PAGE)}>
            Show more ({(rows.length - limit).toLocaleString()} remaining)
          </button>
        )}
      </div>

      <div className="footer-bar">
        <div>
          <strong>{plural(selected.size, "file")}</strong> selected · {formatBytes(selectedBytes)}
          {props.planning && <span className="muted"> · updating preview...</span>}
        </div>
        <button
          className="btn primary"
          disabled={selected.size === 0 || props.planning || !caps.canWrite}
          onClick={() => {
            setReplaceAck(false);
            setConfirming(true);
          }}
        >
          {caps.canWrite ? `Organize ${plural(selected.size, "file")}` : "Preview only in this browser"}
        </button>
      </div>

      <Dialog
        open={confirming}
        title={`${verb} ${plural(selected.size, "file")}?`}
        onClose={() => setConfirming(false)}
        actions={
          <>
            <button className="btn" onClick={() => setConfirming(false)} autoFocus>Cancel</button>
            <button
              className={`btn ${options.conflictPolicy === "replace" ? "danger" : "primary"}`}
              disabled={options.conflictPolicy === "replace" && selectedConflicts > 0 && !replaceAck}
              onClick={() => {
                setConfirming(false);
                props.onOrganize(options.conflictPolicy === "replace" && (replaceAck || selectedConflicts === 0));
              }}
            >
              {verb} files
            </button>
          </>
        }
      >
        <ul className="confirm-list">
          <li>{plural(selected.size, "file")} ({formatBytes(selectedBytes)}) into {plural(new Set(selectedItems.map((i) => i.category)).size, "category folder")}</li>
          <li>Destination: <span className="path">{plan.destinationRoot}</span></li>
          <li>Name conflicts: {selectedConflicts} · {policyText[options.conflictPolicy]}</li>
          {caps.canUndo && <li>You can undo this from History afterwards.</li>}
          {!caps.canMove && <li>Originals stay where they are (browsers can only copy).</li>}
        </ul>
        {options.conflictPolicy === "replace" && selectedConflicts > 0 && (
          <label className="option check danger-box">
            <input type="checkbox" checked={replaceAck} onChange={(e) => setReplaceAck(e.target.checked)} />
            <span>
              I understand {plural(selectedConflicts, "existing file")} will be replaced. They are set aside in a hidden
              ".filesorter-replaced" folder and restored by Undo, not deleted.
            </span>
          </label>
        )}
      </Dialog>
    </section>
  );
}

function Stat({ label, value, tone }: { label: string; value: string; tone?: "warn" }) {
  return (
    <div className={`stat ${tone ?? ""}`} role="listitem">
      <span className="stat-value">{value}</span>
      <span className="stat-label">{label}</span>
    </div>
  );
}
