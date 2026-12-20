import NotesReveal from "../NotesReveal";
import { ClipboardFeedback } from "../../shared/ClipboardFeedback";
import { useProtection } from "../protection";
import { useEffect, useRef, useState } from "react";
import GeneratedWords from "../GeneratedWords";
import {
  windowsHello,
  clearWords,
  confirmWordsSaved,
  copyWords,
  finishCreate,
  generateWords,
  refreshWord,
  retypeWords,
} from "../api";
import { toApiError } from "../errors";
import {
  DEFAULT_WORDS,
  MAX_WORDS,
  MIN_WORDS,
  type WordsView,
} from "../types";

interface CreateScreenProps {
  onCreated: () => void;
}

type Phase = "method" | "choose" | "words" | "retype" | "ready";

const WORD_COUNTS: number[] = Array.from(
  { length: MAX_WORDS - MIN_WORDS + 1 },
  (_unused, index) => MIN_WORDS + index,
);

/** Create flow: choose a word count, save the words, type them again, create.
 * The words are shown for writing down and for nothing else. */
export default function CreateScreen({ onCreated }: CreateScreenProps) {
  const { hasTpm, setHello } = useProtection();
  const [phase, setPhase] = useState<Phase>(hasTpm ? "method" : "choose");
  const [count, setCount] = useState(DEFAULT_WORDS);
  // The words live only in this component's React state. JavaScript cannot
  // wipe memory: dropping the state removes our reference, but old copies may
  // remain until the engine reuses them. Rust keeps the copy used for
  // encryption, and the words never go back to Rust for copying.
  const [info, setInfo] = useState<WordsView | null>(null);
  const [savedTick, setSavedTick] = useState(false);
  // The typed words are as sensitive as the generated ones and follow the same
  // rule: state only, dropped as soon as they are no longer needed.
  const [typed, setTyped] = useState("");
  const [working, setWorking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copySerial, setCopySerial] = useState<number | null>(null);
  const created = useRef(false);

  // Leaving without success: ask Rust to forget its words too. Best effort;
  // the result is ignored because there is nothing to show on a closed screen.
  useEffect(() => {
    return () => {
      if (!created.current) {
        void clearWords().catch(() => {
          // Nothing more can be done.
        });
      }
    };
  }, []);

  async function createHello() {
    setWorking(true);
    setError(null);
    try {
      await windowsHello("create");
      created.current = true;
      setHello(true);
      onCreated();
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleGenerate() {
    setWorking(true);
    setError(null);
    try {
      const view = await generateWords(count);
      setInfo(view);
      setSavedTick(false);
      setCopySerial(null);
      setPhase("words");
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleRefresh(slot: number) {
    setWorking(true);
    setError(null);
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
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleCopy() {
    setWorking(true);
    setError(null);
    try {
      setCopySerial(await copyWords());
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleConfirm() {
    setWorking(true);
    setError(null);
    try {
      await confirmWordsSaved();
      setPhase("retype");
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleCheck() {
    setWorking(true);
    setError(null);
    try {
      const matches = await retypeWords(typed);
      if (matches) {
        setTyped("");
        setPhase("ready");
      } else {
        setError("The words do not match. Check the spelling and the spaces.");
      }
    } catch (problem) {
      setError(toApiError(problem).message);
    } finally {
      setWorking(false);
    }
  }

  async function handleCreate() {
    setWorking(true);
    setError(null);
    try {
      await finishCreate();
      created.current = true;
      setInfo(null);
      setTyped("");
      setSavedTick(false);
      setCopySerial(null);
      setWorking(false);
      onCreated();
    } catch (problem) {
      setError(toApiError(problem).message);
      setWorking(false);
    }
  }

  function handleStartOver() {
    setPhase("choose");
    setInfo(null);
    setSavedTick(false);
    setTyped("");
    setCopySerial(null);
    setError(null);
    void clearWords().catch(() => {
      // Best effort: the local state is already gone.
    });
  }

  return (
    <div className="nw-screen nw-screen-with-footer">
      <div className="nw-screen-scroll">
        <h2>Create your Secure Notes</h2>

        {phase === "method" && (
          <>
            <p>Both methods encrypt your notes with XChaCha20-Poly1305 (256-bit).</p>
            <section className="nw-method">
              <h3>Windows Hello</h3>
              <p>Use your Windows PIN on this device. Anyone with your PIN and this device can open your notes. Requires a compatible TPM.</p>
              <p className="nw-hint">If you lose access to Hello, you can recover only notes you exported. Keep the export and its passphrase safe.</p>
              <button className="nw-button-primary" disabled={working} onClick={createHello}>
                {working ? "Waiting for Windows…" : "Use Windows Hello"}
              </button>
            </section>
            <section className="nw-method">
              <h3>Passphrase only</h3>
              <p>Enter a separate set of words each time. Choose this for access independent of Windows. Longer random phrases are harder to guess.</p>
              <button className="nw-button-secondary" disabled={working}
                onClick={() => { setError(null); setPhase("choose"); }}>
                Use a passphrase
              </button>
            </section>
          </>
        )}
        {phase === "choose" && (
          <>
            {hasTpm && (
              <button className="nw-button-secondary" disabled={working} onClick={() => setPhase("method")}>
                Back to protection options
              </button>
            )}
            <p>
              Your notes are encrypted on this PC and protected by a set of words.
              If you lose the words, nobody can recover your notes, not even us.
              Write the words down on paper or keep them somewhere safe.
            </p>
            <div className="nw-field">
              <label htmlFor="nw-word-count">Number of words</label>
              <select
                id="nw-word-count"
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
            <textarea
              className="nw-textarea"
              rows={3}
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
              spellCheck={false}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              dir="ltr"
              aria-label="Your words"
              disabled={working}
            />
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

        {phase === "ready" && (
          <>
            <p>The words match.</p>
            <div className="nw-actions">
              <button
                type="button"
                className="nw-button-primary"
                onClick={() => void handleCreate()}
                disabled={working}
              >
                {working ? "Creating... this takes about a second" : "Create notes"}
              </button>
            </div>
          </>
        )}

        {error !== null && (
          <NotesReveal>
            <p className="nw-error" role="alert">
              {error}
            </p>
          </NotesReveal>
        )}
      </div>
      {(phase === "words" || phase === "retype" || phase === "ready") && (
        <footer className="nw-settings-actions nw-screen-footer">
          <button
            type="button"
            className="nw-button-secondary"
            onClick={handleStartOver}
            disabled={working}
          >
            Start over
          </button>
        </footer>
      )}
    </div>
  );
}
