import NotesReveal from "../NotesReveal";
import { ClipboardFeedback } from "../../shared/ClipboardFeedback";
import { useProtection } from "../protection";
import { ArrowLeft, Check, DatabaseBackup, Monitor, Moon, Palette, ShieldCheck, Sun } from "lucide-react";
import { currentTheme, initialTheme, updateTheme, type NotesTheme } from "../appearance";
import BackupSettings from "../BackupSettings";
import { useEffect, useImperativeHandle, useRef, useState, type Ref } from "react";
import GeneratedWords from "../GeneratedWords";
import {
  windowsHello,
  changePassphrase,
  clearWords,
  confirmWordsSaved,
  copyWords,
  exportAll,
  generateWords,
  getSettings,
  importNotes,
  refreshWord,
  retypeWords,
  setSettings,
} from "../api";
import ExportDialog from "../ExportDialog";
import ImportPrompt from "../ImportPrompt";
import { toApiError } from "../errors";
import {
  DEFAULT_WORDS,
  MAX_WORDS,
  MIN_WORDS,
  type ExportPassphraseMode,
  type PreviewMode,
  type WordsView,
} from "../types";

interface SettingsScreenProps {
  ref: Ref<{ flush: () => Promise<boolean> }>;
  onBack: () => void;
}

type ChangePhase = "choose" | "words" | "verify" | "done";

const themes = [
  ["app", "Match app", Monitor],
  ["light", "Light", Sun],
  ["dark", "Dark", Moon],
] as const;

/** Must match MIN_AUTO_LOCK_MINUTES and MAX_AUTO_LOCK_MINUTES in
 * src-tauri/src/tools/notes/model.rs. */
const MIN_AUTO_LOCK = 1;
const MAX_AUTO_LOCK = 240;
const SAVED_MS = 3_000;

const WORD_COUNTS: number[] = Array.from(
  { length: MAX_WORDS - MIN_WORDS + 1 },
  (_unused, index) => MIN_WORDS + index,
);

/** Settings: preview mode and auto-lock time, plus an inline flow that replaces
 * the passphrase. The new words live only in this component's React state. */
export default function SettingsScreen({ onBack, ref }: SettingsScreenProps) {
  const { hasTpm, hello, setHello } = useProtection();
  const [theme, setTheme] = useState<NotesTheme>(currentTheme);
  const [themeBusy, setThemeBusy] = useState(false);
  useEffect(() => { void initialTheme.then(() => setTheme(currentTheme())); }, []);

  async function chooseTheme(value: NotesTheme) {
    setThemeBusy(true);
    setError(null);
    try {
      await updateTheme(value);
      setTheme(value);
      showSaved();
    } catch {
      setError("Could not save the Secure Notes theme.");
    } finally {
      setThemeBusy(false);
    }
  }
  const [enrolling, setEnrolling] = useState(false);
  const [preview, setPreview] = useState<PreviewMode>("titles");
  const [minutes, setMinutes] = useState("");
  const pending = useRef(false);
  const inFlight = useRef<Promise<boolean> | null>(null);
  const autoSave = useRef<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [backupWorking, setBackupWorking] = useState(false);
  const [backupMessage, setBackupMessage] = useState<string | null>(null);
  const [backupError, setBackupError] = useState<string | null>(null);
  const [backupNotice, setBackupNotice] = useState<string | null>(null);
  const [exportAllOpen, setExportAllOpen] = useState(false);
  const [importToken, setImportToken] = useState<string | null>(null);

  const [changing, setChanging] = useState(false);
  const [phase, setPhase] = useState<ChangePhase>("choose");
  const [count, setCount] = useState(DEFAULT_WORDS);
  const [info, setInfo] = useState<WordsView | null>(null);
  const [savedTick, setSavedTick] = useState(false);
  // The new and the previous words stay in state only and are dropped as soon
  // as they are no longer needed.
  const [typedNew, setTypedNew] = useState("");
  const [typedOld, setTypedOld] = useState("");
  const [working, setWorking] = useState(false);
  const [changeError, setChangeError] = useState<string | null>(null);
  const [copySerial, setCopySerial] = useState<number | null>(null);
  const [oldBackupGone, setOldBackupGone] = useState(true);

  const changed = useRef(false);
  const savedTimer = useRef<number | null>(null);
  const exportAllButtonRef = useRef<HTMLButtonElement>(null);
  const focusExportAllAfterClose = useRef(false);
  const restoreButtonRef = useRef<HTMLButtonElement | null>(null);
  const focusRestoreAfterClose = useRef(false);

  // Load the current settings once.
  useEffect(() => {
    let cancelled = false;
    getSettings().then(
      (view) => {
        if (cancelled) return;
        setPreview(view.preview);
        setMinutes(`${view.autoLockMinutes}`);
        setLoading(false);
      },
      (problem: unknown) => {
        if (cancelled) return;
        setError(toApiError(problem).message);
        setLoading(false);
      },
    );
    return () => {
      cancelled = true;
    };
  }, []);

  // Leaving without a completed change: ask Rust to forget its words too.
  // Best effort; the result is ignored because the screen may be gone.
  useEffect(() => {
    return () => {
      if (savedTimer.current !== null) {
        window.clearTimeout(savedTimer.current);
        savedTimer.current = null;
      }
      if (!changed.current) {
        void clearWords().catch(() => {
          // Nothing more can be done.
        });
      }
    };
  }, []);

  // Return focus to "Export all notes" after the dialog closes. The button is
  // still disabled in the same tick, so wait until backupWorking is false.
  useEffect(() => {
    if (focusExportAllAfterClose.current && !backupWorking) {
      focusExportAllAfterClose.current = false;
      exportAllButtonRef.current?.focus();
    }
    if (!backupWorking && focusRestoreAfterClose.current) {
      focusRestoreAfterClose.current = false;
      restoreButtonRef.current?.focus();
    }
  }, [backupWorking]);

  function showSaved() {
    setSaved(true);
    if (savedTimer.current !== null) window.clearTimeout(savedTimer.current);
    savedTimer.current = window.setTimeout(() => {
      savedTimer.current = null;
      setSaved(false);
    }, SAVED_MS);
  }

  useImperativeHandle(ref, () => ({ flush: handleSave }));

  useEffect(() => {
    if (!pending.current || !minutes) return;
    autoSave.current = window.setTimeout(() => void handleSave(), 700);
    return () => {
      if (autoSave.current !== null) window.clearTimeout(autoSave.current);
    };
  }, [minutes, preview]);

  function markChanged() {
    pending.current = true;
    setSaved(false);
  }

  async function handleSave(): Promise<boolean> {
    if (autoSave.current !== null) window.clearTimeout(autoSave.current);
    if (inFlight.current) return inFlight.current;
    if (!pending.current) return true;
    setError(null);
    setSaved(false);
    const value = Number(minutes);
    if (
      !Number.isInteger(value) ||
      value < MIN_AUTO_LOCK ||
      value > MAX_AUTO_LOCK
    ) {
      setError("Enter a whole number of minutes from 1 to 240.");
      return false;
    }
    setSaving(true);
    inFlight.current = setSettings(preview, value)
      .then(() => {
        pending.current = false;
        showSaved();
        return true;
      })
      .catch((problem) => {
        setError(toApiError(problem).message);
        return false;
      })
      .finally(() => {
        inFlight.current = null;
        setSaving(false);
      });
    return inFlight.current;
  }

  function handleExportAll() {
    setBackupMessage(null);
    setBackupError(null);
    setBackupNotice(null);
    setBackupWorking(true);
    setExportAllOpen(true);
  }

  function closeExportAll() {
    setExportAllOpen(false);
    focusExportAllAfterClose.current = true;
    setBackupWorking(false);
  }

  function finishRestore(count: number, legacy: boolean) {
    setBackupMessage(
      count === 0 ? "No notes were added." : `Added ${count} note(s).`,
    );
    setBackupNotice(
      legacy
        ? "This file used the built-in v0.5.0 passphrase. Re-export it and delete the old file."
        : null,
    );
    setBackupWorking(false);
  }

  async function handleRestore() {
    setBackupMessage(null);
    setBackupError(null);
    setBackupNotice(null);
    setBackupWorking(true);
    try {
      const result = await importNotes();
      if (result.status === "cancelled") {
        setBackupMessage("Restore cancelled.");
        setBackupWorking(false);
      } else if (result.status === "imported") {
        finishRestore(result.count, result.legacy);
      } else if (result.status === "needs_passphrase") {
        setImportToken(result.token);
      }
    } catch (problem) {
      setBackupError(toApiError(problem).message);
      setBackupWorking(false);
    }
  }

  function handleImportPromptImported(count: number, legacy: boolean) {
    setImportToken(null);
    focusRestoreAfterClose.current = true;
    finishRestore(count, legacy);
  }

  function handleImportPromptClose(message?: string) {
    setImportToken(null);
    focusRestoreAfterClose.current = true;
    if (message !== undefined) {
      setBackupError(message);
    } else {
      setBackupMessage("Restore cancelled.");
    }
    setBackupWorking(false);
  }

  function resetChange() {
    setPhase("choose");
    setInfo(null);
    setSavedTick(false);
    setTypedNew("");
    setTypedOld("");
    setCopySerial(null);
    setChangeError(null);
    void clearWords().catch(() => {
      // Best effort: the local state is already gone.
    });
  }

  function handleCancel() {
    if (working) return;
    setChanging(false);
    resetChange();
  }

  async function handleStart() {
    setWorking(true);
    setChangeError(null);
    try {
      const view = await generateWords(count);
      setInfo(view);
      setSavedTick(false);
      setCopySerial(null);
      setPhase("words");
    } catch (problem) {
      setChangeError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleRefresh(slot: number) {
    setWorking(true);
    setChangeError(null);
    try {
      const result = await refreshWord(slot);
      setInfo((previous) =>
        previous === null
          ? previous
          : {
              ...previous,
              words: previous.words.map((word, index) =>
                index === slot ? result.word : word,
              ),
              replacementsLeft: previous.replacementsLeft.map((left, index) =>
                index === slot ? result.replacementsLeft : left,
              ),
            },
      );
    } catch (problem) {
      setChangeError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleCopy() {
    setWorking(true);
    setChangeError(null);
    try {
      setCopySerial(await copyWords());
    } catch (problem) {
      setChangeError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleConfirm() {
    setWorking(true);
    setChangeError(null);
    try {
      await confirmWordsSaved();
      setPhase("verify");
    } catch (problem) {
      setChangeError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function enableHello() {
    setWorking(true);
    setError(null);
    try {
      await windowsHello("enable", typedOld);
      setHello(true);
      setEnrolling(false);
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setTypedOld("");
      setWorking(false);
    }
  }

  async function handleChange() {
    if (typedNew.trim() === "" || (!hello && typedOld.trim() === "")) return;
    setWorking(true);
    setChangeError(null);
    try {
      const matches = await retypeWords(typedNew);
      if (!matches) {
        setChangeError(
          "The new words do not match. Check the spelling and the spaces.",
        );
        return;
      }
      if (hello) {
        await windowsHello("disable");
        setHello(false);
        setOldBackupGone(true);
      } else {
        const result = await changePassphrase(typedOld);
        setOldBackupGone(result.oldBackupGone);
      }
      changed.current = true;
      setInfo(null);
      setTypedNew("");
      setTypedOld("");
      setSavedTick(false);
      setCopySerial(null);
      setPhase("done");
    } catch (problem) {
      setChangeError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  function handleDone() {
    setChanging(false);
    resetChange();
  }

  return (
    <div className={changing ? "nw-screen nw-screen-with-footer" : "nw-screen"}>
      {!changing && (
        <>
          <div className="nw-settings-bar">
            <button className="nw-button-secondary" disabled={saving || backupWorking || working || themeBusy}
              onClick={async () => { if (await handleSave()) onBack(); }}>
              <ArrowLeft size={16} /> Back
            </button>
            <h2>Settings</h2>
            <span className="nw-hint" role="status">
              {saving || themeBusy ? "Saving…" : saved ? <><Check size={15} /> Saved</> : ""}
            </span>
          </div>
          {error && <NotesReveal><p className="nw-error" role="alert">{error}</p></NotesReveal>}
          {loading && <p className="nw-muted">Loading settings…</p>}

          {!loading && (
            <>
              <h3 className="nw-pref-title"><Palette size={17} />Appearance</h3>
              <section className="nw-pref-group">
                <div className="nw-pref-row">
                  <div>
                    <h4>Notes theme</h4>
                    <p>Match ERX Tools or choose a theme just for Secure Notes.</p>
                  </div>
                  <div className="nw-theme-options" role="group" aria-label="Notes theme">
                    {themes.map(([value, label, Icon]) => (
                      <button key={value} aria-pressed={theme === value} disabled={themeBusy}
                        onClick={() => void chooseTheme(value)}><Icon size={16} />{label}</button>
                    ))}
                  </div>
                </div>
                <div className="nw-pref-row">
                  <div>
                    <label htmlFor="nw-preview">Note preview</label>
                    <p>Choose what appears in your note list.</p>
                  </div>
                  <select id="nw-preview" className="nw-select" value={preview} disabled={saving}
                    onChange={event => { markChanged(); setPreview(event.target.value as PreviewMode); }}>
                    <option value="titles">Titles only</option>
                    <option value="first-line">Titles and first line</option>
                  </select>
                </div>
              </section>

              <h3 className="nw-pref-title"><ShieldCheck size={17} />Security</h3>
              <section className="nw-pref-group">
                <div className="nw-pref-row">
                  <div>
                    <label htmlFor="nw-auto-lock">Auto-lock after</label>
                    <p>Lock after 1 to 240 minutes of inactivity.</p>
                  </div>
                  <div className="nw-retain-controls">
                    <input id="nw-auto-lock" type="number" className="nw-input"
                      min={MIN_AUTO_LOCK} max={MAX_AUTO_LOCK} step={1} inputMode="numeric"
                      value={minutes} disabled={saving}
                      onChange={event => { markChanged(); setMinutes(event.target.value); }} />
                    <span>minutes</span>
                  </div>
                </div>
                <div className="nw-pref-row">
                  <div>
                    <h4>Notebook protection</h4>
                    <p>{hello ? "Windows Hello on this device" : "Passphrase only"}</p>
                  </div>
                  <div className="nw-settings-actions">
                    <button className="nw-button-secondary" disabled={saving || enrolling || backupWorking}
                      onClick={async () => {
                        if (!(await handleSave())) return;
                        changed.current = false;
                        setChangeError(null);
                        setPhase("choose");
                        setChanging(true);
                      }}>
                      {hello ? "Switch to passphrase only" : "Change passphrase"}
                    </button>
                    {hasTpm && !hello && !enrolling && (
                      <button className="nw-button-secondary" disabled={saving || backupWorking}
                        aria-controls="nw-hello-enrollment"
                        onClick={async () => { if (await handleSave()) setEnrolling(true); }}>
                        Switch to Windows Hello
                      </button>
                    )}
                  </div>
                </div>
                <NotesReveal open={enrolling}>
                  <section className="nw-method" id="nw-hello-enrollment">
                    <h4>Use Windows Hello on this device</h4>
                    <p>Your current passphrase will stop opening this notebook. If you lose access to Hello, recovery requires a separate encrypted export and its words.</p>
                    <label htmlFor="nw-enable-hello">Current notebook passphrase</label>
                    <input id="nw-enable-hello" className="nw-textarea" type="password" autoComplete="off"
                      disabled={working} value={typedOld} onChange={event => setTypedOld(event.target.value)} />
                    <div className="nw-settings-actions">
                      <button className="nw-button-primary" onClick={enableHello} disabled={working || !typedOld.trim()}>Verify and switch</button>
                      <button className="nw-button-secondary" disabled={working}
                        onClick={() => { setTypedOld(""); setEnrolling(false); }}>Cancel</button>
                    </div>
                  </section>
                </NotesReveal>
              </section>

              <h3 className="nw-pref-title"><DatabaseBackup size={17} />Backups</h3>
              <BackupSettings busy={backupWorking || enrolling} setBusy={setBackupWorking} />
              <section className="nw-pref-group">
                <div className="nw-pref-row">
                  <div>
                    <h4>Export and restore</h4>
                    <p>Export the entire notebook or add notes from a file. Existing notes are preserved.</p>
                  </div>
                  <div className="nw-settings-actions">
                    <button
                      type="button"
                      className="nw-button-secondary"
                      ref={exportAllButtonRef}
                      onClick={() => void handleExportAll()}
                      disabled={loading || saving || enrolling || backupWorking || changing}
                    >
                      {(backupWorking && !exportAllOpen && importToken === null)
                        ? "Working..."
                        : "Export all notes"}
                    </button>
                    <button
                      type="button"
                      className="nw-button-secondary"
                      ref={restoreButtonRef}
                      onClick={() => void handleRestore()}
                      disabled={loading || saving || enrolling || backupWorking}
                    >
                      Restore from file
                    </button>
                  </div>
                </div>
                  {backupMessage !== null && (
                    <NotesReveal>
                      <p className="nw-status" role="status">
                        {backupMessage}
                      </p>
                    </NotesReveal>
                  )}
                  {backupNotice !== null && (
                    <NotesReveal>
                      <p className="nw-warning" role="status">
                        {backupNotice}
                      </p>
                    </NotesReveal>
                  )}
                  {backupError !== null && (
                    <NotesReveal>
                      <p className="nw-error" role="alert">
                        {backupError}
                      </p>
                    </NotesReveal>
                  )}
              </section>
            </>
          )}
        </>
      )}

      {changing && (
        <div className="nw-screen-scroll">
          <h2>{hello ? "Switch to passphrase only" : "Change passphrase"}</h2>

          {phase === "choose" && (
            <>
              <p>
                Choose a new set of words to protect your notes.
              </p>
              <div className="nw-field">
                <label htmlFor="nw-change-count">Number of words</label>
                <select
                  id="nw-change-count"
                  className="nw-select"
                  value={count}
                  onChange={(event) => setCount(Number(event.target.value))}
                  disabled={working}
                >
                  {WORD_COUNTS.map((value) => (
                    <option key={value} value={value}>
                      {value}
                    </option>
                  ))}
                </select>
              </div>
              <div className="nw-settings-actions">
                <button
                  type="button"
                  className="nw-button-primary"
                  onClick={() => void handleStart()}
                  disabled={working}
                >
                  Start
                </button>
              </div>
            </>
          )}

          {phase === "words" && info !== null && (
            <GeneratedWords
              info={info}
              working={working}
              copySerial={copySerial}
              savedTick={savedTick}
              onRefresh={(slot) => void handleRefresh(slot)}
              onCopy={() => void handleCopy()}
              onSavedTickChange={setSavedTick}
              onConfirm={() => void handleConfirm()}
              confirmActionsClass="nw-settings-actions"
            />
          )}

          {phase === "verify" && (
            <>
              <div className="nw-clipboard-reveal">
                <div>
                  {copySerial !== null && (
                    <ClipboardFeedback key={copySerial} serial={copySerial} />
                  )}
                </div>
              </div>
              <p>
                {hello ? "Type the new words again, then verify with Windows Hello." : "Type the new and previous words to confirm the change."}
              </p>
              <div className="nw-field">
                <label htmlFor="nw-new-words">Your new words</label>
                <textarea
                  id="nw-new-words"
                  className="nw-textarea"
                  rows={3}
                  value={typedNew}
                  onChange={(event) => setTypedNew(event.target.value)}
                  spellCheck={false}
                  autoComplete="off"
                  autoCorrect="off"
                  autoCapitalize="off"
                  dir="ltr"
                  aria-label="Your new words"
                  disabled={working}
                />
              </div>
              {!hello && <div className="nw-field">
                <label htmlFor="nw-previous-words">Your previous words</label>
                <textarea
                  id="nw-previous-words"
                  className="nw-textarea"
                  rows={3}
                  value={typedOld}
                  onChange={(event) => setTypedOld(event.target.value)}
                  spellCheck={false}
                  autoComplete="off"
                  autoCorrect="off"
                  autoCapitalize="off"
                  dir="ltr"
                  aria-label="Your previous words"
                  disabled={working}
                />
              </div>}
              <div className="nw-settings-actions">
                <button
                  type="button"
                  className="nw-button-primary"
                  onClick={() => void handleChange()}
                  disabled={
                    working ||
                    typedNew.trim() === "" ||
                    (!hello && typedOld.trim() === "")
                  }
                >
                  {working
                    ? "Updating protection…"
                    : hello ? "Verify and switch" : "Change passphrase"}
                </button>
              </div>
            </>
          )}

          {phase === "done" && (
            <>
              <NotesReveal>
                <p className="nw-muted" role="status">
                  Passphrase changed.
                </p>
              </NotesReveal>
              {!oldBackupGone && (
                <p>The previous backup file was kept.</p>
              )}
              <div className="nw-settings-actions">
                <button
                  type="button"
                  className="nw-button-primary"
                  onClick={handleDone}
                  disabled={working}
                >
                  Done
                </button>
              </div>
            </>
          )}

          {changeError !== null && (
            <NotesReveal>
              <p className="nw-error" role="alert">
                {changeError}
              </p>
            </NotesReveal>
          )}
        </div>
      )}

      {changing && phase !== "done" && (
        <footer className="nw-settings-actions nw-screen-footer">
          {phase === "words" && info !== null && (
            <button
              type="button"
              className="nw-button-secondary"
              onClick={resetChange}
              disabled={working}
            >
              Start over
            </button>
          )}
          <button
            type="button"
            className="nw-button-secondary"
            onClick={handleCancel}
            disabled={working}
          >
            Cancel
          </button>
        </footer>
      )}

      {/* The pending editor edit is sent when NotesScreen unmounts; the
          dialog steps take seconds, so it is saved before the export. */}
      {exportAllOpen && (
        <ExportDialog
          title="Export all notes as encrypted file"
          fullNotebook
          run={(mode: ExportPassphraseMode, currentWords?: string) =>
            exportAll(mode, currentWords)
          }
          onDone={(path) => {
            closeExportAll();
            setBackupMessage(
              path === null ? "Export cancelled." : `Exported to ${path}.`,
            );
          }}
          onCancel={closeExportAll}
        />
      )}
      {importToken !== null && (
        <ImportPrompt
          key={importToken}
          token={importToken}
          onImported={handleImportPromptImported}
          onClose={handleImportPromptClose}
        />
      )}
    </div>
  );
}
