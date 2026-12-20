import NotesReveal from "./NotesReveal";
import { ClipboardFeedback } from "../shared/ClipboardFeedback";
/** Words panel of the export flow.
 *
 * The words live only in this component's React state. Rust keeps the copy it
 * uses to encrypt the exported file, and the generated words are never sent
 * back to Rust. This panel uses the export-words commands only
 * (exportGenerateWords, exportRefreshWord, exportCopyWords,
 * exportConfirmWordsSaved, exportRetypeWords, exportClearWords) and never the
 * notebook word commands: the notebook words are separate, and changing them
 * later does not change a file exported with these words.
 *
 * Known limit: if the panel unmounts because the notebook locked or
 * auto-locked, the unmount cleanup calls exportClearWords, which then fails
 * with not_unlocked. That error is ignored on purpose: there is no session
 * left to clear.
 */
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import GeneratedWords from "./GeneratedWords";
import {
  exportClearWords,
  exportConfirmWordsSaved,
  exportCopyWords,
  exportGenerateWords,
  exportRefreshWord,
  exportRetypeWords,
} from "./api";
import { isCode, toApiError } from "./errors";
import {
  DEFAULT_WORDS,
  MAX_WORDS,
  MIN_WORDS,
  type WordsView,
} from "./types";

interface WordsPanelProps {
  backup?: boolean;
  onReady: () => void;
  onCancel: () => void;
}

type Phase = "choose" | "words" | "retype" | "matched";

const WORD_COUNTS: number[] = Array.from(
  { length: MAX_WORDS - MIN_WORDS + 1 },
  (_unused, index) => MIN_WORDS + index,
);

/** Export words flow: choose a count, save the words, type them again.
 * After a correct retype the parent decides what happens next. */
export default function WordsPanel({ onReady, onCancel, backup = false }: WordsPanelProps) {
  const [phase, setPhase] = useState<Phase>("choose");
  const [count, setCount] = useState(DEFAULT_WORDS);
  // The words live only in this component's React state. JavaScript cannot
  // wipe memory: dropping the state removes our reference, but old copies may
  // remain until the engine reuses them. Rust keeps the copy used for the
  // export encryption.
  const [info, setInfo] = useState<WordsView | null>(null);
  const [savedTick, setSavedTick] = useState(false);
  // The typed words are as sensitive as the generated ones and follow the same
  // rule: state only, dropped as soon as they are no longer needed.
  const [typed, setTyped] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copySerial, setCopySerial] = useState<number | null>(null);
  // Set right before onReady(), so a normal hand-off does not clear the words
  // Rust just confirmed. The parent exports next; Rust wipes them itself.
  const readyRef = useRef(false);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const wordCountRef = useRef<HTMLSelectElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  // Leaving without a hand-off: ask Rust to forget its words too. Best effort;
  // the result is ignored because there is nothing to show on a closed panel.
  useEffect(() => {
    return () => {
      if (!readyRef.current) {
        void exportClearWords().catch(() => {
          // Nothing more can be done. On lock/auto-lock this fails with
          // not_unlocked and that is ignored on purpose (see the top comment).
        });
      }
    };
  }, []);

  // Move focus into each step when its controls replace the previous step.
  useEffect(() => {
    if (phase === "retype") {
      textareaRef.current?.focus();
    } else if (phase === "choose") {
      wordCountRef.current?.focus();
    } else if (phase === "words") {
      headingRef.current?.focus();
    }
  }, [phase]);

  function clearLocal() {
    setInfo(null);
    setTyped("");
    setSavedTick(false);
    setCopySerial(null);
  }

  /** Shared catch handling: show the message, and leave the panel when the
   * notebook was locked underneath us. */
  function handleProblem(problem: unknown) {
    setError(toApiError(problem).message);
    if (isCode(problem, "not_unlocked")) {
      clearLocal();
      onCancel();
    }
  }

  async function handleGenerate() {
    setWorking(true);
    setError(null);
    try {
      const view = await exportGenerateWords(count);
      setInfo(view);
      setSavedTick(false);
      setCopySerial(null);
      setPhase("words");
    } catch (problem) {
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  async function handleRefresh(slot: number) {
    setWorking(true);
    setError(null);
    try {
      const result = await exportRefreshWord(slot);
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
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  async function handleCopy() {
    setWorking(true);
    setError(null);
    try {
      setCopySerial(await exportCopyWords());
    } catch (problem) {
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  async function handleConfirm() {
    setWorking(true);
    setError(null);
    try {
      await exportConfirmWordsSaved();
      setPhase("retype");
    } catch (problem) {
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  async function handleCheck() {
    setWorking(true);
    setError(null);
    try {
      const matches = await exportRetypeWords(typed);
      if (matches) {
        setTyped("");
        readyRef.current = true;
        setPhase("matched");
        onReady();
      } else {
        setError("The words do not match. Check the spelling and the spaces.");
      }
    } catch (problem) {
      handleProblem(problem);
    } finally {
      setWorking(false);
    }
  }

  function handleStartOver() {
    clearLocal();
    setError(null);
    setPhase("choose");
    void exportClearWords().catch(() => {
      // Best effort: the local state is already gone.
    });
  }

  function handleCancel() {
    if (working || readyRef.current) {
      return;
    }
    clearLocal();
    setError(null);
    void exportClearWords().catch(() => {
      // Best effort: the local state is already gone.
    });
    onCancel();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape" && !working && !readyRef.current) {
      event.preventDefault();
      handleCancel();
    }
  }

  return (
    <div className="nw-screen nw-screen-with-footer" onKeyDown={handleKeyDown}>
      <div className="nw-screen-scroll">
        <h2 id="nw-word-title" ref={headingRef} tabIndex={-1}>
          {backup ? "Backup passphrase" : "Words for this exported file"}
        </h2>

        {phase === "choose" && (
          <>
            {backup ? (
              <p>Save these words outside this device. You will need them to restore each backup made with this passphrase.</p>
            ) : <p>
              These words protect only this exported file. They are different
              from your notebook words. If you lose them, nobody can recover the
              file, not even us. This file keeps its own words if you change your
              Secure Notes password later.
            </p>}
            <div className="nw-field">
              <label htmlFor="nw-export-word-count">Number of words</label>
              <select
                id="nw-export-word-count"
                ref={wordCountRef}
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
            <div className="nw-actions">
              <button
                type="button"
                className="nw-button-primary"
                onClick={() => void handleGenerate()}
                disabled={working}
              >
                Generate words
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
          />
        )}

        {phase === "retype" && (
          <>
            <div className="nw-clipboard-reveal">
              <div>
                {copySerial !== null && (
                  <ClipboardFeedback key={copySerial} serial={copySerial} />
                )}
              </div>
            </div>
            <p>Type the words again to confirm that you saved them.</p>
            <div className="nw-field">
              <label htmlFor="nw-export-retype">Your words</label>
              <textarea
                id="nw-export-retype"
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
            <div className="nw-actions">
              <button
                type="button"
                className="nw-button-primary"
                onClick={() => void handleCheck()}
                disabled={working}
              >
                Check words
              </button>
            </div>
          </>
        )}

        {phase === "matched" && <p>The words match.</p>}

        {error !== null && (
          <NotesReveal>
            <p className="nw-error" role="alert">
              {error}
            </p>
          </NotesReveal>
        )}
      </div>
      {phase !== "matched" && (
        <footer className="nw-settings-actions nw-screen-footer">
          {(phase === "words" || phase === "retype") && (
            <button
              type="button"
              className="nw-button-secondary"
              onClick={handleStartOver}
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
    </div>
  );
}
