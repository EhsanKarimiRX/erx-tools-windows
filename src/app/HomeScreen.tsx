import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { tools } from "../tools/registry";
import UpdateBadge from "./UpdateBadge";
import SettingsButton from "./SettingsButton";

const orderKey = "home.toolOrder";
const glowKey = "home.tileGlow";

function loadGlow() {
  try {
    return localStorage.getItem(glowKey) !== "false";
  } catch {
    return true;
  }
}

function trackGlow(grid: HTMLElement, pointer: { clientX: number; clientY: number }) {
  const tiles = grid.querySelectorAll<HTMLElement>(".tile");
  const bounds = Array.from(tiles, tile => tile.getBoundingClientRect());
  tiles.forEach((tile, index) => {
    tile.style.setProperty("--mx", pointer.clientX - bounds[index].left + "px");
    tile.style.setProperty("--my", pointer.clientY - bounds[index].top + "px");
  });
}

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
  return element?.closest<HTMLElement>(".tile-slot")?.dataset.tool;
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
  const [glow, setGlow] = useState(loadGlow);
  const grid = useRef<HTMLElement>(null);
  const pointer = useRef<{ clientX: number; clientY: number } | null>(null);
  const previousPositions = useRef(new Map<Element, DOMRect>());
  const [saveError, setSaveError] = useState("");
  const [drag, setDrag] = useState<{ source: string; target: string } | null>(null);
  const start = useRef<{
    x: number;
    y: number;
    button: HTMLButtonElement;
    timer: number;
  } | null>(null);
  const suppressClick = useRef(false);

  useLayoutEffect(() => {
    if (glow && grid.current && pointer.current) trackGlow(grid.current, pointer.current);
    const positions = previousPositions.current;
    for (const [tile, before] of positions) {
      const after = tile.getBoundingClientRect();
      const dx = before.left - after.left;
      const dy = before.top - after.top;
      if (dx || dy) {
        tile.animate(
          [{ translate: `${dx}px ${dy}px` }, { translate: "0 0" }],
          { duration: 240, easing: "cubic-bezier(.22,.61,.36,1)" },
        );
      }
    }
    positions.clear();
  }, [tiles, glow, drag]);

  useEffect(() => {
    const cancel = () => endDrag();
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") cancel();
    };
    window.addEventListener("blur", cancel);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape);
      window.clearTimeout(start.current?.timer);
    };
  }, []);

  function rememberPositions() {
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    grid.current?.querySelectorAll(".tile").forEach(tile => {
      previousPositions.current.set(tile, tile.getBoundingClientRect());
    });
  }

  function lift(button: HTMLButtonElement) {
    const slot = button.parentElement;
    const source = slot?.dataset.tool;
    if (!slot || !source) return;
    const rect = slot.getBoundingClientRect();
    button.style.setProperty("--lift-left", rect.left + "px");
    button.style.setProperty("--lift-top", rect.top + "px");
    button.style.setProperty("--lift-size", rect.width + "px");
    button.style.setProperty("--move-x", "0px");
    button.style.setProperty("--move-y", "0px");
    suppressClick.current = true;
    setDrag({ source, target: source });
  }

  // Hit testing uses stationary slots while the buttons slide between them.
  useLayoutEffect(() => {
    if (!drag || !grid.current) return;
    const slots = Array.from(grid.current.querySelectorAll<HTMLElement>(".tile-slot"));
    const from = slots.findIndex(slot => slot.dataset.tool === drag.source);
    const to = slots.findIndex(slot => slot.dataset.tool === drag.target);
    const rects = slots.map(slot => slot.getBoundingClientRect());
    slots.forEach((slot, index) => {
      let destination = index;
      if (from < index && index <= to) destination--;
      if (to <= index && index < from) destination++;
      slot.style.setProperty("--shift-x", rects[destination].left - rects[index].left + "px");
      slot.style.setProperty("--shift-y", rects[destination].top - rects[index].top + "px");
    });
  }, [drag]);

  function beginDrag(event: PointerEvent<HTMLButtonElement>) {
    if (!event.isPrimary || event.button !== 0 || start.current) return;
    suppressClick.current = false;
    const button = event.currentTarget;
    start.current = {
      x: event.clientX,
      y: event.clientY,
      button,
      timer: window.setTimeout(() => lift(button), 200),
    };
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function moveDrag(event: PointerEvent<HTMLButtonElement>, source: string) {
    if (!event.isPrimary || !start.current) return;
    const { x, y, timer, button } = start.current;
    const dx = event.clientX - x;
    const dy = event.clientY - y;
    if (!suppressClick.current) {
      if (Math.hypot(dx, dy) < 6) return;
      window.clearTimeout(timer);
      lift(button);
    }
    button.style.setProperty("--move-x", dx + "px");
    button.style.setProperty("--move-y", dy + "px");
    const target = tileAt(event);
    if (target && target !== drag?.target) setDrag({ source, target });
  }

  function endDrag() {
    if (!start.current) return;
    window.clearTimeout(start.current.timer);
    start.current = null;
    if (!suppressClick.current) return;
    rememberPositions();
    setDrag(null);
  }

  function drop(event: PointerEvent<HTMLButtonElement>, source: string) {
    if (!event.isPrimary || !start.current) return;
    const target = tileAt(event);
    endDrag();
    if (!suppressClick.current || pending || !target || target === source) return;
    const next = [...tiles];
    const from = next.findIndex(tool => tool.id === source);
    const to = next.findIndex(tool => tool.id === target);
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    saveOrder(next);
  }

  function saveOrder(next: typeof tiles) {
    setTiles(next);
    try {
      if (next.every((tool, index) => tool.id === tools[index].id)) {
        localStorage.removeItem(orderKey);
      } else {
        localStorage.setItem(orderKey, JSON.stringify(next.map(tool => tool.id)));
      }
      setSaveError("");
    } catch {
      setSaveError("Could not save the tile order.");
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
        {saveError && <p role="alert">{saveError}</p>}
        {failure && (
          <p role="alert">
            {failure === "enter"
              ? "Vault stayed closed because Windows could not confirm screen capture protection."
              : "Screen capture protection may still be active."}{" "}
            <button type="button" onClick={onRetry}>Restore normal capture</button>
          </p>
        )}
      </header>

      <main
        ref={grid}
        className={glow ? "tiles glow" : "tiles"}
        data-dragging={drag ? "true" : undefined}
        aria-label="Tools"
        onPointerMove={glow ? event => {
          pointer.current = { clientX: event.clientX, clientY: event.clientY };
          trackGlow(event.currentTarget, event);
        } : undefined}
      >
        {tiles.map((tool) => {
          const Icon = tool.icon;
          const isReady = tool.status === "ready";
          return (
            <div key={tool.id} data-tool={tool.id}
              className={drag?.target === tool.id ? "tile-slot drop-target" : "tile-slot"}>
              <button
                type="button"
                className={drag?.source === tool.id ? "tile dragging" : "tile"}
                onPointerDown={beginDrag}
                onPointerMove={event => moveDrag(event, tool.id)}
                onPointerUp={event => drop(event, tool.id)}
                onLostPointerCapture={endDrag}
                title={drag ? undefined :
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
            </div>
          );
        })}
      </main>

      <footer className="home-footer">
        {version !== null && <UpdateBadge version={version} />}
        <SettingsButton
          version={version}
          glow={glow}
          onGlowChange={enabled => {
            setGlow(enabled);
            try {
              localStorage.setItem(glowKey, String(enabled));
              setSaveError("");
            } catch {
              setSaveError("Could not save the tile glow setting.");
            }
          }}
          onReset={() => {
            rememberPositions();
            saveOrder([...tools]);
          }}
        />
      </footer>
    </div>
  );
}
