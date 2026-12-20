import NotesReveal from "./NotesReveal";
import { ClipboardFeedback } from "../shared/ClipboardFeedback";
import { Copy, RefreshCw } from "lucide-react";
import type { WordsView } from "./types";

interface GeneratedWordsProps {
  info: WordsView;
  working: boolean;
  copySerial: number | null;
  savedTick: boolean;
  onRefresh: (slot: number) => void;
  onCopy: () => void;
  onSavedTickChange: (checked: boolean) => void;
  onConfirm: () => void;
  confirmActionsClass?: string;
}

export default function GeneratedWords({
  info,
  working,
  copySerial,
  savedTick,
  onRefresh,
  onCopy,
  onSavedTickChange,
  onConfirm,
  confirmActionsClass = "nw-actions",
}: GeneratedWordsProps) {
  return (
    <NotesReveal>
      <div className="nw-generated-words">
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
          <NotesReveal>
            <p className="nw-warning">
              This is a short set of words. More words are safer.
            </p>
          </NotesReveal>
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
          </div>
          <p className="nw-muted">
            Other programs can read the clipboard while the words are on it.
          </p>
          <div className="nw-clipboard-reveal">
            <div>
              {copySerial !== null && (
                <ClipboardFeedback key={copySerial} serial={copySerial} />
              )}
            </div>
          </div>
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
        </div>
      </div>
    </NotesReveal>
  );
}
