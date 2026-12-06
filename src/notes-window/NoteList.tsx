import { useEffect, useRef, useState, type PointerEvent } from "react";
import { Pin, PinOff, Trash2 } from "lucide-react";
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

export default function NoteList({ notes, selectedId, disabled, onOpen, onDelete, onPin }: Props) {
  const list = useRef<HTMLUListElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const [context, setContext] = useState<{ note: NoteListItem; x: number; y: number } | null>(null);
  const cancelGesture = useRef<(() => void) | null>(null);
  const [drop, setDrop] = useState<DropTarget | null>(null);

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
    const pins = container.querySelectorAll<HTMLElement>("[data-pin]");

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
      <ul className="nw-list" ref={list}>
        {notes.map((note, index) => {
          const label = note.title.trim() || "(untitled)";
          const position = drop?.id === note.id ? (drop.after ? "after" : "before") : undefined;
          return (
            <li
              key={note.id}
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
