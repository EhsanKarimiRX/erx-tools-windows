import { useEffect, useRef, useState, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { tools } from "../tools/registry";
import UpdateBadge from "./UpdateBadge";
import SettingsButton from "./SettingsButton";

const orderKey = "home.toolOrder";

function loadTiles() {
  const remaining = new Map(tools.map(tool => [tool.id, tool]));
  const ordered: (typeof tools)[number][] = [];
  try {
    const ids: unknown = JSON.parse(localStorage.getItem(orderKey) ?? "[]");
    if (Array.isArray(ids)) {
      for (const id of ids) {
        const tool = remaining.get(id);
        if (tool) {
          ordered.push(tool);
          remaining.delete(id);
        }
      }
    }
  } catch {
    // Use registry order when storage is unavailable or invalid.
  }
  return [...ordered, ...remaining.values()];
}

function tileAt(event: PointerEvent<HTMLButtonElement>) {
  const element = document.elementFromPoint(event.clientX, event.clientY);
  return element?.closest<HTMLButtonElement>(".tile")?.dataset.tool;
}

interface AppInfo {
  name: string;
  version: string;
}

/** App home: header, the tile grid generated from the registry, and footer. */
export default function HomeScreen({
  onOpenTool,
  pending,
  failure,
  onRetry,
}: {
  onOpenTool: (toolId: string) => void;
  pending: boolean;
  failure: "enter" | "exit" | null;
  onRetry: () => void;
}) {
  const [version, setVersion] = useState<string | null>(null);
  const [tiles, setTiles] = useState(loadTiles);
  const [saveFailed, setSaveFailed] = useState(false);
  const [drag, setDrag] = useState<{ source: string; target?: string } | null>(null);
  const start = useRef<{ x: number; y: number } | null>(null);
  const suppressClick = useRef(false);

  function beginDrag(event: PointerEvent<HTMLButtonElement>) {
    if (!event.isPrimary || event.button !== 0) return;
    suppressClick.current = false;
    start.current = { x: event.clientX, y: event.clientY };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function moveDrag(event: PointerEvent<HTMLButtonElement>, source: string) {
    if (!event.isPrimary || !start.current) return;
    const distance = Math.hypot(event.clientX - start.current.x, event.clientY - start.current.y);
    if (!suppressClick.current && distance < 6) return;
    suppressClick.current = true;
    setDrag({ source, target: tileAt(event) });
  }

  function endDrag() {
    start.current = null;
    setDrag(null);
  }

  function drop(event: PointerEvent<HTMLButtonElement>, source: string) {
    if (!event.isPrimary || !start.current) return;
    endDrag();
    if (!suppressClick.current || pending) return;
    const target = tileAt(event);
    if (!target || target === source) return;
    const next = [...tiles];
    const from = next.findIndex(tool => tool.id === source);
    const to = next.findIndex(tool => tool.id === target);
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    setTiles(next);
    try {
      localStorage.setItem(orderKey, JSON.stringify(next.map(tool => tool.id)));
      setSaveFailed(false);
    } catch {
      setSaveFailed(true);
    }
  }
  // Secure Notes opens in its own hardened window, so the tile asks Rust to
  // show it instead of navigating the main window to an intermediate page.
  const [openingNotes, setOpeningNotes] = useState(false);

  function openNotesWindow() {
    if (openingNotes) return;
    setOpeningNotes(true);
    void invoke("notes_open_window")
      .catch(() => {
        /* Best effort: if the window cannot open there is nothing to show. */
      })
      .finally(() => setOpeningNotes(false));
  }

  useEffect(() => {
    // Fetch the version from Rust; also proves the frontend-to-Rust bridge.
    // In a plain browser (vite only) there is no bridge; footer stays hidden.
    let cancelled = false;
    invoke<AppInfo>("get_app_info")
      .then((info) => {
        if (!cancelled) setVersion(info.version);
      })
      .catch(() => {
        /* no Tauri bridge available (plain browser dev) */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <div className="home">
      <header className="home-header">
        <h1>ERX Tools</h1>
        <p className="home-subtitle">Fast, private, offline tools</p>
        {saveFailed && <p role="alert">Could not save the tile order.</p>}
        {failure && (
          <p role="alert">
            {failure === "enter"
              ? "Vault stayed closed because Windows could not confirm screen capture protection."
              : "Screen capture protection may still be active."}{" "}
            <button type="button" onClick={onRetry}>Restore normal capture</button>
          </p>
        )}
      </header>

      <main className="tiles" aria-label="Tools">
        {tiles.map((tool) => {
          const Icon = tool.icon;
          const isReady = tool.status === "ready";
          return (
            <button
              key={tool.id}
              type="button"
              data-tool={tool.id}
              className={drag?.source === tool.id ? "tile dragging" :
                drag?.target === tool.id ? "tile drop-target" : "tile"}
              onPointerDown={beginDrag}
              onPointerMove={event => moveDrag(event, tool.id)}
              onPointerUp={event => drop(event, tool.id)}
              onLostPointerCapture={endDrag}
              title={
                isReady
                  ? tool.description
                  : `${tool.description} (coming soon)`
              }
              disabled={pending || !isReady || (tool.id === "notes" && openingNotes)}
              onClick={(event) => {
                if (event.detail > 0 && suppressClick.current) return;
                if (tool.id === "notes") {
                  openNotesWindow();
                } else {
                  onOpenTool(tool.id);
                }
              }}
            >
              <Icon size={48} strokeWidth={1.5} aria-hidden="true" />
              <span className="tile-name">{tool.name}</span>
              {!isReady && <span className="tile-badge">Coming soon</span>}
            </button>
          );
        })}
      </main>

      <footer className="home-footer">
        {version !== null && <UpdateBadge version={version} />}
        <SettingsButton version={version} />
      </footer>
    </div>
  );
}
