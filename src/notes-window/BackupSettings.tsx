import { useEffect, useState } from "react";
import { FolderOpen, KeyRound, RefreshCw } from "lucide-react";
import { backupAction, exportClearWords, type BackupView } from "./api";
import { toApiError } from "./errors";
import NotesDialog from "./NotesDialog";
import WordsPanel from "./WordsPanel";

interface Props {
  busy: boolean;
  setBusy: (value: boolean) => void;
}

export default function BackupSettings({ busy, setBusy }: Props) {
  const [view, setView] = useState<BackupView | null>(null);
  const [all, setAll] = useState(false);
  const [count, setCount] = useState("20");
  const [wordsOpen, setWordsOpen] = useState(false);
  const [replace, setReplace] = useState(false);
  const [forget, setForget] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");

  function load(value: BackupView) {
    setView(value);
    setAll(value.keep === null);
    setCount(String(value.keep ?? 20));
  }

  useEffect(() => {
    let live = true;
    backupAction({ type: "read" }).then(
      (result) => { if (result && live) load(result); },
      (problem) => { if (live) setError(toApiError(problem).message); },
    );
    return () => { live = false; };
  }, []);

  const keep = all ? null : Number(count);
  const invalid = keep !== null && (!Number.isInteger(keep) || keep < 1 || keep > 4294967295);
  const dirty = view && view.keep !== keep;

  async function save(action: Parameters<typeof backupAction>[0]) {
    setWordsOpen(false);
    setBusy(true);
    setError("");
    setMessage("");
    try {
      const result = await backupAction(action);
      if (result) {
        load(result);
        setForget(false);
        setMessage(result.enabled ? "Saved. The next backup runs when you unlock this notebook." : "Automatic backups are off.");
      } else if (action.type === "setup") {
        setMessage("Setup cancelled. No backup settings changed.");
      }
    } catch (problem) {
      if (action.type === "setup") void exportClearWords().catch(() => {});
      setError(toApiError(problem).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="nw-pref-group" aria-labelledby="nw-automatic">
      <div className="nw-pref-row">
        <div>
          <h4 id="nw-automatic">Automatic backups</h4>
          <p>Save a verified, encrypted copy after each unlock.</p>
        </div>
        {view?.configured && (
          <button className="nw-switch" role="switch" aria-label="Automatic backups"
            aria-checked={view.enabled} disabled={busy || !!dirty}
            onClick={() => void save({ type: "update", enabled: !view.enabled, keep: view.keep })}>
            <span />
          </button>
        )}
      </div>
      {view && (
        <>
          <div className="nw-pref-row nw-retention">
            <div>
              <h4>Backup history</h4>
              <p>Older automatic copies are removed only after the new file is verified.</p>
            </div>
            <div className="nw-retain-controls">
              <select aria-label="Backup retention" className="nw-select" disabled={busy}
                value={all ? "all" : "latest"} onChange={e => setAll(e.target.value === "all")}>
                <option value="latest">Keep latest</option>
                <option value="all">Keep all</option>
              </select>
              {!all && <input type="number" className="nw-input" min={1} step={1}
                aria-label="Number of backups to keep" value={count} disabled={busy}
                aria-invalid={invalid} onChange={e => setCount(e.target.value)} />}
              {dirty && view.configured && (
                <button className="nw-button-primary" disabled={busy || invalid}
                  onClick={() => void save({ type: "update", enabled: view.enabled, keep })}>Apply</button>
              )}
            </div>
          </div>
          {invalid && <p className="nw-error" role="alert">Enter a whole number between 1 and 4,294,967,295.</p>}
          {view.configured && dirty && !invalid && <p role="status">Apply your backup history change before editing other backup settings.</p>}
          {view.configured && (
            <div className="nw-pref-row">
              <div>
                <h4>Backup folder</h4>
                <p dir="auto" className="nw-folder-path">{view.folder}</p>
              </div>
              <button className="nw-button-secondary" disabled={busy || !!dirty}
                onClick={() => void save({ type: "folder" })}><FolderOpen size={16} />Change folder</button>
            </div>
          )}
          <div className="nw-pref-row">
            <div>
              <h4>Backup passphrase</h4>
              <p>{view.configured
                ? "Earlier backups still need the words used when they were created."
                : "Create a reusable passphrase, then choose a folder. Keep the words somewhere safe outside this device."}</p>
            </div>
            <button className={view.configured ? "nw-button-secondary" : "nw-button-primary"}
              disabled={busy || invalid || (view.configured && !!dirty)} onClick={() => {
                setError("");
                setMessage("");
                if (view.configured) setReplace(true);
                else setWordsOpen(true);
              }}>
              {view.configured ? <RefreshCw size={16} /> : <KeyRound size={16} />}
              {view.configured ? "Replace passphrase" : "Set up backups"}
            </button>
          </div>
          {view.configured && !view.enabled && (
            <div className="nw-pref-row">
              <p>{forget ? "Removing the saved passphrase leaves existing files on disk. You will need your own copy of the words to restore them." : "Your backup passphrase stays saved while backups are paused."}</p>
              <div className="nw-settings-actions">
                {forget && <button className="nw-button-secondary" onClick={() => setForget(false)}>Cancel</button>}
                <button className="nw-button-secondary" disabled={busy || !!dirty}
                  onClick={() => forget ? void save({ type: "forget" }) : setForget(true)}>
                  {forget ? "Confirm removal" : "Remove passphrase"}
                </button>
              </div>
            </div>
          )}
        </>
      )}
      {error && <p className="nw-error" role="alert">{error}</p>}
      {message && <p className="nw-status" role="status">{message}</p>}
      {replace && (
        <NotesDialog titleId="nw-replace-title" onKeyDown={e => {
          if (e.key === "Escape") setReplace(false);
        }}>
          <h2 id="nw-replace-title">Keep your previous backup passphrase</h2>
          <p>Existing backups still need the words used to create them. Store those words somewhere safe before continuing. Secure Notes cannot show them again.</p>
          <div className="nw-settings-actions">
            <button className="nw-button-secondary" onClick={() => setReplace(false)}>Cancel</button>
            <button className="nw-button-primary" onClick={() => {
              setReplace(false);
              setWordsOpen(true);
            }}>I’ve saved the words</button>
          </div>
        </NotesDialog>
      )}
      {wordsOpen && (
        <NotesDialog titleId="nw-word-title" onKeyDown={() => {}}>
          <WordsPanel backup onCancel={() => setWordsOpen(false)}
            onReady={() => void save({ type: "setup", keep })} />
        </NotesDialog>
      )}
    </section>
  );
}
