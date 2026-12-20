import NotesReveal from "./NotesReveal";
import { useProtection } from "./protection";
import { backupAction } from "./api";
/** Export protection dialog: asks how to protect an .erxnote file, collects
 * what is needed, runs the export and reports back.
 *
 * The typed notebook words live in React state only. They are cleared before
 * the export call and are never kept afterwards, even when they were wrong:
 * the user retypes them.
 *
 * Generated words live only in WordsPanel; this dialog never sees them.
 *
 * After any export call Rust has wiped the export words, so the "new" flow
 * restarts the words panel when the export fails. A locked notebook ends the
 * dialog instead.
 */
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { exportClearWords } from "./api";
import DialogProgress from "./DialogProgress";
import NotesDialog from "./NotesDialog";
import WordsPanel from "./WordsPanel";
import { isCode, toApiError } from "./errors";
import type { ExportPassphraseMode } from "./types";

interface ExportDialogProps {
  title: string;
  fullNotebook?: boolean;
  run: (
    mode: ExportPassphraseMode,
    currentWords?: string,
  ) => Promise<string | null>;
  /** The file that was written, or null when the save dialog was cancelled. */
  onDone: (path: string | null) => void;
  /** The user cancelled, or the notebook locked. */
  onCancel: () => void;
}

type Stage = "choose" | "current" | "new" | "busy";

export default function ExportDialog({
  title,
  fullNotebook = false,
  run,
  onDone,
  onCancel,
}: ExportDialogProps) {
  const { hello } = useProtection();
  const [hasBackup, setHasBackup] = useState(false);
  useEffect(() => {
    if (!hello) return;
    void backupAction({ type: "read" }).then(
      (view) => setHasBackup(Boolean(view?.configured)),
      () => setHasBackup(false),
    );
  }, [hello]);
  const [stage, setStage] = useState<Stage>("choose");
  // The typed notebook words: state only, cleared before the export call.
  const [typed, setTyped] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Remounts WordsPanel so a failed export starts the words flow again.
  const [panelKey, setPanelKey] = useState(0);
  const firstButtonRef = useRef<HTMLButtonElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  useEffect(() => {
    if (stage === "current") {
      return () => { void exportClearWords().catch(() => undefined); };
    }
  }, [stage]);

  // Move focus to the first choice, and to the textarea when the user types
  // the notebook words.
  useEffect(() => {
    if (stage === "choose") {
      firstButtonRef.current?.focus();
    } else if (stage === "current" && !working) {
      textareaRef.current?.focus();
    }
  }, [stage, working]);

  function handleProblem(problem: unknown) {
    if (isCode(problem, "not_unlocked")) {
      onCancel();
    } else {
      setError(toApiError(problem).message);
    }
  }

  async function handleExport() {
    const words = typed;
    setTyped("");
    setWorking(true);
    setError(null);
    try {
      const path = await run("current", words);
      onDone(path);
    } catch (problem) {
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  function handleBack() {
    setTyped("");
    setError(null);
    setStage("choose");
  }

  async function runNew(mode: "new" | "backup" = "new") {
    setError(null);
    try {
      const path = await run(mode);
      onDone(path);
    } catch (problem) {
      if (isCode(problem, "not_unlocked")) {
        onCancel();
        return;
      }
      setError(toApiError(problem).message);
      // Rust has wiped the export words, so the user must generate and
      // retype new ones.
      setPanelKey((key) => key + 1);
      setStage(mode === "backup" ? "choose" : "new");
    }
  }

  function handleReady() {
    setStage("busy");
    void runNew();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLDialogElement>) {
    // In the "new" stage WordsPanel handles its own Escape; acting here too
    // would call onCancel twice.
    if (
      event.key === "Escape" &&
      !working &&
      (stage === "choose" || stage === "current")
    ) {
      event.preventDefault();
      onCancel();
    }
  }

  return (
    <NotesDialog titleId="nw-export-dialog-title" onKeyDown={handleKeyDown}>
      <h2 id="nw-export-dialog-title">{title}</h2>

      {stage === "choose" && (
        <>
          {!hello && <>
          <p>Choose which words protect this file.</p>
          <button
            ref={firstButtonRef}
            type="button"
            className="nw-button-primary"
            onClick={() => setStage("current")}
          >
            Use current Secure Notes password
          </button>
          <p className="nw-muted">
            Enter your current notebook words. This file will keep using those
            words if you change your Secure Notes password later.
          </p>
          </>}
          <button
            ref={hello ? firstButtonRef : undefined}
            type="button"
            className="nw-button-primary"
            onClick={() => setStage("new")}
          >
            Generate New Passphrase
          </button>
          <p className="nw-muted">
            The file gets its own set of words. Nobody can recover the file
            if you lose them.
          </p>
          {hello && hasBackup && (
            <>
              <button className="nw-button-secondary" onClick={() => {
                setStage("busy");
                void runNew("backup");
              }}>Use Backup Passphrase</button>
              <p className="nw-muted">Use the same words as your automatic backups.</p>
            </>
          )}
          <div className="nw-actions">
            <button
              type="button"
              className="nw-button-secondary"
              onClick={onCancel}
            >
              Cancel
            </button>
          </div>
        </>
      )}

      {stage === "current" && (
        <>
          <div className="nw-field">
            <label htmlFor="nw-export-current-words">
              Your notebook words
            </label>
            <textarea
              id="nw-export-current-words"
              data-clipboard-context="export"
              ref={textareaRef}
              className="nw-textarea"
              rows={3}
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
              spellCheck={false}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              dir="ltr"
              disabled={working}
            />
          </div>
          {working && (
            <DialogProgress>
              {fullNotebook
                ? "Checking your notebook words and preparing the full notebook export…"
                : "Checking your notebook words and preparing the export…"}
            </DialogProgress>
          )}
          <div className="nw-actions">
            <button
              type="button"
              className="nw-button-primary"
              onClick={() => void handleExport()}
              disabled={working || typed.trim() === ""}
            >
              Export
            </button>
            <button
              type="button"
              className="nw-button-secondary"
              onClick={handleBack}
              disabled={working}
            >
              Back
            </button>
            <button
              type="button"
              className="nw-button-secondary"
              onClick={onCancel}
              disabled={working}
            >
              Cancel
            </button>
          </div>
        </>
      )}

      {stage === "new" && (
        <WordsPanel key={panelKey} onReady={handleReady} onCancel={onCancel} />
      )}

      {stage === "busy" && (
        <DialogProgress>
          {fullNotebook ? "Exporting the full notebook…" : "Exporting the note…"}
        </DialogProgress>
      )}

      {error !== null && (
        <NotesReveal>
          <p className="nw-error" role="alert">
            {error}
          </p>
        </NotesReveal>
      )}
    </NotesDialog>
  );
}
