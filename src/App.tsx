import { useCallback, useEffect, useState } from "react";
import { backend, errorText } from "./services";
import { Icon } from "./components/Icon";
import { Dialog } from "./components/Dialog";
import { Dashboard } from "./features/scan/Dashboard";
import { Preview } from "./features/organize/Preview";
import { Running } from "./features/organize/Running";
import { Results } from "./features/organize/Results";
import { History } from "./features/history/History";
import { SettingsPage } from "./features/settings/SettingsPage";
import type {
  CategoryConfig,
  FolderInfo,
  ItemResult,
  OperationReport,
  Plan,
  PlanOptions,
  PlatformInfo,
  RecoveryNote,
  Settings,
} from "./types/api";

type Page = "home" | "preview" | "running" | "results" | "history" | "settings";

export interface RunState {
  done: number;
  total: number;
  recent: ItemResult[];
  moved: number;
  failed: number;
  skipped: number;
}

const caps = backend.capabilities();

// Loaded once per app start (StrictMode runs effects twice in dev, and
// recovery notes are handed out only once by the backend).
let startup: Promise<[PlatformInfo, Settings, RecoveryNote[]]> | null = null;
const loadStartup = () =>
  (startup ??= Promise.all([backend.platformInfo(), backend.loadSettings(), backend.takeRecoveryNotes()]));

export default function App() {
  const [page, setPage] = useState<Page>("home");
  const [platform, setPlatform] = useState<PlatformInfo | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [categories, setCategories] = useState<CategoryConfig | null>(null);
  const [options, setOptions] = useState<PlanOptions | null>(null);
  const [destination, setDestination] = useState<FolderInfo | null>(null);
  const [folder, setFolder] = useState<FolderInfo | null>(null);
  const [allowProtected, setAllowProtected] = useState(false);
  const [pendingProtected, setPendingProtected] = useState<FolderInfo | null>(null);
  const [scanFound, setScanFound] = useState<number | null>(null);
  const [scanNotes, setScanNotes] = useState<string[]>([]);
  const [plan, setPlan] = useState<Plan | null>(null);
  const [planning, setPlanning] = useState(false);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [run, setRun] = useState<RunState | null>(null);
  const [report, setReport] = useState<OperationReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [recovery, setRecovery] = useState<RecoveryNote[]>([]);

  useEffect(() => {
    (async () => {
      try {
        const [p, s, r] = await loadStartup();
        setPlatform(p);
        setSettings(s);
        setRecovery(r);
      } catch (e) {
        setError(errorText(e));
      }
    })();
  }, []);

  const rebuild = useCallback(
    async (cats: CategoryConfig, opts: PlanOptions, allow: boolean) => {
      setPlanning(true);
      try {
        const p = await backend.buildPlan(cats, opts, allow);
        setPlan(p);
        setSelected(new Set(p.items.filter((i) => i.willMove).map((i) => i.id)));
        setError(null);
      } catch (e) {
        setError(errorText(e));
      } finally {
        setPlanning(false);
      }
    },
    [],
  );

  const scan = useCallback(
    async (info: FolderInfo, allow: boolean) => {
      if (!settings) return;
      setFolder(info);
      setAllowProtected(allow);
      setError(null);
      setScanFound(0);
      setScanNotes([]);
      setPlan(null);
      try {
        const summary = await backend.scanFolder(info.path, settings.scan, allow, setScanFound);
        if (summary.cancelled) {
          setNotice("Scan cancelled. Nothing was changed.");
          return;
        }
        const notes = summary.issues.slice(0, 50).map((i) => `${i.path}: ${i.message}`);
        if (summary.issues.length > 50) notes.push(`...and ${summary.issues.length - 50} more`);
        setScanNotes(notes);
        // Each new folder starts from saved settings; edits in the preview are per session.
        const cats = structuredClone(settings.categories);
        const opts: PlanOptions = { ...settings.organize, destination: null };
        if (!caps.canChooseDestination) opts.destination = null;
        setCategories(cats);
        setOptions(opts);
        setDestination(null);
        await rebuild(cats, opts, allow);
        setPage("preview");
      } catch (e) {
        setError(errorText(e));
      } finally {
        setScanFound(null);
      }
    },
    [settings, rebuild],
  );

  const choose = async () => {
    setNotice(null);
    try {
      const info = await backend.pickFolder();
      if (!info) return;
      if (info.protectedReason) setPendingProtected(info);
      else await scan(info, false);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const demo = async () => {
    try {
      const info = await backend.createDemoFolder();
      setNotice(`Demo folder created with sample files at ${info.path}. Nothing outside it will be touched.`);
      await scan(info, false);
    } catch (e) {
      setError(errorText(e));
    }
  };

  const organizeWorkspace = async () => {
    if (!platform?.workspace) return;
    await scan({ path: platform.workspace, name: "File Sorter", protectedReason: null }, false);
  };

  const importFiles = async () => {
    try {
      const r = await backend.importFiles();
      setNotice(
        `Imported ${r.imported} file(s) into the File Sorter folder.` + (r.failed.length ? ` ${r.failed.length} could not be imported: ${r.failed.join("; ")}` : ""),
      );
    } catch (e) {
      setError(errorText(e));
    }
  };

  const organize = async (confirmReplace: boolean) => {
    if (!plan) return;
    const ids = [...selected];
    setRun({ done: 0, total: ids.length, recent: [], moved: 0, failed: 0, skipped: 0 });
    setPage("running");
    try {
      const rep = await backend.executePlan(plan.id, ids, confirmReplace, (p) =>
        setRun((r) =>
          r && {
            done: p.done,
            total: p.total,
            recent: [p.item, ...r.recent].slice(0, 8),
            moved: r.moved + (p.item.status === "moved" ? 1 : 0),
            failed: r.failed + (p.item.status === "failed" ? 1 : 0),
            skipped: r.skipped + (p.item.status === "skipped" ? 1 : 0),
          },
        ),
      );
      setReport(rep);
      setPlan(null);
      setPage("results");
    } catch (e) {
      setError(errorText(e));
      setPage("preview");
    } finally {
      setRun(null);
    }
  };

  const updateOptions = (o: PlanOptions) => {
    setOptions(o);
    if (categories) rebuild(categories, o, allowProtected);
  };
  const updateCategories = (c: CategoryConfig) => {
    setCategories(c);
    if (options) rebuild(c, options, allowProtected);
  };
  const chooseDestination = async () => {
    try {
      const d = await backend.pickDestination();
      if (!d || !options) return;
      setDestination(d);
      updateOptions({ ...options, destination: d.path });
    } catch (e) {
      setError(errorText(e));
    }
  };

  const nav = (p: Page, label: string, icon: string) => (
    <button
      className={`nav-item ${page === p || (p === "home" && ["preview", "running", "results"].includes(page)) ? "active" : ""}`}
      onClick={() => setPage(p === "home" && plan ? "preview" : p)}
      disabled={page === "running"}
      aria-current={page === p ? "page" : undefined}
    >
      <Icon name={icon} />
      <span>{label}</span>
    </button>
  );

  return (
    <div className={`app os-${platform?.os ?? "unknown"}`}>
      <header className="topbar">
        <div className="brand">
          <span className="brand-mark"><Icon name="sort" /></span>
          <span>File Sorter</span>
        </div>
        <nav aria-label="Main">
          {nav("home", "Organize", "folder")}
          {nav("history", "History", "history")}
          {nav("settings", "Settings", "settings")}
        </nav>
      </header>

      <main className="content" id="main">
        {caps.note && (
          <div className="banner info" role="note">
            <Icon name="alert" /> <span>{caps.note}</span>
          </div>
        )}
        {recovery.length > 0 && (
          <div className="banner warn" role="status">
            <Icon name="alert" />
            <div>
              <strong>An earlier operation was interrupted and has been made safe.</strong>
              <ul>
                {recovery.slice(0, 5).map((r, i) => (
                  <li key={i}>{r.fileName}: {r.outcome}</li>
                ))}
              </ul>
              <button className="link" onClick={() => setRecovery([])}>Dismiss</button>
            </div>
          </div>
        )}
        {notice && (
          <div className="banner ok" role="status">
            <Icon name="check" /> <span>{notice}</span>
            <button className="icon-btn" aria-label="Dismiss" onClick={() => setNotice(null)}><Icon name="x" size={16} /></button>
          </div>
        )}
        {error && (
          <div className="banner error" role="alert">
            <Icon name="alert" /> <span className="pre">{error}</span>
            <button className="icon-btn" aria-label="Dismiss" onClick={() => setError(null)}><Icon name="x" size={16} /></button>
          </div>
        )}

        {page === "home" && (
          <Dashboard
            platform={platform}
            caps={caps}
            scanning={scanFound}
            folder={folder}
            onChoose={choose}
            onDemo={demo}
            onImport={importFiles}
            onOrganizeWorkspace={organizeWorkspace}
            onCancelScan={() => backend.cancelScan()}
          />
        )}
        {page === "preview" && plan && categories && options && (
          <Preview
            plan={plan}
            caps={caps}
            categories={categories}
            options={options}
            destination={destination}
            selected={selected}
            planning={planning}
            scanNotes={scanNotes}
            onSelect={setSelected}
            onOptions={updateOptions}
            onCategories={updateCategories}
            onChooseDestination={chooseDestination}
            onClearDestination={() => {
              setDestination(null);
              updateOptions({ ...options, destination: null });
            }}
            onRescan={() => folder && scan(folder, allowProtected)}
            onBack={() => {
              setPlan(null);
              setPage("home");
            }}
            onOrganize={organize}
          />
        )}
        {page === "running" && run && <Running run={run} caps={caps} onCancel={() => backend.cancelExecute()} />}
        {page === "results" && report && (
          <Results
            report={report}
            caps={caps}
            onDone={() => {
              setReport(null);
              setPage("home");
            }}
            onHistory={() => setPage("history")}
          />
        )}
        {page === "history" && <History caps={caps} />}
        {page === "settings" && settings && (
          <SettingsPage
            settings={settings}
            onSaved={(s, warnings) => {
              setSettings(s);
              setNotice(warnings.length ? `Settings saved. ${warnings.join(" ")}` : "Settings saved.");
            }}
          />
        )}
      </main>

      <Dialog
        open={pendingProtected !== null}
        title="This folder is protected"
        onClose={() => setPendingProtected(null)}
        actions={
          <>
            <button className="btn" onClick={() => setPendingProtected(null)} autoFocus>
              Choose another folder
            </button>
            <button
              className="btn danger"
              onClick={() => {
                const info = pendingProtected!;
                setPendingProtected(null);
                scan(info, true);
              }}
            >
              Scan it anyway
            </button>
          </>
        }
      >
        <p>{pendingProtected?.protectedReason}</p>
        <p className="muted">
          Moving files here can break apps or the operating system. Scanning is harmless; you will still see a
          preview and must confirm before anything moves.
        </p>
      </Dialog>
    </div>
  );
}
