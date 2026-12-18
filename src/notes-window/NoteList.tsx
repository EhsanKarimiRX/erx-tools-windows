import { useEffect, useLayoutEffect, useMemo, useRef, useState, type PointerEvent } from "react";
import { Pin, PinOff, Trash2 } from "lucide-react";
import { flushSync } from "react-dom";
import type { NoteListItem } from "./types";

interface Props {
  notes: NoteListItem[];
  selectedId: string | null;
  disabled: boolean;
  onOpen: (id: string) => void;
  onDelete: (id: string) => void;
  onPin: (id: string, pinned: boolean, anchor?: string, after?: boolean) => void;
}

interface DropTarget {
  id: string;
  after: boolean;
}

const PIN_HOLD_MS = 250;
const CLICK_SLOP = 5;
const OVERSCAN = 480;

// Includes the 4px gap. Keep these in sync with .nw-windowed line heights.
function listLayout(notes: NoteListItem[]) {
  const offsets = [0];
  let pins = 0;
  for (const note of notes) {
    offsets.push(offsets[offsets.length - 1] + (note.preview ? 80 : 60));
    if (note.pinned) pins++;
  }
  return { offsets, pins };
}

function rowAt(offsets: number[], y: number) {
  let lo = 0;
  let hi = offsets.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if (offsets[mid + 1] <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

export default function NoteList({ notes, selectedId, disabled, onOpen, onDelete, onPin }: Props) {
  const list = useRef<HTMLUListElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const [context, setContext] = useState<{ note: NoteListItem; x: number; y: number } | null>(null);
  const cancelGesture = useRef<(() => void) | null>(null);
  const [drop, setDrop] = useState<DropTarget | null>(null);
  const windowed = notes.length > 100;
  const { offsets, pins } = useMemo(() => listLayout(notes), [notes]);
  const [viewport, setViewport] = useState({ top: 0, height: 800 });
  const [focused, setFocused] = useState<string | null>(null);
  const [draggingPins, setDraggingPins] = useState(false);
  const focusIndex = useMemo(
    () => focused === null ? -1 : notes.findIndex(note => note.id === focused),
    [focused, notes],
  );

  useLayoutEffect(() => {
    if (!windowed) return;
    const element = list.current!;
    const measure = () => {
      const top = element.scrollTop;
      const height = element.clientHeight;
      if (height) setViewport({ top, height });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    element.addEventListener("scroll", measure);
    measure();
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, [windowed, notes]);

  const top = Math.min(viewport.top, offsets[notes.length] - viewport.height);
  const start = windowed && !draggingPins ? rowAt(offsets, top - OVERSCAN) : 0;
  const visibleEnd = rowAt(offsets, top + viewport.height + OVERSCAN) + 1;
  const end = windowed ? Math.min(notes.length, Math.max(draggingPins ? pins : 0, visibleEnd)) : notes.length;
  // Keep focus mounted. Only materialize every pinned target during a drag.
  const indices: number[] = [];
  if (focusIndex >= 0 && focusIndex < start) indices.push(focusIndex);
  for (let i = start; i < end; i++) indices.push(i);
  if (focusIndex >= end) indices.push(focusIndex);

  useEffect(() => {
    if (disabled) {
      setContext(null);
      cancelGesture.current?.();
    }
  }, [disabled]);

  useEffect(() => () => cancelGesture.current?.(), [notes]);

  useEffect(() => {
    if (!context) return;
    const popup = menu.current!;
    const dismiss = () => setContext(null);
    const outside = (event: Event) => {
      if (!popup.contains(event.target as Node)) dismiss();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") dismiss();
    };
    popup.querySelector("button")?.focus();
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    document.addEventListener("keydown", escape);
    window.addEventListener("resize", dismiss);
    window.addEventListener("blur", dismiss);
    window.addEventListener("scroll", dismiss, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      document.removeEventListener("keydown", escape);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("blur", dismiss);
      window.removeEventListener("scroll", dismiss, true);
    };
  }, [context]);

  function showMenu(note: NoteListItem, x: number, y: number) {
    if (disabled) return;
    setContext({
      note,
      x: Math.min(x, window.innerWidth - 164),
      y: Math.min(y, window.innerHeight - 56),
    });
  }

  function beginGesture(event: PointerEvent<HTMLLIElement>, note: NoteListItem) {
    const right = event.button === 2;
    const origin = event.target as Element;
    const openButton = origin.closest<HTMLButtonElement>(".nw-list-item-body");
    const deleteButton = origin.closest(".nw-list-delete");
    const canDrag = event.button === 0 && note.pinned && !deleteButton;
    if (disabled || !event.isPrimary || (!right && !canDrag)) return;
    event.preventDefault();
    cancelGesture.current?.();
    setContext(null);

    const row = event.currentTarget;
    const container = list.current!;
    const { pointerId, clientX: startX, clientY: startY } = event;
    const startScroll = container.scrollTop;
    const rect = row.getBoundingClientRect();
    let x = startX;
    let y = startY;
    let dragging = false;
    let moved = false;
    let frame = 0;
    let timer = 0;
    let target: DropTarget | null = null;
    let pins: NodeListOf<HTMLElement>;

    function update() {
      const bounds = container.getBoundingClientRect();
      const first = pins[0];
      const last = pins[pins.length - 1];
      const inside = x >= bounds.left && x <= bounds.right;
      const nearTop = y < bounds.top + 32;
      const nearBottom = y > bounds.bottom - 32;
      if (inside && nearTop && first.getBoundingClientRect().top < bounds.top) {
        container.scrollTop -= 9;
      } else if (inside && nearBottom && last.getBoundingClientRect().bottom > bounds.bottom) {
        container.scrollTop += 9;
      }

      // Move only the contents. The original row remains a stable hit target.
      const offset = Math.max(bounds.top - rect.top, Math.min(y - startY, bounds.bottom - rect.bottom));
      row.style.setProperty("--drag-y", (offset + container.scrollTop - startScroll) + "px");
      const hit = document.elementFromPoint(x, Math.max(bounds.top + 1, Math.min(y, bounds.bottom - 1)));
      let anchor = hit?.closest<HTMLElement>("[data-pin]");
      if (y <= first.getBoundingClientRect().top) anchor = first;
      if (y >= last.getBoundingClientRect().bottom) anchor = last;

      let next: DropTarget | null = null;
      if (inside && anchor?.dataset.pin && anchor !== row) {
        const box = anchor.getBoundingClientRect();
        next = { id: anchor.dataset.pin, after: y >= box.top + box.height / 2 };
      }
      if (next?.id !== target?.id || next?.after !== target?.after) {
        target = next;
        setDrop(next);
      }
    }

    function tick() {
      update();
      frame = requestAnimationFrame(tick);
    }

    function lift() {
      dragging = true;
      if (windowed) flushSync(() => setDraggingPins(true));
      pins = container.querySelectorAll<HTMLElement>("[data-pin]");
      row.classList.add("nw-dragging");
      tick();
    }

    function move(e: globalThis.PointerEvent) {
      if (e.pointerId !== pointerId) return;
      x = e.clientX;
      y = e.clientY;
      moved ||= Math.hypot(x - startX, y - startY) >= CLICK_SLOP;
    }

    function cancel() {
      window.clearTimeout(timer);
      cancelAnimationFrame(frame);
      row.removeEventListener("pointermove", move);
      row.removeEventListener("pointerup", finish);
      row.removeEventListener("pointercancel", cancel);
      row.removeEventListener("lostpointercapture", cancel);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape);
      if (row.hasPointerCapture(pointerId)) row.releasePointerCapture(pointerId);
      row.classList.remove("nw-dragging");
      row.style.removeProperty("--drag-y");
      cancelGesture.current = null;
      if (dragging) setDraggingPins(false);
      setDrop(null);
    }

    function escape(e: KeyboardEvent) {
      if (e.key === "Escape") cancel();
    }

    function finish(e: globalThis.PointerEvent) {
      if (e.pointerId !== pointerId) return;
      move(e);
      if (dragging) update();
      cancel();
      if (dragging) {
        if (target) onPin(note.id, true, target.id, target.after);
      } else if (!moved) {
        if (right) {
          showMenu(note, x, y);
        } else if (openButton?.contains(document.elementFromPoint(x, y))) {
          openButton.focus();
          onOpen(note.id);
        }
      }
    }

    cancelGesture.current = cancel;
    row.setPointerCapture(pointerId);
    row.addEventListener("pointermove", move);
    row.addEventListener("pointerup", finish);
    row.addEventListener("pointercancel", cancel);
    row.addEventListener("lostpointercapture", cancel);
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape);
    if (canDrag) timer = window.setTimeout(lift, PIN_HOLD_MS);
  }

  return (
    <>
      <ul className={windowed ? "nw-list nw-windowed" : "nw-list"} ref={list}>
        {indices.map((index, positionInView) => {
          const note = notes[index];
          const previousEnd = positionInView ? offsets[indices[positionInView - 1] + 1] : 0;
          const label = note.title.trim() || "(untitled)";
          const position = drop?.id === note.id ? (drop.after ? "after" : "before") : undefined;
          return (
            <li
              key={note.id}
              aria-posinset={index + 1}
              aria-setsize={notes.length}
              onFocus={() => setFocused(note.id)}
              onBlur={() => setFocused(null)}
              style={windowed ? {
                marginTop: offsets[index] - previousEnd,
                marginBottom: positionInView === indices.length - 1 ? offsets[notes.length] - offsets[index + 1] : 0,
              } : undefined}
              data-pin={note.pinned ? note.id : undefined}
              data-drop={position}
              onPointerDown={(event) => beginGesture(event, note)}
              onContextMenu={(event) => {
                // Use the app's menu opened on right-button release.
                event.preventDefault();
              }}
              onKeyDown={(event) => {
                if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
                event.preventDefault();
                const bounds = event.currentTarget.getBoundingClientRect();
                showMenu(note, bounds.left, bounds.top);
              }}
            >
              <div className={note.id === selectedId ? "nw-list-item selected" : "nw-list-item"}>
                {note.pinned && (
                  <button
                    type="button"
                    className="nw-pin-handle"
                    title="Hold the left mouse button to drag, or use Alt + Up / Down"
                    aria-label={`Reorder ${label}`}
                    aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
                    disabled={disabled}
                    onKeyDown={(event) => {
                      if (!event.altKey || !["ArrowUp", "ArrowDown"].includes(event.key)) return;
                      event.preventDefault();
                      const down = event.key === "ArrowDown";
                      const neighbor = notes[index + (down ? 1 : -1)];
                      if (neighbor?.pinned) onPin(note.id, true, neighbor.id, down);
                    }}
                  >
                    <Pin size={15} aria-hidden="true" />
                  </button>
                )}
                <button
                  type="button"
                  className="nw-list-item-body"
                  disabled={disabled}
                  onClick={() => void onOpen(note.id)}
                  aria-current={note.id === selectedId ? "true" : undefined}
                >
                  <span className="nw-list-title" dir="auto">
                    {label}
                  </span>
                  {note.preview !== null && note.preview !== "" && (
                    <span className="nw-list-preview" dir="auto">
                      {note.preview}
                    </span>
                  )}
                  <span className="nw-list-date">
                    {new Date(note.modified * 1000).toLocaleDateString()}
                  </span>
                </button>
                <button
                  type="button"
                  className="nw-list-delete"
                  onClick={() => void onDelete(note.id)}
                  disabled={disabled}
                  title="Delete note"
                  aria-label={`Delete ${label}`}
                >
                  <Trash2 size={14} aria-hidden="true" />
                </button>
              </div>
            </li>
          );
        })}
      </ul>
      {context && (
        <div className="nw-pin-menu" ref={menu} style={{ left: context.x, top: context.y }}>
          <button
            type="button"
            onClick={() => {
              setContext(null);
              onPin(context.note.id, !context.note.pinned);
            }}
          >
            {context.note.pinned ? <PinOff size={16} /> : <Pin size={16} />}
            {context.note.pinned ? "Unpin note" : "Pin note"}
          </button>
        </div>
      )}
    </>
  );
}
