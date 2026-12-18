/** The notes screen: the note list on the left, the editor on the right.
 * Edits are debounced and sent to Rust; the shell owns the save indicator. */
import { useEffect, useImperativeHandle, useRef, useState, type Ref } from "react";
import {
  Copy,
  Download,
  Plus,
  Redo2,
  Save,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import {
  copyText,
  createNote,
  deleteNote,
  exportNote,
  getNote,
  listNotes,
  saveNow,
  setNotePin,
  updateNote,
} from "../api";
import NoteEditor, { markedText } from "../NoteEditor";
import NoteList from "../NoteList";
import ExportDialog from "../ExportDialog";
import { toApiError } from "../errors";
import type { ExportPassphraseMode, LineStyle, NoteListItem } from "../types";

const SEARCH_DEBOUNCE_MS = 200;
const UPDATE_DEBOUNCE_MS = 400;
const COPIED_MS = 2_000;
const EXPORT_STATUS_MS = 2_000;

type ExportFormat = "txt" | "md" | "erxnote";

interface PendingUpdate {
  id: string;
  title: string;
  body: string;
  styles?: LineStyle[];
}

/** One whole-note state in the undo stack: the title and body together. */
interface NoteSnapshot {
  styles: LineStyle[];
  title: string;
  body: string;
}

interface NoteTab {
  id: string;
  entries: NoteSnapshot[];
  index: number;
}

interface NotesScreenProps {
  visible: boolean;
  /** Called on every editor change so the shell can show "Saving...". */
  onDirty: () => void;
  onSaved: () => void;
  ref: Ref<{ flush: () => Promise<boolean> }>;
  transitioning: boolean;
}

export default function NotesScreen({ onDirty, onSaved, ref, transitioning, visible }: NotesScreenProps) {
  const [notes, setNotes] = useState<NoteListItem[]>([]);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [tabs, setTabs] = useState<NoteTab[]>([]);
  const active = tabs.find((tab) => tab.id === selectedId);
  const historyIndex = active?.index ?? 0;
  const history = active?.entries ?? [];
  const { title = "", body = "", styles = [] } = history[historyIndex] ?? {};
  const strip = useRef<HTMLDivElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const [loadingList, setLoadingList] = useState(true);
  const [loadingNote, setLoadingNote] = useState(false);
  const [actionWorking, setWorking] = useState(false);
  const working = actionWorking || transitioning || !visible;
  const [saveWorking, setSaveWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copiedUntil, setCopiedUntil] = useState<number | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [exportMessage, setExportMessage] = useState<string | null>(null);
  const [exportDialogId, setExportDialogId] = useState<string | null>(null);

  const searchTimer = useRef<number | null>(null);
  const exportTimer = useRef<number | null>(null);
  const updateTimer = useRef<number | null>(null);
  const selectedIdRef = useRef<string | null>(null);
  const queryRef = useRef("");
  const pendingRef = useRef<PendingUpdate | null>(null);
  const flushing = useRef<Promise<boolean> | null>(null);
  const listSeq = useRef(0);
  const titleRef = useRef<HTMLInputElement>(null);
  const exportRef = useRef<HTMLDivElement>(null);
  const exportButtonRef = useRef<HTMLButtonElement>(null);
  const focusExportAfterClose = useRef(false);
  const focusTitle = useRef(false);
  const newNoteRef = useRef<() => void>(() => {});

  useEffect(() => {
    strip.current?.querySelector('[aria-pressed="true"]')?.scrollIntoView({
      block: "nearest",
      inline: "nearest",
    });
  }, [selectedId, visible]);

  useEffect(() => {
    queryRef.current = query;
  }, [query]);

  // Request the initial list immediately. Only typing needs a debounce.
  const previousQuery = useRef(query);
  useEffect(() => {
    if (!visible) return;
    setLoadingList(true);
    const typing = previousQuery.current !== query && query !== "";
    previousQuery.current = query;
    if (typing) {
      searchTimer.current = window.setTimeout(() => void refreshList(query), SEARCH_DEBOUNCE_MS);
    } else {
      void refreshList(query);
    }
    return () => {
      listSeq.current++;
      if (searchTimer.current !== null) window.clearTimeout(searchTimer.current);
    };
  }, [query, visible]);

  // Focus the title of a note that was just created.
  useEffect(() => {
    if (!working && selectedId !== null && focusTitle.current) {
      focusTitle.current = false;
      titleRef.current?.focus();
    }
  }, [selectedId, working]);

  // Hide the copy confirmation after two seconds.
  useEffect(() => {
    if (copiedUntil === null) return;
    const remaining = Math.max(0, copiedUntil - Date.now());
    const timer = window.setTimeout(() => setCopiedUntil(null), remaining);
    return () => window.clearTimeout(timer);
  }, [copiedUntil]);

  // Drop the export confirmation timer when the screen goes away.
  useEffect(() => {
    return () => {
      if (exportTimer.current !== null) {
        window.clearTimeout(exportTimer.current);
        exportTimer.current = null;
      }
    };
  }, []);

  // Close the export menu on a click outside it. Escape is handled on the
  // menu wrapper so it only closes while the menu is open.
  useEffect(() => {
    if (!exportOpen) return;
    const onMouseDown = (event: MouseEvent) => {
      const wrapper = exportRef.current;
      if (
        wrapper !== null &&
        event.target instanceof Node &&
        wrapper.contains(event.target)
      ) {
        return;
      }
      setExportOpen(false);
    };
    document.addEventListener("mousedown", onMouseDown);
    return () => document.removeEventListener("mousedown", onMouseDown);
  }, [exportOpen]);

  // Return focus to the Export button after the dialog closes. The button is
  // still disabled in the same tick, so wait until working is false.
  useEffect(() => {
    if (focusExportAfterClose.current && !working) {
      focusExportAfterClose.current = false;
      exportButtonRef.current?.focus();
    }
  }, [working]);

  useImperativeHandle(ref, () => ({ flush: flushPending }));

  // The shell explicitly flushes before switching screens, locking or closing.
  useEffect(() => {
    return () => {
      if (updateTimer.current !== null) {
        window.clearTimeout(updateTimer.current);
        updateTimer.current = null;
      }
      pendingRef.current = null;
    };
  }, []);

  // Ctrl+N creates a note. The handler is kept in a ref so the listener can be
  // registered once.
  useEffect(() => {
    newNoteRef.current = () => {
      void handleNew();
    };
  });
  useEffect(() => {
    if (!visible || exportDialogId !== null) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        event.key.toLowerCase() === "n"
      ) {
        event.preventDefault();
        newNoteRef.current();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [visible, exportDialogId]);

  function clearExportTimer() {
    if (exportTimer.current !== null) {
      window.clearTimeout(exportTimer.current);
      exportTimer.current = null;
    }
  }

  /** Shows the export result; a null delay keeps the message until the next
   * export or note switch. */
  function showExportStatus(message: string, clearAfter: number | null) {
    clearExportTimer();
    setExportMessage(message);
    if (clearAfter !== null) {
      exportTimer.current = window.setTimeout(() => {
        exportTimer.current = null;
        setExportMessage(null);
      }, clearAfter);
    }
  }

  /** Closes the export dialog and gives the Export button its focus back. */
  function closeExportDialog() {
    setExportDialogId(null);
    focusExportAfterClose.current = true;
    setWorking(false);
  }

  async function refreshList(search: string): Promise<void> {
    const seq = ++listSeq.current;
    try {
      const items = await listNotes(search);
      if (seq === listSeq.current) setNotes(items);
    } catch (refreshError) {
      if (seq === listSeq.current) setError(toApiError(refreshError).message);
    } finally {
      if (seq === listSeq.current) setLoadingList(false);
    }
  }

  /** Sends the debounced edit now, if any. Returns false when it failed. */
  async function flushPending(): Promise<boolean> {
    if (updateTimer.current !== null) {
      window.clearTimeout(updateTimer.current);
      updateTimer.current = null;
    }
    if (flushing.current !== null) return flushing.current;
    if (pendingRef.current === null) return true;
    const drain = async () => {
      setSaveWorking(true);
      try {
        while (pendingRef.current !== null) {
          const pending = pendingRef.current;
          pendingRef.current = null;
          try {
            await updateNote(pending.id, pending.title, pending.body, pending.styles ?? []);
          } catch (updateError) {
            pendingRef.current ??= pending;
            setError(toApiError(updateError).message);
            return false;
          }
        }
        void refreshList(queryRef.current);
        return true;
      } finally {
        setSaveWorking(false);
        flushing.current = null;
      }
    };
    flushing.current = drain();
    return flushing.current;
  }

  function scheduleUpdate(snapshot: NoteSnapshot) {
    const id = selectedIdRef.current;
    if (id === null) return;
    pendingRef.current = { id, ...snapshot };
    if (updateTimer.current !== null) window.clearTimeout(updateTimer.current);
    updateTimer.current = window.setTimeout(() => {
      updateTimer.current = null;
      void flushPending();
    }, UPDATE_DEBOUNCE_MS);
  }

  function edit(entries: NoteSnapshot[], index: number) {
    if (!active || working || loadingNote) return;
    const snapshot = entries[index];
    if (!snapshot) return;
    setTabs(tabs.map((tab) => tab === active ? { ...tab, entries, index } : tab));
    onDirty();
    scheduleUpdate(snapshot);
  }

  function recordHistory(nextTitle: string, nextBody: string, nextStyles = styles) {
    if (title === nextTitle && body === nextBody && styles === nextStyles) return;
    const entries = history.slice(0, historyIndex + 1);
    entries.push({ title: nextTitle, body: nextBody, styles: nextStyles });
    edit(entries, entries.length - 1);
  }

  function handleUndo() {
    edit(history, historyIndex - 1);
  }

  function handleRedo() {
    edit(history, historyIndex + 1);
  }

  function activate(id: string | null) {
    selectedIdRef.current = id;
    setSelectedId(id);
    setCopiedUntil(null);
    setExportOpen(false);
    setExportMessage(null);
    clearExportTimer();
  }

  function openTab(note: PendingUpdate) {
    const { id, title, body } = note;
    setTabs([...tabs, { id, entries: [{ title, body, styles: note.styles ?? [] }], index: 0 }]);
    activate(id);
  }

  async function selectNote(id: string) {
    if (working || loadingNote || selectedId === id) return;
    setLoadingNote(true);
    setError(null);
    try {
      if (!(await flushPending())) return;
      if (tabs.some((tab) => tab.id === id)) activate(id);
      else openTab(await getNote(id));
    } catch (loadError) {
      setError(toApiError(loadError).message);
    } finally {
      setLoadingNote(false);
    }
  }

  async function handleNew() {
    if (working || loadingNote) return;
    setWorking(true);
    setError(null);
    try {
      if (!(await flushPending())) return;
      const note = await createNote("", "");
      focusTitle.current = true;
      openTab(note);
      setQuery("");
      queryRef.current = "";
      void refreshList("");
    } catch (createError) {
      setError(toApiError(createError).message);
    } finally {
      setWorking(false);
    }
  }

  async function closeTab(id: string, removeNote = false) {
    if (working || loadingNote) return;
    setWorking(true);
    setError(null);
    try {
      if (!(await flushPending())) return;
      if (removeNote) {
        await deleteNote(id);
        void refreshList(queryRef.current);
      } else {
        // Keep the tab and its history available for retry on a failed save.
        await saveNow();
        onSaved();
      }
      const index = tabs.findIndex((tab) => tab.id === id);
      if (index < 0) return;
      setTabs(tabs.filter((tab) => tab.id !== id));
      if (selectedId === id) {
        activate(tabs[index + 1]?.id ?? tabs[index - 1]?.id ?? null);
        requestAnimationFrame(() => {
          const next = strip.current?.querySelector<HTMLButtonElement>('[aria-pressed="true"]');
          (next ?? addButton.current)?.focus();
        });
      }
    } catch (closeError) {
      setError(toApiError(closeError).message);
    } finally {
      setWorking(false);
    }
  }

  async function changePin(id: string, pinned: boolean, anchor: string | null = null, after = false) {
    if (working || loadingNote) return;
    setWorking(true);
    setError(null);
    try {
      if (!(await flushPending())) return;
      await setNotePin(id, pinned, anchor, after);
      onDirty();
      await refreshList(queryRef.current);
    } catch (pinError) {
      setError(toApiError(pinError).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleSaveNow() {
    if (working) return;
    setWorking(true);
    setError(null);
    try {
      const flushed = await flushPending();
      if (!flushed) return;
      await saveNow();
      onSaved();
    } catch (saveError) {
      setError(toApiError(saveError).message);
    } finally {
      setWorking(false);
    }
  }

  const copyValue = body.trim() || styles.length ? markedText(body, styles) : title;
  const canCopy = copyValue.trim() !== "";

  async function handleCopy() {
    if (!canCopy || working) return;
    setWorking(true);
    setError(null);
    try {
      await copyText(copyValue);
      setCopiedUntil(Date.now() + COPIED_MS);
    } catch (copyError) {
      setError(toApiError(copyError).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleExport(format: ExportFormat) {
    const id = selectedIdRef.current;
    setExportOpen(false);
    if (id === null || working) return;
    if (format === "erxnote") {
      setError(null);
      setWorking(true);
      let opened = false;
      try {
        // Save what is on screen before the dialog asks for the words.
        const flushed = await flushPending();
        if (!flushed) return;
        opened = true;
        setExportDialogId(id);
      } catch (flushError) {
        setError(toApiError(flushError).message);
      } finally {
        // Keep the controls disabled while the dialog is open.
        if (!opened) setWorking(false);
      }
      return;
    }
    setWorking(true);
    setError(null);
    try {
      // Export what is on screen, not the last debounced save.
      const flushed = await flushPending();
      if (!flushed) return;
      const path = await exportNote(id, format);
      if (path === null) {
        showExportStatus("Export cancelled.", EXPORT_STATUS_MS);
      } else {
        showExportStatus(`Exported to ${path}.`, EXPORT_STATUS_MS);
      }
    } catch (exportError) {
      setError(toApiError(exportError).message);
    } finally {
      setWorking(false);
    }
  }

  return (
    <div hidden={!visible} className={active ? "nw-notes has-tabs" : "nw-notes"}>
      <button
        ref={addButton}
        type="button"
        className="nw-button-primary nw-add"
        aria-label="New Note"
        title="New Note (Ctrl+N)"
        onClick={() => void handleNew()}
        disabled={working || loadingNote}
      >
        <Plus size={18} aria-hidden="true" />
        <span>New Note</span>
      </button>
      <section className="nw-list-pane" aria-label="Notes list">
        <div className="nw-pane-head">
          <h2 className="nw-pane-title">List of notes</h2>
        </div>
        {!active && error && <p className="nw-error" role="alert">{error}</p>}
        <input
          type="search"
          className="nw-search"
          placeholder="Search titles"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          dir="auto"
          spellCheck={false}
          autoComplete="off"
          aria-label="Search notes by title"
        />
        {loadingList && notes.length === 0 ? (
          <p className="nw-muted nw-list-empty">Loading notes...</p>
        ) : notes.length === 0 ? (
          <p className="nw-muted nw-list-empty">
            {query.trim() === ""
              ? "No notes yet. Create one to start."
              : "No notes match this search."}
          </p>
        ) : (
          <NoteList
            notes={notes}
            selectedId={selectedId}
            disabled={working || loadingNote}
            onOpen={selectNote}
            onDelete={(id) => closeTab(id, true)}
            onPin={changePin}
          />
        )}
      </section>

      <section className="nw-editor-pane nw-editor" aria-label="Note editor" inert={!active}>
        <div className="nw-tabs" ref={strip} role="group" aria-label="Open notes">
          {tabs.map((tab) => {
            const label = tab.entries[tab.index].title.trim() || "(untitled)";
            return (
              <div key={tab.id} className={tab === active ? "nw-tab current" : "nw-tab"}>
                <button
                  type="button"
                  aria-pressed={tab === active}
                  title={label}
                  dir="auto"
                  disabled={working || loadingNote}
                  onClick={() => void selectNote(tab.id)}
                >
                  {label}
                </button>
                <button
                  type="button"
                  aria-label={`Close ${label}`}
                  title="Close tab"
                  disabled={working || loadingNote}
                  onClick={() => void closeTab(tab.id)}
                >
                  <X size={14} aria-hidden="true" />
                </button>
              </div>
            );
          })}
        </div>
        {active && (
          <div
            className="nw-edit-fields"
            key={active.id}
            onKeyDown={(event) => {
              if (!event.ctrlKey || event.altKey || event.nativeEvent.isComposing) return;
              if (event.code === "KeyZ" || event.code === "KeyY") {
                event.preventDefault();
                if (event.code === "KeyY" || event.shiftKey) handleRedo();
                else handleUndo();
              }
            }}
          >
            <input
              ref={titleRef}
              type="text"
              className="nw-editor-title"
              value={title}
              onChange={(event) => recordHistory(event.target.value, body)}
              placeholder="Title"
              dir="auto"
              spellCheck={false}
              aria-label="Note title"
              disabled={loadingNote || working}
            />
            <NoteEditor
              body={body}
              styles={styles}
              disabled={working || loadingNote}
              onChange={(text, formatting) => recordHistory(title, text, formatting)}
              renderActions={(wordToolbar, paragraphToolbar) => (
                <div className="nw-editor-actions">
                  <button
                    type="button"
                    className="nw-button-primary"
                    onClick={() => void handleSaveNow()}
                    disabled={working || loadingNote}
                  >
                    <Save size={14} aria-hidden="true" />
                    {saveWorking ? "Saving..." : "Save now"}
                  </button>
                  <div className="nw-editor-toolbars">
                    {wordToolbar}
                    {paragraphToolbar}
                  </div>
                  <div
                    className="nw-toolbar-group"
                    role="group"
                    aria-label="Editing"
                  >
                    <button
                      type="button"
                      className="nw-toolbar-btn"
                      onClick={handleUndo}
                      disabled={historyIndex === 0 || working || loadingNote}
                      title="Undo"
                      aria-label="Undo"
                    >
                      <Undo2 size={16} aria-hidden="true" />
                    </button>
                    <button
                      type="button"
                      className="nw-toolbar-btn"
                      onClick={handleRedo}
                      disabled={
                        historyIndex >= history.length - 1 ||
                        working ||
                        loadingNote
                      }
                      title="Redo"
                      aria-label="Redo"
                    >
                      <Redo2 size={16} aria-hidden="true" />
                    </button>
                    <span className="nw-popup-anchor">
                      <button
                        type="button"
                        className="nw-toolbar-btn"
                        onClick={() => void handleCopy()}
                        disabled={!canCopy || working || loadingNote}
                        title="Copy note text"
                        aria-label="Copy note text"
                      >
                        <Copy size={16} aria-hidden="true" />
                      </button>
                      {copiedUntil !== null && (
                        <span
                          className="nw-popup"
                          role="status"
                          aria-live="polite"
                        >
                          Copied.
                        </span>
                      )}
                    </span>
                  </div>
                  <div
                    className="nw-export"
                    ref={exportRef}
                    onKeyDown={(event) => {
                      if (event.key === "Escape" && exportOpen) {
                        setExportOpen(false);
                      }
                    }}
                  >
                    <button
                      type="button"
                      className="nw-button-secondary"
                      ref={exportButtonRef}
                      onClick={() => setExportOpen((open) => !open)}
                      disabled={selectedId === null || working || loadingNote}
                      aria-expanded={exportOpen}
                    >
                      <Download size={14} aria-hidden="true" />
                      Export
                    </button>
                    {exportOpen && (
                      <div className="nw-export-menu">
                        <button
                          type="button"
                          className="nw-export-option"
                          onClick={() => void handleExport("txt")}
                        >
                          Text (.txt)
                        </button>
                        <button
                          type="button"
                          className="nw-export-option"
                          onClick={() => void handleExport("md")}
                        >
                          Markdown (.md)
                        </button>
                        <button
                          type="button"
                          className="nw-export-option"
                          onClick={() => void handleExport("erxnote")}
                        >
                          Encrypted (.erxnote)
                        </button>
                      </div>
                    )}
                    {exportMessage !== null && (
                      <span className="nw-popup" role="status" aria-live="polite">
                        {exportMessage}
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="nw-button-danger"
                    onClick={() => void closeTab(active.id, true)}
                    disabled={working || loadingNote}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                    Delete
                  </button>
                </div>
              )}
            />
          </div>
        )}
        {active && error !== null && (
          <p className="nw-error" role="alert">
            {error}
          </p>
        )}
      </section>
      {exportDialogId !== null && (
        <ExportDialog
          title="Export as encrypted file"
          run={async (mode: ExportPassphraseMode, currentWords?: string) => {
            // Edits typed while the dialog is open must be saved before the
            // file is written.
            const flushed = await flushPending();
            if (!flushed) {
              throw {
                code: "flush_failed",
                message:
                  "Your latest edit could not be saved, so the export was stopped.",
              };
            }
            return exportNote(exportDialogId, "erxnote", mode, currentWords);
          }}
          onDone={(path) => {
            closeExportDialog();
            showExportStatus(
              path === null ? "Export cancelled." : `Exported to ${path}.`,
              EXPORT_STATUS_MS,
            );
          }}
          onCancel={closeExportDialog}
        />
      )}
    </div>
  );
}
