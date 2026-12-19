import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { subscribeClipboard } from "./protectedPaste";

type Status =
  | { state: "active"; seconds: number }
  | { state: "clearing" | "retrying" | "cleared" | "replaced" | "unavailable" };

function message(status: Status) {
  switch (status.state) {
    case "active": return `Copied. ${status.seconds}s left.`;
    case "clearing": return "Clearing clipboard…";
    case "retrying": return "Clear failed. Retrying…";
    case "cleared": return "Clipboard cleared.";
    case "replaced": return "Clipboard changed.";
    case "unavailable": return "Clipboard status unavailable.";
  }
}

// The timer only requests a fresh Rust snapshot. A missed event or a sleeping
// WebView must never turn elapsed time into a successful clear notification.
function watch(serial: number, update: (status: Status | null) => void) {
  let generation = 0;
  let timer: number | undefined;
  let finished = false;
  async function refresh() {
    if (finished) return;
    window.clearTimeout(timer);
    const request = ++generation;
    const status = await invoke<Status>("protected_clipboard_status", { serial })
      .catch((): Status => ({ state: "unavailable" }));
    if (request !== generation) return;
    update(status);
    if (status.state === "cleared" || status.state === "replaced") {
      stop();
      timer = window.setTimeout(() => update(null), 3000);
    } else {
      timer = window.setTimeout(refresh, 1000);
    }
  }
  const unsubscribe = subscribeClipboard(refresh);
  window.addEventListener("focus", refresh);
  void refresh();
  function stop() {
    finished = true;
    generation++;
    window.clearTimeout(timer);
    window.removeEventListener("focus", refresh);
    unsubscribe();
  }
  return stop;
}

export function watchSelection(serial: number, show: (text: string | null, active: boolean) => void) {
  return watch(serial, (status) => show(status && message(status), status?.state === "active"));
}

export function ClipboardFeedback({ serial, layout }: {
  serial: number;
  layout: "vt" | "nw" | "note";
}) {
  const [status, setStatus] = useState<Status | null>(null);
  useEffect(() => watch(serial, setStatus), [serial]);
  if (!status) return null;
  const live = status.state === "active" ? "off" : "polite";
  if (layout === "note") {
    return <span className="nw-popup" aria-live={live}>{message(status)}</span>;
  }
  return (
    <div className={`${layout}-copied`} role="note" aria-live={live}>
      <p>
        {status.state === "active" ? (
          <>
            <strong>Copied.</strong>{" "}
            <span className={`${layout}-blink`}>
              Paste anywhere within {status.seconds} {status.seconds === 1 ? "second" : "seconds"}.
            </span>{" "}
            Your first paste in ERX Tools clears the clipboard early.
          </>
        ) : message(status)}
      </p>
    </div>
  );
}
