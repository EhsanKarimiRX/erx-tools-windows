import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { subscribeClipboard } from "./protectedPaste";
import "./clipboardFeedback.css";

type Status =
  | { state: "active"; seconds: number }
  | { state: "clearing" | "retrying" | "cleared" | "replaced" | "unavailable" };

function message(status: Status) {
  switch (status.state) {
    case "active": return "Copied.";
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

export function ClipboardFeedback({ serial, kind = "passphrase", placement = "inline", kept = false }: {
  serial: number;
  kind?: "passphrase" | "note";
  placement?: "inline" | "floating" | "toolbar";
  kept?: boolean;
}) {
  const [status, setStatus] = useState<Status | null>(null);
  useEffect(() => watch(serial, setStatus), [serial]);

  const active = status?.state === "active";
  const full = active && kind === "passphrase";
  const emphasis = full || status?.state === "retrying" || status?.state === "unavailable";
  const seconds = active ? status.seconds : 0;
  const remaining = `${seconds} ${seconds === 1 ? "second" : "seconds"}`;
  const announcement = active
    ? `Copied. ${kept ? "The original text was kept." : ""}`
    : status ? message(status) : "";

  return (
    <>
      <span className="clipboard-feedback-announcement" role="status">{announcement}</span>
      {status && (
        <span
          className={`clipboard-feedback clipboard-feedback--${placement}`}
          data-emphasis={emphasis}
          data-state={status.state}
        >
          {full ? (
            <>
              <strong>Copied.</strong>{" "}
              <span className="clipboard-feedback-countdown">Paste anywhere within {remaining}.</span>{" "}
              Your first paste in ERX Tools clears the clipboard early.
            </>
          ) : active ? (
            <>Copied. <span className="clipboard-feedback-time">{remaining} left.</span></>
          ) : message(status)}
          {active && kept && <> The original text was kept.</>}
        </span>
      )}
    </>
  );
}
