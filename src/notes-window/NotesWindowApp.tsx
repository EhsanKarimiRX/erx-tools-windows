import NotesReveal from "./NotesReveal";
import { useProtectedClipboard } from "../shared/protectedClipboard";
import { Protection } from "./protection";
import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { backupAction, closeWindow, lockNotes, notesActivity, notesStatus } from "./api";
import { isCode, toApiError } from "./errors";
import CreateScreen from "./screens/CreateScreen";
import NotesScreen, { type EditorHandle } from "./screens/NotesScreen";
import SettingsScreen from "./screens/SettingsScreen";
import UnlockScreen from "./screens/UnlockScreen";
import type { AutoLockedEvent, AutosaveEvent, SaveState } from "./types";

type Screen =
  | { kind: "loading" }
  | { kind: "unavailable" }
  | { kind: "failed"; message: string }
  | { kind: "create" }
  | { kind: "unlock"; notice: string | null }
  | { kind: "notes" }
  | { kind: "settings" };

const ACTIVITY_THROTTLE_MS = 1_000;

function saveLabel(state: SaveState): string {
  if (state === "saved") return "Saved";
  if (state === "pending") return "Saving...";
  return "Save failed";
}

export default function NotesWindowApp() {
  const clipboardNotice = useProtectedClipboard("notes");
  const [hasTpm, setHasTpm] = useState(false);
  const [hello, setHello] = useState(false);
  const [screen, setScreen] = useState<Screen>({ kind: "loading" });
  const [saveIndicator, setSaveIndicator] = useState<SaveState>("saved");
  const [retrying, setRetrying] = useState(false);
  const [usedBackup, setUsedBackup] = useState(false);
  const [backupError, setBackupError] = useState<string | null>(null);
  const opened = screen.kind === "notes" || screen.kind === "settings";
  const pendingBackup = useRef<(() => void) | null>(null);
  useEffect(() => {
    if (!opened) return;
    let active = true;
    setBackupError(null);
    // Give the initial list a paint opportunity before cloning the notebook.
    // Hidden windows may never get an animation frame, so bound the wait.
    function startBackup() {
      if (!active || pendingBackup.current !== startBackup) return;
      pendingBackup.current = null;
      void backupAction({ type: "run" }).catch((error) => {
        if (active && !isCode(error, "not_unlocked")) {
          setBackupError(toApiError(error).message);
        }
      });
    }
    pendingBackup.current = startBackup;
    const fallback = window.setTimeout(startBackup, 150);
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(startBackup);
    });
    return () => {
      active = false;
      pendingBackup.current = null;
      cancelAnimationFrame(frame);
      window.clearTimeout(fallback);
    };
  }, [opened]);
  const [lockError, setLockError] = useState<string | null>(null);
  const [locking, setLocking] = useState(false);
  const [closeRequested, setCloseRequested] = useState(false);
  const [closeAfterLock, setCloseAfterLock] = useState(false);
  const [statusAttempt, setStatusAttempt] = useState(0);
  const lastActivity = useRef(0);
  const editor = useRef<EditorHandle>(null);
  const settings = useRef<{ flush: () => Promise<boolean> }>(null);

  useEffect(() => {
    let cancelled = false;
    notesStatus().then(
      (status) => {
        if (cancelled) return;
        setHasTpm(status.hasTpm);
        setHello(status.hello);
        if (!status.hasFile) {
          setScreen({ kind: "create" });
        } else if (!status.unlocked) {
          setScreen({ kind: "unlock", notice: null });
        } else {
          setScreen({ kind: "notes" });
        }
      },
      (error: unknown) => {
        if (cancelled) return;
        const apiError = toApiError(error);
        if (apiError.code === "unavailable") {
          setScreen({ kind: "unavailable" });
        } else {
          setScreen({ kind: "failed", message: apiError.message });
        }
      },
    );
    return () => {
      cancelled = true;
    };
  }, [statusAttempt]);

  // Rust events. The cancelled flag makes this safe under StrictMode: a
  // listener that resolves after cleanup is stopped immediately.
  useEffect(() => {
    let cancelled = false;
    const stops: Array<() => void> = [];

    async function register() {
      const stopClose = await listen("notes://close-requested", () => setCloseRequested(true));
      if (cancelled) {
        stopClose();
        return;
      }
      stops.push(stopClose);

      const stopAutoLocked = await listen<AutoLockedEvent>(
        "notes://auto-locked",
        (event) => {
          setUsedBackup(false);
          setLockError(null);
          setScreen({
            kind: "unlock",
            notice: event.payload.finalSaveFailed
              ? "Secure Notes locked itself after inactivity. The last changes could not be saved."
              : "Secure Notes locked itself after inactivity.",
          });
        },
      );
      if (cancelled) {
        stopAutoLocked();
        return;
      }
      stops.push(stopAutoLocked);

      const stopAutosave = await listen<AutosaveEvent>(
        "notes://autosave",
        (event) => {
          // An earlier autosave cannot confirm edits still waiting in the editor.
          if (event.payload.ok && editor.current?.hasPendingEdit()) return;
          setSaveIndicator(event.payload.ok ? "saved" : "failed");
        },
      );
      if (cancelled) {
        stopAutosave();
        return;
      }
      stops.push(stopAutosave);
    }

    void register().catch(() => {
      // Without the events the window still works; only auto-lock notices and
      // the save indicator stay quiet.
    });

    return () => {
      cancelled = true;
      for (const stop of stops) stop();
    };
  }, []);

  // Count deliberate input. Mouse movement alone must not keep notes unlocked.
  useEffect(() => {
    if (screen.kind !== "notes" && screen.kind !== "settings") return;
    let cancelled = false;
    lastActivity.current = 0;

    const ping = () => {
      const now = Date.now();
      if (now - lastActivity.current < ACTIVITY_THROTTLE_MS) return;
      lastActivity.current = now;
      notesActivity().catch((error: unknown) => {
        if (cancelled) return;
        if (isCode(error, "not_unlocked")) {
          setUsedBackup(false);
          setLockError(null);
          setScreen({ kind: "unlock", notice: "Secure Notes is locked." });
        }
        // Every other error is ignored on purpose: activity is best-effort.
      });
    };

    window.addEventListener("keydown", ping);
    window.addEventListener("pointerdown", ping);
    window.addEventListener("wheel", ping, { passive: true });
    return () => {
      cancelled = true;
      window.removeEventListener("keydown", ping);
      window.removeEventListener("pointerdown", ping);
      window.removeEventListener("wheel", ping);
    };
  }, [screen.kind]);

  async function handleLock(force: boolean, close: boolean) {
    // On an immediate lock, dispatch now without making lock wait for disk IO.
    pendingBackup.current?.();
    setLockError(null);
    setLocking(true);
    setCloseAfterLock(close);
    try {
      if (!force && (await settings.current?.flush()) === false) {
        setLockError("Could not save your settings. Check the auto-lock time and try again.");
        return;
      }
      if (!force && (await editor.current?.flush()) === false) {
        setLockError("The editor could not send your latest changes for saving.");
        return;
      }
      if (close && (screen.kind === "unavailable" || screen.kind === "failed")) {
        await closeWindow();
        return;
      }
      const report = await lockNotes(force);
      setUsedBackup(false);
      setScreen({
        kind: "unlock",
        notice: report.finalSaveFailed
          ? "Secure Notes is locked. The last changes could not be saved."
          : "Secure Notes is locked.",
      });
      if (close) await closeWindow();
    } catch (error) {
      setLockError(toApiError(error).message);
    } finally {
      setLocking(false);
    }
  }

  function retryStatus() {
    setScreen({ kind: "loading" });
    setStatusAttempt((attempt) => attempt + 1);
  }

  async function openSettings() {
    setLocking(true);
    try {
      if ((await editor.current?.flush()) !== false) {
        setScreen((current) => current.kind === "notes" ? { kind: "settings" } : current);
      }
    } finally {
      setLocking(false);
    }
  }

  useEffect(() => {
    if (!closeRequested || locking || screen.kind === "loading") return;
    setCloseRequested(false);
    void handleLock(false, true);
  }, [closeRequested, locking, screen.kind]);

  const onNotes = screen.kind === "notes";

  return (
    <Protection.Provider value={{ hasTpm, hello, setHello }}>
    <div className="nw-root">
      {clipboardNotice}
      <header className="nw-header">
        <h1 className="nw-title">Secure Notes</h1>
        {onNotes && (
          <div className="nw-header-actions">
            <span role="status" className={`nw-save nw-save-${saveIndicator}`}>
              {saveLabel(saveIndicator)}
            </span>
            {saveIndicator === "failed" && (
              <button type="button" className="nw-button-secondary nw-retry"
                disabled={locking || retrying} onClick={async () => {
                  setRetrying(true);
                  try {
                    await editor.current?.retry();
                  } finally {
                    setRetrying(false);
                  }
                }}>
                Retry
              </button>
            )}
            <button
              type="button"
              className="nw-button-secondary"
              onClick={() => void openSettings()}
              disabled={locking}
            >
              Settings
            </button>
            <button
              type="button"
              className="nw-button-secondary"
              onClick={() => void handleLock(false, false)}
              disabled={locking}
            >
              Lock
            </button>
          </div>
        )}
      </header>

      {lockError !== null && (
        <NotesReveal>
          <div className="nw-lock-error" role="alert">
            <p>{lockError}</p>
            <p>Your latest changes could not be saved. {closeAfterLock ? "Close" : "Lock"} anyway and lose them?</p>
            <div className="nw-actions">
              <button
                type="button"
                className="nw-button-danger"
                onClick={() => void handleLock(true, closeAfterLock)}
                disabled={locking}
              >
                {closeAfterLock ? "Close anyway" : "Lock anyway"}
              </button>
              <button
                type="button"
                className="nw-button-secondary"
                onClick={() => setLockError(null)}
                disabled={locking}
              >
                Cancel
              </button>
            </div>
          </div>
        </NotesReveal>
      )}

      <div className="nw-body">
        {screen.kind === "loading" && (
          <p className="nw-muted nw-centered">Loading Secure Notes...</p>
        )}

        {screen.kind === "unavailable" && (
          <p className="nw-muted nw-centered">Secure Notes is not available.</p>
        )}

        {screen.kind === "failed" && (
          <div className="nw-message nw-centered">
            <NotesReveal><p role="alert">{screen.message}</p></NotesReveal>
            <button
              type="button"
              className="nw-button-primary"
              onClick={retryStatus}
            >
              Try again
            </button>
          </div>
        )}

        {screen.kind === "create" && (
          <CreateScreen
            onCreated={() => {
              setUsedBackup(false);
              setSaveIndicator("saved");
              setScreen({ kind: "notes" });
            }}
          />
        )}

        {screen.kind === "unlock" && (
          <UnlockScreen
            onRetry={retryStatus}
            notice={screen.notice}
            onUnlocked={(openedBackup) => {
              setUsedBackup(openedBackup);
              setSaveIndicator("saved");
              setScreen({ kind: "notes" });
            }}
          />
        )}

        {(onNotes || screen.kind === "settings") && (
          <>
            {backupError && (
              <NotesReveal>
                <div className="nw-banner" role="alert">
                  <p>Automatic backup — {backupError}</p>
                  <button className="nw-button-secondary" onClick={() => setBackupError(null)}>Dismiss</button>
                </div>
              </NotesReveal>
            )}
            {onNotes && usedBackup && (
              <NotesReveal>
                <div className="nw-banner" role="status">
                  <p>
                    The main notes file was damaged, so the previous saved version
                    was opened. Your latest changes may be missing.
                  </p>
                  <button
                    type="button"
                    className="nw-button-secondary"
                    onClick={() => setUsedBackup(false)}
                  >
                    Dismiss
                  </button>
                </div>
              </NotesReveal>
            )}
            <NotesScreen
              ref={editor}
              visible={onNotes}
              transitioning={locking}
              onDirty={() => setSaveIndicator("pending")}
              onSaved={() => setSaveIndicator("saved")}
              onSaveFailed={() => setSaveIndicator("failed")}
            />
          </>
        )}

        {screen.kind === "settings" && (
          <SettingsScreen ref={settings} onBack={() => setScreen({ kind: "notes" })} />
        )}
      </div>
    </div>
    </Protection.Provider>
  );
}
