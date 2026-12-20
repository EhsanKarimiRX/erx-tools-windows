import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import Banner from "./Banner";
import type { BannerVariant } from "./Banner";
import InfoNote from "./InfoNote";
import SectionCard from "./SectionCard";
import WarnNote from "./WarnNote";
import type { AwakeStatus, DisableResponse, PendingAutoOff, PowerSnapshot, StatusResponse } from "./types";
import { TIMER_CHOICES } from "./types";

/** Turns anything thrown by invoke into a short display string. */
function errorText(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

/** One banner in the area above the toggle. Auto-off and error banners
 * stay until dismissed (the spec's "persistent until dismissed"). */
interface BannerEntry {
  id: number;
  variant: BannerVariant;
  message: string;
  untilEnabled?: boolean;
}

/** Local drawer state. While Awake is OFF these are pending choices sent
 * with enable; while ON every change calls awake_set_options right away. */
interface DrawerOptions {
  keepScreenOn: boolean;
  /** 0 = never (stay on until turned off). */
  timerHours: number;
}

function formatRemaining(endsAtUnix: number, nowUnix: number): string {
  const totalMinutes = Math.max(0, Math.ceil((endsAtUnix - nowUnix) / 60));
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours === 0) return `Turns off in ${minutes} min`;
  return `Turns off in ${hours} h ${minutes} min`;
}

function timeoutText(seconds: number | null | undefined) {
  if (seconds == null) return "Unavailable";
  if (seconds === 0) return "Never";
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return [minutes && `${minutes} min`, rest && `${rest} sec`].filter(Boolean).join(" ");
}

function PowerTable({ power }: { power: PowerSnapshot | null }) {
  const active = power?.pluggedIn == null ? null : power.pluggedIn ? "ac" : "dc";
  const sources = ["ac", "dc"] as const;
  const rows = [["display", "Screen off"], ["sleep", "Sleep"], ["hibernate", "Hibernate"]] as const;
  return (
    <div className="sm-power">
      <div className="sm-power-plan">
        <span>{power?.planName ?? "Windows power plan"}</span>
        <span>{!power ? "Readings unavailable" : active === null ? "Power source unknown" :
          active === "ac" ? "Plugged in" : "On battery"}</span>
      </div>
      <table aria-label="Current Windows power timeouts">
        <thead>
          <tr>
            <th scope="col">Timeout</th>
            {sources.map(source => (
              <th scope="col" key={source} data-active={source === active}>
                {source === "ac" ? "Plugged in" : "Battery"}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map(([setting, label]) => (
            <tr key={setting}>
              <th scope="row">{label}</th>
              {sources.map(source => {
                const key = `${setting}_${source}` as const;
                const current = power?.current[key];
                const original = power?.originals?.[key];
                return (
                  <td key={source} data-active={source === active}>
                    {timeoutText(current)}
                    {original != null && original !== current && (
                      <small>Was {timeoutText(original)}</small>
                    )}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export default function AwakeSection() {
  const [status, setStatus] = useState<AwakeStatus | null>(null);
  const [power, setPower] = useState<PowerSnapshot | null>(null);
  const requestId = useRef(0);
  const [banners, setBanners] = useState<BannerEntry[]>([]);
  const [options, setOptions] = useState<DrawerOptions>({ keepScreenOn: true, timerHours: 0 });
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [closeDialogOpen, setCloseDialogOpen] = useState(false);
  const [nowUnix, setNowUnix] = useState(() => Math.floor(Date.now() / 1000));

  const nextBannerId = useRef(1);
  const resumedShownRef = useRef(false);

  const addBanner = useCallback((variant: BannerVariant, message: string, untilEnabled = false) => {
    setBanners((current) => {
      // Same message twice (event + status poll) shows once.
      if (current.some((entry) => entry.message === message)) return current;
      return [...current, { id: nextBannerId.current++, variant, message, untilEnabled }];
    });
  }, []);

  const refresh = useCallback(async () => {
    const id = ++requestId.current;
    try {
      const response = await invoke<StatusResponse>("awake_get_status");
      if (response.pendingAutoOff) addBanner("warning", response.pendingAutoOff.message);
      if (id !== requestId.current) return;
      if (response.status.state === "on") {
        setBanners(current => current.some(entry => entry.untilEnabled)
          ? current.filter(entry => !entry.untilEnabled) : current);
      }
      setPower(response.power);
      setNowUnix(Math.floor(Date.now() / 1000));
      setStatus(response.status);
      if (response.status.state === "on" && response.status.resumedFromPreviousSession) {
        if (!resumedShownRef.current) {
          resumedShownRef.current = true;
          addBanner("info", "Awake was left on from an earlier session.");
        }
      } else {
        resumedShownRef.current = false;
      }
    } catch (error) {
      if (id !== requestId.current) return;
      setPower(null);
      addBanner("error", errorText(error));
    }
  }, [addBanner]);

  // First status, and a fresh one whenever the window regains focus (R4).
  useEffect(() => {
    void refresh();
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    const poll = window.setInterval(() => {
      if (!document.hidden) void refresh();
    }, 5000);
    return () => {
      window.clearInterval(poll);
      window.removeEventListener("focus", onFocus);
    };
  }, [refresh]);

  // Backend events (R4/R7): status changes, auto-off, close request.
  useEffect(() => {
    const unlistens: Array<() => void> = [];
    let cancelled = false;
    const track = (promise: Promise<() => void>) => {
      void promise.then((unlisten) => {
        if (cancelled) unlisten();
        else unlistens.push(unlisten);
      });
    };
    track(listen<AwakeStatus>("awake://changed", () => void refresh()));
    track(
      listen<PendingAutoOff>("awake://auto-off", (event) => {
        addBanner("warning", event.payload.message);
      }),
    );
    track(listen<null>("awake://close-requested", () => setCloseDialogOpen(true)));
    return () => {
      cancelled = true;
      unlistens.forEach((unlisten) => unlisten());
    };
  }, [addBanner, refresh]);

  // Ticking clock for the countdown (minute precision is enough).
  const timerEndsAt = status?.state === "on" ? status.endsAtUnix : null;

  // While Awake is ON the drawer mirrors the backend (a resumed session may
  // have different options than the local defaults). While OFF the local
  // choices are the pending ones sent with enable.
  useEffect(() => {
    if (status?.state !== "on") return;
    let timerHours = 0;
    if (status.endsAtUnix !== null) {
      const remainingHours = (status.endsAtUnix - Math.floor(Date.now() / 1000)) / 3600;
      timerHours = TIMER_CHOICES.find(choice => choice.hours >= Math.max(1, remainingHours))?.hours ?? 4;
    }
    setOptions((current) =>
      current.keepScreenOn === status.keepScreenOn && current.timerHours === timerHours
        ? current
        : { keepScreenOn: status.keepScreenOn, timerHours },
    );
  }, [status]);

  const toggle = useCallback(async () => {
    if (status === null || busy) return;
    setBusy(true);
    try {
      if (status.state === "on") {
        const response = await invoke<DisableResponse>("awake_disable");

        const report = response.report;
        if (report.failed.length > 0) {
          addBanner("error", report.failed.join(" "));
        } else if (report.schemeGone) {
          addBanner(
            "warning",
            "The Windows power plan Awake was using no longer exists. Nothing needed restoring.",
          );
        } else if (report.restored > 0 || report.kept > 0) {
          const kept =
            report.kept > 0
              ? ` ${report.kept} change${report.kept === 1 ? "" : "s"} you made yourself ${report.kept === 1 ? "was" : "were"} kept.`
              : "";
          addBanner(
            "info",
            `Awake is off. ${report.restored} setting${report.restored === 1 ? "" : "s"} restored.${kept}`,
            true,
          );
        }
      } else {
        const endsAtUnix =
          options.timerHours > 0
            ? Math.floor(Date.now() / 1000) + options.timerHours * 3600
            : null;
        await invoke<AwakeStatus>("awake_enable", {
          options: { keepScreenOn: options.keepScreenOn, endsAtUnix },
        });
      }
    } catch (error) {
      addBanner("error", errorText(error));
    } finally {
      await refresh();
      setBusy(false);
    }
  }, [status, busy, options, addBanner, refresh]);

  /** Drawer changes apply instantly while ON (R5), are pending while OFF.
   * A timer change restarts the countdown; changing only the screen
   * checkbox preserves the timer that is already running. */
  const applyOptions = useCallback(
    async (next: DrawerOptions) => {
      if (busy) return;
      setOptions(next);
      if (status?.state !== "on") return;
      setBusy(true);
      try {
        let endsAtUnix: number | null;
        if (next.timerHours !== options.timerHours) {
          endsAtUnix =
            next.timerHours > 0 ? Math.floor(Date.now() / 1000) + next.timerHours * 3600 : null;
        } else {
          endsAtUnix = status.endsAtUnix;
        }
        await invoke<AwakeStatus>("awake_set_options", {
          options: { keepScreenOn: next.keepScreenOn, endsAtUnix },
        });
      } catch (error) {
        addBanner("error", errorText(error));
      } finally {
        await refresh();
        setBusy(false);
      }
    },
    [status, options, busy, addBanner, refresh],
  );

  const chooseOnExit = useCallback(async (choice: "restore_and_close" | "keep_and_close" | "cancel") => {
    setCloseDialogOpen(false);
    if (choice === "cancel") return;
    try {
      await invoke("awake_exit", { choice });
      // The app exits; nothing to render afterwards.
    } catch {
      // The window may already be gone; nothing sensible to show.
    }
  }, []);

  const isOn = status?.state === "on";

  return (
    <SectionCard
      title="Awake"
      subtitle="Keeps this PC from sleeping and the screen from turning off — for long runs."
    >
      {banners.length > 0 && (
        <div className="sm-banners">
          {banners.map((banner) => (
            <Banner
              key={banner.id}
              variant={banner.variant}
              message={banner.message}
              onDismiss={() =>
                setBanners((current) => current.filter((entry) => entry.id !== banner.id))
              }
            />
          ))}
        </div>
      )}

      <div className="sm-awake-toggle-row">
        <button
          type="button"
          role="switch"
          aria-label="Keep PC awake"
          aria-checked={isOn}
          className={`sm-switch ${isOn ? "sm-switch-on" : ""}`}
          onClick={() => void toggle()}
          disabled={status === null || busy}
        >
          <span className="sm-switch-knob" />
        </button>
        <span className="sm-awake-toggle-label">Keep PC awake</span>
        <span className="sm-awake-status" role="status">
          {busy ? "Updating…" : !status ? "Checking…" : !power ? "Unverified" : isOn ? "On" : "Off"}
          {isOn && timerEndsAt !== null && ` · ${formatRemaining(timerEndsAt, nowUnix)}`}
        </span>
      </div>

      <PowerTable power={power} />

      {isOn && (
        <WarnNote>
          You can close ERX Tools and Awake will stay on. Open ERX Tools later to turn Awake
          off and restore your original settings.
        </WarnNote>
      )}

      <div className="sm-awake-options">
        <button
          type="button"
          className="sm-awake-options-toggle"
          onClick={() => setOptionsOpen((open) => !open)}
          aria-expanded={optionsOpen}
        >
          {optionsOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
          Options
        </button>
        {optionsOpen && (
          <div className="sm-awake-options-body">
            <label className="sm-awake-check">
              <input
                type="checkbox"
                disabled={busy}
                checked={!options.keepScreenOn}
                onChange={(event) =>
                  void applyOptions({ ...options, keepScreenOn: !event.target.checked })
                }
              />
              <span>Let the screen turn off normally</span>
            </label>
            <p className="sm-note-info">
              By default Awake also keeps the screen on, because some runs (for example image
              processing) need it. Tick this if you only want to stop the PC from sleeping.
            </p>
            <label className="sm-awake-select">
              <span>Turn Awake off automatically</span>
              <select
                disabled={busy}
                value={options.timerHours}
                onChange={(event) =>
                  void applyOptions({ ...options, timerHours: Number(event.target.value) })
                }
              >
                {TIMER_CHOICES.map((choice) => (
                  <option key={choice.hours} value={choice.hours}>
                    {choice.label}
                  </option>
                ))}
              </select>
            </label>
            <p className="sm-note-info">The timer only runs while ERX Tools is open.</p>
          </div>
        )}
      </div>

      <InfoNote>
        Windows timeouts refresh every 5 seconds. Turning Awake off restores the previous
        values and keeps any manual changes.
      </InfoNote>
      <InfoNote>
        Awake only blocks automatic sleep and screen-off. Clicking Sleep or shutting down still
        works, and closing a laptop lid follows your Windows lid setting.
      </InfoNote>

      {closeDialogOpen && (
        <div className="sm-dialog-overlay">
          <div className="sm-dialog" role="dialog" aria-modal="true" aria-labelledby="sm-awake-dialog-title">
            <h3 id="sm-awake-dialog-title" className="sm-dialog-title">
              Awake is still on
            </h3>
            <p className="sm-dialog-text">
              Awake is keeping this PC awake. What should happen?
            </p>
            {status?.state === "on" && status.endsAtUnix !== null && (
              <p className="sm-dialog-text">
                Note: the timer only runs while ERX Tools is open.
              </p>
            )}
            <div className="sm-dialog-buttons">
              <button
                type="button"
                className="button-primary"
                onClick={() => void chooseOnExit("restore_and_close")}
              >
                Restore settings and close
              </button>
              <button
                type="button"
                className="sm-dialog-button"
                onClick={() => void chooseOnExit("keep_and_close")}
              >
                Keep Awake on and close
              </button>
              <button
                type="button"
                className="sm-dialog-button"
                onClick={() => void chooseOnExit("cancel")}
              >
                Cancel
              </button>
            </div>
          </div>
        </div>
      )}
    </SectionCard>
  );
}
