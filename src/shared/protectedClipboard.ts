import { watchSelection } from "./ClipboardFeedback";
import { invoke } from "@tauri-apps/api/core";
import type { EditorView } from "prosemirror-view";
import { useLayoutEffect } from "react";
import "./protectedClipboard.css";

const editors = new WeakMap<Element, EditorView>();

export function registerClipboardEditor(view: EditorView) {
  editors.set(view.dom, view);
  return () => editors.delete(view.dom);
}

interface SelectionSnapshot {
  text: string;
  remove?: () => boolean;
}

function editorSelection(view: EditorView): SelectionSnapshot {
  const state = view.state;
  const { from, to } = state.selection;
  return {
    text: state.doc.textBetween(from, to, "\n"),
    remove() {
      if (view.isDestroyed || !view.editable || !view.hasFocus() || view.state !== state) return false;
      view.dispatch(state.tr.deleteSelection().scrollIntoView().setMeta("uiEvent", "cut"));
      return true;
    },
  };
}

function fieldSelection(field: HTMLInputElement | HTMLTextAreaElement): SelectionSnapshot | null {
  const { selectionStart: start, selectionEnd: end, value } = field;
  if (start === null || end === null || start === end) return null;
  return {
    text: value.slice(start, end),
    remove() {
      if (document.activeElement !== field || field.disabled || field.readOnly ||
          field.value !== value || field.selectionStart !== start || field.selectionEnd !== end) {
        return false;
      }
      field.setRangeText("", start, end, "start");
      field.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "deleteByCut" }));
      return true;
    },
  };
}

const wordLists = ".vt-words, .nw-words";

function includesWords(selection: Selection) {
  return Array.from(document.querySelectorAll(wordLists)).some((list) =>
    selection.rangeCount > 0 && selection.getRangeAt(0).intersectsNode(list)
  );
}

// Capture before WebView2 or ProseMirror can serialize a selection into the
// system clipboard. Only the protected Rust worker is allowed to write it.
export function useProtectedClipboard(scope: "notes" | "vault") {
  useLayoutEffect(() => {
    let pending = false;
    let disposed = false;
    let notice: HTMLElement | undefined;
    let timer: number | undefined;

    let stopWatching: (() => void) | undefined;
    function notify(message: string, serial?: number, kept = false) {
      stopWatching?.();
      if (disposed) return;
      window.clearTimeout(timer);
      notice?.remove();
      notice = document.createElement("div");
      notice.className = "protected-copy-notice";
      notice.setAttribute("role", "status");
      notice.textContent = message;
      (document.querySelector("dialog[open]") ?? document.body).append(notice);
      if (serial) {
        const element = notice;
        stopWatching = watchSelection(serial, (text, active) => {
          if (text === null) {
            element.remove();
            stopWatching?.();
          } else {
            element.setAttribute("aria-live", active ? "off" : "polite");
            element.textContent = kept && active ? text + " The original text was kept." : text;
          }
        });
      } else {
        timer = window.setTimeout(() => notice?.remove(), 3000);
      }
    }

    async function transfer(snapshot: SelectionSnapshot, cut: boolean, secret: boolean, context?: string) {
      if (pending || !snapshot.text) return;
      pending = true;
      try {
        const serial = await invoke<number>(secret ? "copy_passphrase_selection" : "notes_copy_text", { text: snapshot.text, context });
        if (disposed) return;
        if (cut && !snapshot.remove?.()) {
          notify("Copied. The original text was kept.", serial, true);
        } else {
          notify("Copied.", serial);
        }
      } catch {
        notify("Could not copy. Try again.");
      } finally {
        pending = false;
      }
    }

    function capture(event: Event, cut: boolean) {
      const target = event.target;
      const selection = document.getSelection();
      const field = target instanceof HTMLTextAreaElement || target instanceof HTMLInputElement;
      const viewer = target instanceof Element ? target.closest(".ProseMirror") : null;
      const words = !field && selection && includesWords(selection);
      if (scope === "vault" && !words && !(target instanceof HTMLTextAreaElement)) return;

      event.preventDefault();
      event.stopImmediatePropagation();
      if (words) {
        notify("Use Copy words to copy the passphrase.");
        return;
      }
      if (field) {
        // Preserve the browser's protection for masked Windows Hello enrollment.
        if (target.type === "password") return;
        const snapshot = fieldSelection(target);
        if (snapshot) void transfer(snapshot, cut, target instanceof HTMLTextAreaElement, target.dataset.clipboardContext);
        return;
      }
      if (viewer) {
        const view = editors.get(viewer);
        if (view && !view.isDestroyed) void transfer(editorSelection(view), cut, false);
        return;
      }
      if (selection && !selection.isCollapsed) {
        void transfer({ text: selection.toString() }, false, false);
      }
    }

    function clipboard(event: ClipboardEvent) {
      capture(event, event.type === "cut");
    }

    function shortcut(event: KeyboardEvent) {
      if (event.isComposing || event.altKey || event.metaKey) return;
      if (event.ctrlKey && !event.shiftKey) {
        if (event.code === "KeyC" || event.key === "Insert") capture(event, false);
        if (event.code === "KeyX") capture(event, true);
      } else if (event.shiftKey && !event.ctrlKey && event.key === "Delete") {
        capture(event, true);
      }
    }

    function blockDrag(event: DragEvent) {
      if (scope === "notes" || (event.target instanceof Element && event.target.closest(".vt"))) {
        event.preventDefault();
        event.stopImmediatePropagation();
      }
    }

    document.addEventListener("copy", clipboard, true);
    document.addEventListener("cut", clipboard, true);
    document.addEventListener("keydown", shortcut, true);
    document.addEventListener("dragstart", blockDrag, true);
    return () => {
      disposed = true;
      stopWatching?.();
      document.removeEventListener("copy", clipboard, true);
      document.removeEventListener("cut", clipboard, true);
      document.removeEventListener("keydown", shortcut, true);
      document.removeEventListener("dragstart", blockDrag, true);
      window.clearTimeout(timer);
      notice?.remove();
    };
  }, [scope]);
}
