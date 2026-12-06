import {
  useLayoutEffect,
  useRef,
  type KeyboardEventHandler,
  type ReactNode,
} from "react";

interface NotesDialogProps {
  titleId: string;
  onKeyDown: KeyboardEventHandler<HTMLDialogElement>;
  children: ReactNode;
}

export default function NotesDialog({
  titleId,
  onKeyDown,
  children,
}: NotesDialogProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useLayoutEffect(() => {
    const dialog = dialogRef.current;
    if (dialog === null) return;
    dialog.showModal();

    // Wrap before Tab can reach WebView chrome, including when a busy step
    // disables the focused control and the event starts outside the dialog.
    const keepTabInside = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || event.ctrlKey || event.altKey || event.metaKey) {
        return;
      }

      const controls = Array.from(
        dialog.querySelectorAll<HTMLElement>("button, input, select, textarea"),
      ).filter((control) => !control.matches(":disabled") && control.tabIndex >= 0);
      const focused = document.activeElement;
      const first = controls[0];
      const last = controls[controls.length - 1];
      const edge = event.shiftKey ? first : last;

      if (focused === edge || !controls.some((control) => control === focused)) {
        event.preventDefault();
        (event.shiftKey ? last : first)?.focus();
      }
    };

    document.addEventListener("keydown", keepTabInside);
    return () => {
      document.removeEventListener("keydown", keepTabInside);
      dialog.close();
    };
  }, []);

  return (
    <dialog
      ref={dialogRef}
      className="nw-dialog"
      aria-labelledby={titleId}
      onKeyDown={onKeyDown}
      onCancel={(event) => event.preventDefault()}
    >
      {children}
    </dialog>
  );
}
