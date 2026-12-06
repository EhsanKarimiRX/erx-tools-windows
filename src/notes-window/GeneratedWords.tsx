import { useEffect, useState, type ReactNode } from "react";
import { Copy, RefreshCw } from "lucide-react";
import { CLIPBOARD_CLEAR_SECONDS, type WordsView } from "./types";

/** Seconds left until Rust clears the clipboard; counts down once a second.
 * Display only: Rust does the clearing. Remounted for every new copy. */
function CopyCountdown() {
  const [left, setLeft] = useState(CLIPBOARD_CLEAR_SECONDS);

  useEffect(() => {
    const id = window.setInterval(() => {
      setLeft((value) => Math.max(0, value - 1));
    }, 1000);
    return () => window.clearInterval(id);
  }, []);

  if (left === 0) {
    return <>The clipboard was cleared (unless you copied something else).</>;
  }

  return (
    <>
      <strong>Copied.</strong>{" "}
      <span className="nw-blink">
        The clipboard will be cleared in {left} seconds.
      </span>{" "}
      After that the words can no longer be pasted, so paste them somewhere safe
      first (a note or a document) or write them down.
    </>
  );
}

interface GeneratedWordsProps {
  info: WordsView;
  working: boolean;
  copyRound: number | null;
  savedTick: boolean;
  onRefresh: (slot: number) => void;
  onCopy: () => void;
  onStartOver: () => void;
  onSavedTickChange: (checked: boolean) => void;
  copyActions?: ReactNode;
  onConfirm: () => void;
  confirmActionsClass?: string;
  extraConfirmAction?: ReactNode;
}

export default function GeneratedWords({
  info,
  working,
  copyRound,
  savedTick,
  onRefresh,
  onCopy,
  onStartOver,
  onSavedTickChange,
  copyActions,
  onConfirm,
  confirmActionsClass = "nw-actions",
  extraConfirmAction,
}: GeneratedWordsProps) {
  return (
    <>
      <ol className="nw-words">
        {info.words.map((word, slot) => {
          const left = info.replacementsLeft[slot] ?? 0;
          return (
            <li key={slot} className="nw-word">
              <span className="nw-word-number">{slot + 1}</span>
              <span className="nw-word-text">{word}</span>
              <button
                type="button"
                className="nw-word-replace"
                onClick={() => onRefresh(slot)}
                disabled={working || left === 0}
                title={
                  left === 0
                    ? "No replacements left for this word"
                    : `Replace this word (${left} left)`
                }
                aria-label={`Replace word ${slot + 1}, ${left} replacements left`}
              >
                <RefreshCw size={14} aria-hidden="true" />
                <span>{left}</span>
              </button>
            </li>
          );
        })}
      </ol>

      <p className="nw-strength">
        About {info.entropyBits.toFixed(1)} bits of strength.
      </p>
      {info.weak && (
        <p className="nw-warning">
          This is a short set of words. More words are safer.
        </p>
      )}

      <div className="nw-copy">
        <div className="nw-actions">
          <button
            type="button"
            className="nw-button-secondary"
            onClick={onCopy}
            disabled={working}
          >
            <Copy size={14} aria-hidden="true" />
            Copy words
          </button>
          <button
            type="button"
            className="nw-button-secondary"
            onClick={onStartOver}
            disabled={working}
          >
            Start over
          </button>
          {copyActions}
        </div>
        <p className="nw-muted">
          Other programs can read the clipboard while the words are on it.
        </p>
        {copyRound !== null && (
          <div className="nw-copied" role="note">
            <p>
              <CopyCountdown key={copyRound} />
            </p>
          </div>
        )}
      </div>

      <label className="nw-check">
        <input
          type="checkbox"
          checked={savedTick}
          onChange={(event) => onSavedTickChange(event.target.checked)}
          disabled={working}
        />
        I have saved these words
      </label>

      <div className={confirmActionsClass}>
        <button
          type="button"
          className="nw-button-primary"
          onClick={onConfirm}
          disabled={!savedTick || working}
        >
          Continue
        </button>
        {extraConfirmAction}
      </div>
    </>
  );
}
