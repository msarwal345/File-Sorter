import { Icon } from "../../components/Icon";
import type { Capabilities, FolderInfo, PlatformInfo } from "../../types/api";

export function Dashboard(props: {
  platform: PlatformInfo | null;
  caps: Capabilities;
  scanning: number | null;
  folder: FolderInfo | null;
  onChoose: () => void;
  onDemo: () => void;
  onImport: () => void;
  onOrganizeWorkspace: () => void;
  onCancelScan: () => void;
}) {
  const { platform, caps, scanning } = props;
  // iOS cannot pick folders, so it sorts the app's own folder instead.
  const workspaceOnly = caps.kind === "native" && platform?.mobile && !platform.canPickFolders;

  if (scanning !== null) {
    return (
      <section className="hero" aria-live="polite">
        <div className="spinner" aria-hidden />
        <h1>Scanning {props.folder?.name}</h1>
        <p className="muted">{scanning.toLocaleString()} files found so far. Nothing is being changed.</p>
        <button className="btn" onClick={props.onCancelScan}>Cancel scan</button>
      </section>
    );
  }

  return (
    <section className="hero">
      <div className="hero-icon"><Icon name="folder" size={40} /></div>
      <h1>Tidy up a folder</h1>
      <p className="muted lead">
        File Sorter groups files into folders such as Documents, Images and Videos. You will see a full preview
        first, and nothing moves until you confirm.
      </p>

      {workspaceOnly ? (
        <>
          <div className="hero-actions">
            <button className="btn primary big" onClick={props.onOrganizeWorkspace}>
              <Icon name="sort" /> Organize the File Sorter folder
            </button>
            <button className="btn big" onClick={props.onImport}>
              <Icon name="upload" /> Import files
            </button>
          </div>
          <p className="muted small">
            On iPhone and iPad, File Sorter organizes its own folder, which you can open in the Files app under On My
            iPhone &gt; File Sorter. Drop files there or import them here.
          </p>
        </>
      ) : (
        <>
          <div className="hero-actions">
            <button className="btn primary big" onClick={props.onChoose} autoFocus>
              <Icon name="folder" /> Choose folder
            </button>
          </div>
          {caps.kind === "native" && platform?.os === "android" && (
            <p className="muted small">
              The first time, Android asks you to allow "All files access" so File Sorter can move files inside the
              folder you pick. Nothing is uploaded.
            </p>
          )}
        </>
      )}

      {caps.kind === "native" && (
        <button className="link" onClick={props.onDemo}>
          <Icon name="flask" size={16} /> Try it on a demo folder with sample files
        </button>
      )}

      <ul className="steps" aria-label="How it works">
        <li><strong>1</strong><span>Choose a folder</span></li>
        <li><strong>2</strong><span>Review the preview</span></li>
        <li><strong>3</strong><span>Organize, and undo if needed</span></li>
      </ul>
    </section>
  );
}
