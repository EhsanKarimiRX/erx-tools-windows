import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

let latest = 0;
const subscribers = new Set<() => void>();

export function subscribeClipboard(refresh: () => void) {
  subscribers.add(refresh);
  return () => { subscribers.delete(refresh); };
}

function remember(serial: number) {
  if (Number.isSafeInteger(serial) && serial > latest) latest = serial;
}

// The serial is not proof of ownership. Rust rechecks the active plan and
// Windows marker, even if this window missed an update or responds late.
export function acknowledgePaste(serial: number) {
  if (serial) void invoke("protected_paste", { serial }).catch(() => undefined);
}

export function copyAtPaste(event: ClipboardEvent) {
  return event.isTrusted ? latest : 0;
}

// Install once per WebView, including windows opened after a protected copy.
export function installProtectedPaste() {
  const subscription = listen<number>("protected-copy", ({ payload }) => {
    remember(payload);
    for (const refresh of subscribers) refresh();
  });
  void subscription.then(() => invoke<number>("protected_paste")).then(remember).catch(() => undefined);

  function inserted(event: Event) {
    if (event instanceof InputEvent && event.isTrusted && event.inputType === "insertFromPaste") {
      acknowledgePaste(latest);
    }
  }
  document.addEventListener("input", inserted, true);
  if (import.meta.hot) import.meta.hot.dispose(() => {
    document.removeEventListener("input", inserted, true);
    void subscription.then((unlisten) => unlisten()).catch(() => undefined);
  });
}
