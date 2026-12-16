import { useEffect, useId, useRef } from "react";
import { customInk } from "./editorDocument";
import { Bold, Italic, Underline, Strikethrough, Highlighter, Droplet, TextSelect, ALargeSmall, Palette, Ban } from "lucide-react";
import { toggleMark } from "prosemirror-commands";
import { AllSelection, type EditorState } from "prosemirror-state";
import type { EditorView } from "prosemirror-view";
import { inks, sizes } from "./types";

const toggles = [
  { name: "bold", label: "Bold", Icon: Bold },
  { name: "italic", label: "Italic", Icon: Italic },
  { name: "underline", label: "Underline", Icon: Underline },
  { name: "strike", label: "Strikethrough", Icon: Strikethrough },
] as const;

// A collapsed color selection targets the word at the caret, including Persian ZWNJ.
function wordRange(state: EditorState) {
  const { $from, from, to } = state.selection;
  if (from !== to || !$from.depth) return { from, to };
  const words = /[\p{L}\p{N}\p{M}_\u200c\u200d]+/gu;
  for (const match of $from.parent.textContent.matchAll(words)) {
    const start = $from.start() + match.index!;
    const end = start + match[0].length;
    if (start > from) break;
    if (from <= end) return { from: start, to: end };
  }
  return { from, to };
}

type PickerName = "size" | "color" | "highlight";
const pickers = {
  size: { label: "Size", Icon: ALargeSmall },
  color: { label: "Text color", Icon: Droplet },
  highlight: { label: "Highlighter", Icon: Highlighter },
};

function FormatPicker({ name, value, disabled, apply }: {
  name: PickerName;
  value: string | number;
  disabled: boolean;
  apply: (name: PickerName, value: string) => void;
}) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const custom = useRef<HTMLInputElement>(null);
  const { label, Icon } = pickers[name];

  function choose(next: string) {
    panel.current?.hidePopover();
    if (!disabled) apply(name, next);
  }

  useEffect(() => {
    const input = custom.current;
    if (!input) return;
    // Commit once when the native picker confirms, not on every preview.
    const commit = () => choose(input.value);
    input.addEventListener("change", commit);
    return () => input.removeEventListener("change", commit);
  });

  useEffect(() => {
    if (disabled) panel.current?.hidePopover();
  }, [disabled]);

  return (
    <>
      <button ref={trigger} type="button" className="nw-toolbar-btn" title={label}
        aria-label={label} disabled={disabled} popoverTarget={id}
        onMouseDown={event => event.preventDefault()}>
        <Icon size={16} aria-hidden="true" />
      </button>
      <div id={id} ref={panel} popover="auto" role="group" aria-label={label}
        className="nw-picker" onToggle={event => {
          const menu = event.currentTarget;
          if (!menu.matches(":popover-open")) return;
          const rect = trigger.current!.getBoundingClientRect();
          menu.classList.toggle("nw-picker-compact", rect.top < 92);
          menu.style.maxHeight = Math.max(44, rect.top - 12) + "px";
          const center = rect.left + (rect.width - menu.offsetWidth) / 2;
          menu.style.left = Math.max(6, Math.min(center, innerWidth - menu.offsetWidth - 6)) + "px";
          menu.style.bottom = innerHeight - rect.top + 6 + "px";
        }}>
        {name === "size" ? (
          ["", ...sizes.map(String)].map(size => (
            <button key={size} type="button" aria-pressed={String(value) === size}
              onClick={() => choose(size)}>{size ? size + " px" : "Auto"}</button>
          ))
        ) : (
          <>
            <button type="button" aria-label="Clear" title="Clear" onClick={() => choose("")}>
              <Ban size={16} />
            </button>
            {inks.map(ink => (
              <button key={ink} type="button" aria-label={ink} aria-pressed={value === ink}
                onClick={() => choose(ink)}>
                <span className="nw-swatch" data-color={name === "color" ? ink : undefined}
                  data-highlight={name === "highlight" ? ink : undefined} />
              </button>
            ))}
            <button type="button" aria-label="Custom color" title="Custom color"
              aria-pressed={customInk(value)} onClick={() => {
                const input = custom.current!;
                input.value = customInk(value) ? value : "#0088ff";
                input.click();
              }}>
              <Palette size={17} />
            </button>
            <input hidden ref={custom} type="color" />
          </>
        )}
      </div>
    </>
  );
}

interface Props {
  view: EditorView;
  state: EditorState;
  disabled: boolean;
}

export default function TextTools({ view, state, disabled }: Props) {
  const { from, to, $from, empty } = state.selection;
  const active = state.storedMarks ?? $from.marks();
  function valueOf(name: string) {
    const type = state.schema.marks[name];
    if (empty) return type.isInSet(active)?.attrs.value ?? "";
    let value: string | number | undefined;
    state.doc.nodesBetween(from, to, node => {
      if (value === "mixed") return false;
      if (!node.isText) return true;
      const next = type.isInSet(node.marks)?.attrs.value ?? "";
      value = value === undefined || value === next ? next : "mixed";
    });
    return value ?? "";
  }

  function apply(name: PickerName, value: string) {
    const range = name === "size" ? state.selection : wordRange(state);
    const type = state.schema.marks[name];
    const mark = type.create({ value: name === "size" ? Number(value) : value });
    const tr = state.tr;
    if (range.from === range.to) {
      if (value) tr.addStoredMark(mark);
      else tr.removeStoredMark(type);
    } else if (value) {
      tr.addMark(range.from, range.to, mark);
    } else {
      tr.removeMark(range.from, range.to, type);
    }
    view.dispatch(tr);
    view.focus();
  }

  return (
    <div className="nw-format nw-text-tools" role="group" aria-label="Word formatting">
      <FormatPicker name="size" value={valueOf("size")} disabled={disabled} apply={apply} />
      {toggles.map(({ name, label, Icon }) => {
        const type = state.schema.marks[name];
        const pressed = empty ? !!type.isInSet(active) : state.doc.rangeHasMark(from, to, type);
        return (
          <button key={name} type="button" className="nw-toolbar-btn" disabled={disabled}
            title={label} aria-label={label} aria-pressed={pressed}
            onMouseDown={event => event.preventDefault()} onClick={() => {
              toggleMark(type)(state, view.dispatch);
              view.focus();
            }}>
            <Icon size={16} aria-hidden="true" />
          </button>
        );
      })}
      <FormatPicker name="color" value={valueOf("color")} disabled={disabled} apply={apply} />
      <FormatPicker name="highlight" value={valueOf("highlight")} disabled={disabled} apply={apply} />
      <button type="button" className="nw-toolbar-btn" title="Select all text" aria-label="Select all text"
        disabled={disabled} onMouseDown={event => event.preventDefault()} onClick={() => {
          view.dispatch(state.tr.setSelection(new AllSelection(state.doc)));
          view.focus();
        }}>
        <TextSelect size={16} aria-hidden="true" />
      </button>
    </div>
  );
}
