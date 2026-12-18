import { invoke } from "@tauri-apps/api/core";
import { History, ShieldAlert, ShieldCheck } from "lucide-react";
import { useEffect, useState } from "react";
import NotesDialog from "./NotesDialog";

const labels = {
  unlockFailed: "Unsuccessful passphrase unlock",
  helloUnavailable: "Windows Hello verification unavailable",
  helloEnabled: "Windows Hello enabled",
  helloDisabled: "Windows Hello disabled",
  passphraseChanged: "Notebook passphrase changed",
  backupCreated: "Backup passphrase created",
  backupReplaced: "Backup passphrase replaced",
  backupRemoved: "Backup passphrase removed",
  backupsEnabled: "Automatic backups enabled",
  backupsDisabled: "Automatic backups disabled",
};
type Entry = { kind: keyof typeof labels; at: number };
type Activity = { enabled: boolean; unread: number; events: Entry[] };
type Action = "summary" | "enable" | "disable" | "clear" | "view" | "dismiss";
const filters = ["All", "Unlock attempts", "Changes"] as const;
const attempts = (entry: Entry) => entry.kind === "unlockFailed" || entry.kind === "helloUnavailable";
const when = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

function request(action: Action) {
  return invoke<Activity>("notes_security_activity", { action });
}

// Render only in an unlocked screen. Unmounting drops the entire report.
export default function SecurityActivity({ banner = false, disabled = false }: {
  banner?: boolean;
  disabled?: boolean;
}) {
  const [data, setData] = useState<Activity>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState(false);
  const [open, setOpen] = useState(false);
  const [confirm, setConfirm] = useState<"clear" | "disable" | null>(null);
  const [filter, setFilter] = useState<typeof filters[number]>("All");

  useEffect(() => {
    let live = true;
    request("summary").then(
      value => { if (live) setData(value); },
      () => { if (live) setProblem(true); },
    );
    return () => { live = false; };
  }, []);

  async function run(action: Action) {
    if (busy) return;
    setBusy(true);
    try {
      const value = await request(action);
      setProblem(false);
      setData(value);
      setConfirm(null);
      if (action === "view") {
        setFilter("All");
        setOpen(true);
      }
    } catch {
      setProblem(true);
    } finally {
      setBusy(false);
    }
  }

  function close() {
    if (busy) return;
    setOpen(false);
    setConfirm(null);
    setData(current => current && { ...current, events: [] });
  }

  const count = data?.unread ?? 0;
  const rows = data?.events.filter(entry =>
    filter === "All" || attempts(entry) === (filter === "Unlock attempts"),
  ) ?? [];
  const view = (
    <button type="button" className="nw-button-secondary" disabled={disabled || busy}
      onClick={() => void run("view")}><History size={16} aria-hidden /> View activity</button>
  );
  const error = problem && (
    <p className="nw-error" role="alert">Security activity is unavailable. Your notes are unaffected.</p>
  );

  if (banner && !count && !open) return null;
  return (
    <>
      {banner ? (
        count > 0 && <div className="nw-banner nw-activity-banner" role="status">
          <p>{count} new unsuccessful unlock {count === 1 ? "attempt" : "attempts"}.</p>
          {view}
          <button className="nw-button-secondary" disabled={busy || disabled}
            onClick={() => void run("dismiss")}>Dismiss</button>
          {error}
        </div>
      ) : (
        <div className="nw-pref-row nw-activity-setting">
          <div>
            <h4>Security activity</h4>
            <p>Keep up to 50 events for 30 days on this device. Records unsuccessful unlock requests and security changes. Never stores passphrases.</p>
            <p>Windows Hello reports the final result only. Cancellations are excluded.</p>
            {!open && !confirm && error}
          </div>
          <div className="nw-settings-actions">
            {data?.enabled && view}
            {!data && problem ? <>
              <button className="nw-button-secondary" disabled={disabled || busy}
                onClick={() => void run("summary")}>Retry</button>
              <button className="nw-button-secondary" disabled={disabled || busy}
                onClick={() => setConfirm("disable")}>Reset activity</button>
            </> :
              <button className="nw-switch" role="switch" aria-label="Security activity"
                disabled={!data || disabled || busy} aria-checked={!!data?.enabled}
                onClick={() => data?.enabled ? setConfirm("disable") : void run("enable")}><span /></button>}
          </div>
        </div>
      )}
      {(open || confirm) && (
        <NotesDialog titleId="nw-activity-title" onKeyDown={e => {
          if (e.key === "Escape" && !busy) {
            e.preventDefault();
            if (confirm) setConfirm(null);
            else close();
          }
        }}>
          <h2 id="nw-activity-title">{confirm === "disable" ? "Turn off security activity?" :
            confirm ? "Clear security activity?" : "Security activity"}</h2>
          {confirm ? <p>All recorded events on this device will be deleted. {confirm === "clear" ?
            "New events will still be recorded." : "Recording will stop."}</p> : <>
            <div role="group" aria-label="Filter activity" className="nw-theme-options nw-activity-filters">
              {filters.map(value => <button key={value} aria-pressed={filter === value}
                onClick={() => setFilter(value)}>{value}</button>)}
            </div>
            {rows.length ? <ol className="nw-activity-list" aria-label="Local security events">
              {rows.map((entry, i) => {
                const Icon = attempts(entry) ? ShieldAlert : ShieldCheck;
                const date = new Date(entry.at * 1000);
                return <li key={i}>
                  <Icon size={18} aria-hidden />
                  <div>{labels[entry.kind]}<time dateTime={date.toISOString()}>{when.format(date)}</time></div>
                </li>;
              })}
            </ol> : <p className="nw-muted">No events to show.</p>}
            <p className="nw-muted">Local time · This device only. Windows Hello availability errors can be technical.</p>
          </>}
          {error}
          <div className="nw-settings-actions nw-activity-footer">
            {!confirm && <button className="nw-button-secondary" disabled={busy || !data?.events.length}
              onClick={() => setConfirm("clear")}>Clear history</button>}
            <button className="nw-button-secondary" disabled={busy}
              onClick={() => confirm ? setConfirm(null) : close()}>{confirm ? "Cancel" : "Close"}</button>
            {confirm && <button className="nw-button-danger" disabled={busy}
              onClick={() => void run(confirm)}>{confirm === "disable" ? "Delete and turn off" : "Delete history"}</button>}
          </div>
        </NotesDialog>
      )}
    </>
  );
}
