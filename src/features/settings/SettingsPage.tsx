import { useMemo, useState } from "react";
import { Icon } from "../../components/Icon";
import { backend, errorText } from "../../services";
import { Classifier, normalizeExtension, validateConfig } from "../../services/classify";
import type { ConflictPolicy, Settings } from "../../types/api";

const splitList = (s: string) => s.split(/[,\n]/).map((x) => x.trim()).filter(Boolean);

export function SettingsPage({ settings, onSaved }: { settings: Settings; onSaved: (s: Settings, warnings: string[]) => void }) {
  const [draft, setDraft] = useState<Settings>(() => structuredClone(settings));
  // Extensions are edited as free text and parsed on save.
  const [extText, setExtText] = useState<string[]>(() => settings.categories.categories.map((c) => c.extensions.join(", ")));
  const [err, setErr] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const caps = backend.capabilities();

  const parsed = useMemo<Settings>(() => {
    const cats = draft.categories.categories.map((c, i) => ({
      ...c,
      extensions: splitList(extText[i] ?? "").map((e) => normalizeExtension(e) ?? e),
    }));
    return { ...draft, categories: { ...draft.categories, categories: cats } };
  }, [draft, extText]);
  const problems = validateConfig(parsed.categories);
  const duplicates = problems.length ? [] : new Classifier(parsed.categories).duplicates;

  const setCat = (i: number, name: string) =>
    setDraft((d) => ({
      ...d,
      categories: { ...d.categories, categories: d.categories.categories.map((c, j) => (j === i ? { ...c, name } : c)) },
    }));
  const removeCat = (i: number) => {
    setDraft((d) => ({ ...d, categories: { ...d.categories, categories: d.categories.categories.filter((_, j) => j !== i) } }));
    setExtText((t) => t.filter((_, j) => j !== i));
  };
  const addCat = () => {
    setDraft((d) => ({
      ...d,
      categories: { ...d.categories, categories: [...d.categories.categories, { name: "New category", icon: "folder", extensions: [] }] },
    }));
    setExtText((t) => [...t, ""]);
  };
  const scan = draft.scan;
  const org = draft.organize;

  const save = async () => {
    setSaving(true);
    setErr(null);
    try {
      const warnings = await backend.saveSettings(parsed);
      onSaved(parsed, warnings);
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setSaving(false);
    }
  };
  const reset = async () => {
    const d = await backend.defaultSettings();
    setDraft(structuredClone(d));
    setExtText(d.categories.categories.map((c) => c.extensions.join(", ")));
  };

  return (
    <section className="settings">
      <h1>Settings</h1>
      <p className="muted">Saved on this device only. Nothing is uploaded.</p>

      <div className="card">
        <h2 className="section-title">Categories and extensions</h2>
        <p className="muted small">
          Each extension belongs to one folder. If you list it twice, the category higher up wins. Matching ignores
          upper/lower case. Unrecognized files go to the "{draft.categories.otherCategory}" folder.
        </p>
        <div className="cat-editor">
          {draft.categories.categories.map((c, i) => (
            <div className="cat-row" key={i}>
              <span className={`cat-icon ic-${c.icon || "other"}`}><Icon name={c.icon || "other"} size={18} /></span>
              <input aria-label="Folder name" value={c.name} onChange={(e) => setCat(i, e.target.value)} />
              <textarea
                aria-label={`Extensions for ${c.name}`}
                rows={1}
                value={extText[i] ?? ""}
                onChange={(e) => setExtText((t) => t.map((x, j) => (j === i ? e.target.value : x)))}
                placeholder="pdf, docx, txt"
              />
              <button className="icon-btn" aria-label={`Remove ${c.name}`} onClick={() => removeCat(i)}><Icon name="trash" size={16} /></button>
            </div>
          ))}
          <div className="cat-row">
            <span className="cat-icon ic-other"><Icon name="other" size={18} /></span>
            <input
              aria-label="Folder for unrecognized files"
              value={draft.categories.otherCategory}
              onChange={(e) => setDraft((d) => ({ ...d, categories: { ...d.categories, otherCategory: e.target.value } }))}
            />
            <span className="muted small">Everything else</span>
            <span />
          </div>
        </div>
        <button className="btn small" onClick={addCat}><Icon name="plus" size={16} /> Add category</button>
        {problems.length > 0 && <ul className="field-error">{problems.map((p, i) => <li key={i}>{p}</li>)}</ul>}
        {duplicates.length > 0 && <ul className="muted small">{duplicates.map((p, i) => <li key={i}>{p}</li>)}</ul>}
      </div>

      <div className="card">
        <h2 className="section-title">Scanning</h2>
        <label className="option check">
          <input type="checkbox" checked={scan.recursive} onChange={(e) => setDraft({ ...draft, scan: { ...scan, recursive: e.target.checked } })} />
          <span>Include sub-folders</span>
        </label>
        <label className="option check">
          <input type="checkbox" checked={scan.includeHidden} onChange={(e) => setDraft({ ...draft, scan: { ...scan, includeHidden: e.target.checked } })} />
          <span>Include hidden files (names starting with a dot)</span>
        </label>
        {caps.kind === "native" && (
          <label className="option check">
            <input type="checkbox" checked={scan.followSymlinks} onChange={(e) => setDraft({ ...draft, scan: { ...scan, followSymlinks: e.target.checked } })} />
            <span>Follow symbolic links into other folders (advanced; loops are detected and skipped)</span>
          </label>
        )}
        <details>
          <summary>Advanced: skipped files and folders</summary>
          <label className="field">
            <span>Exact names to skip</span>
            <textarea rows={3} value={scan.excludedNames.join(", ")} onChange={(e) => setDraft({ ...draft, scan: { ...scan, excludedNames: splitList(e.target.value) } })} />
          </label>
          <label className="field">
            <span>Names ending with</span>
            <input value={scan.excludedSuffixes.join(", ")} onChange={(e) => setDraft({ ...draft, scan: { ...scan, excludedSuffixes: splitList(e.target.value) } })} />
          </label>
          <label className="field">
            <span>Names starting with</span>
            <input value={scan.excludedPrefixes.join(", ")} onChange={(e) => setDraft({ ...draft, scan: { ...scan, excludedPrefixes: splitList(e.target.value) } })} />
          </label>
        </details>
      </div>

      <div className="card">
        <h2 className="section-title">Organizing defaults</h2>
        <label className="option">
          <span className="option-label">If a name is taken</span>
          <select value={org.conflictPolicy} onChange={(e) => setDraft({ ...draft, organize: { ...org, conflictPolicy: e.target.value as ConflictPolicy } })}>
            <option value="keepBoth">Keep both (add a number)</option>
            <option value="skip">Skip the file</option>
            {caps.canMove && <option value="replace">Replace (asks again every time)</option>}
          </select>
        </label>
        <label className="option check">
          <input type="checkbox" checked={org.byDate} onChange={(e) => setDraft({ ...draft, organize: { ...org, byDate: e.target.checked } })} />
          <span>Sub-folders by year and month</span>
        </label>
        <label className="option check">
          <input type="checkbox" checked={org.bySize} onChange={(e) => setDraft({ ...draft, organize: { ...org, bySize: e.target.checked } })} />
          <span>Sub-folders by size</span>
        </label>
        <p className="muted small">The destination folder is chosen per run on the preview screen.</p>
      </div>

      {err && <p className="banner error pre">{err}</p>}
      <div className="row-actions">
        <button className="btn primary" disabled={saving || problems.length > 0} onClick={save}>{saving ? "Saving..." : "Save settings"}</button>
        <button className="btn ghost" onClick={reset}>Restore defaults</button>
      </div>
    </section>
  );
}
