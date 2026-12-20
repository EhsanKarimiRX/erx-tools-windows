import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import Banner from "./Banner";
import type { BannerVariant } from "./Banner";
import Collapsible from "./Collapsible";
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
                const currentText = timeoutText(current);
                const previousText =
                  original != null && original !== current ? `Was ${timeoutText(original)}` : null;
                return (
                  <td
                    key={source}
                    data-active={source === active}
                    title={previousText ? `${currentText} ${previousText}` : currentText}
                  >
                    {currentText}
                    {previousText && <small> {previousText}</small>}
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
  // Keep the last report mounted so it can fade out before its row collapses.
  const [reportMessage, setReportMessage] = useState("");
  const [reportOpen, setReportOpen] = useState(false);
  const [banners, setBanners] = useState<BannerEntry[]>([]);
  const [options, setOptions] = useState<DrawerOptions>({ keepScreenOn: true, timerHours: 0 });
  const [optionsOpen, setOptionsOpen] = useState(false);
  const optionsId = useId();
  const [busy, setBusy] = useState(false);
  const [nowUnix, setNowUnix] = useState(() => Math.floor(Date.now() / 1000));

  const nextBannerId = useRef(1);
  const resumedShownRef = useRef(false);

  const addBanner = useCallback((variant: BannerVariant, message: string) => {
    setBanners((current) => {
      // Same message twice (event + status poll) shows once.
      if (current.some((entry) => entry.message === message)) return current;
      return [...current, { id: nextBannerId.current++, variant, message }];
    });
  }, []);

  const refresh = useCallback(async () => {
    const id = ++requestId.current;
    try {
      const response = await invoke<StatusResponse>("awake_get_status");
      if (response.pendingAutoOff) addBanner("warning", response.pendingAutoOff.message);
      if (id !== requestId.current) return;
      if (response.status.state === "on") {
        setReportOpen(false);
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

  // Refresh after status changes and surface automatic shutdowns.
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
          setReportMessage(
            `Awake is off. ${report.restored} setting${report.restored === 1 ? "" : "s"} restored.${kept}`,
          );
          setReportOpen(true);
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

      <Collapsible open={reportOpen} notice>
        {reportMessage && (
          <Banner variant="info" message={reportMessage} onDismiss={() => setReportOpen(false)} />
        )}
      </Collapsible>

      <div className="sm-awake-toggle-row">
        <button
          type="button"
          role="switch"
          aria-label="Keep PC awake"
          aria-checked={isOn}
          className={`sm-switch ${isOn ? "sm-switch-on" : ""}`}
          onClick={() => void toggle()}
          disabled={status === null || busy}
          data-checking={status === null}
        >
          <span className="sm-switch-knob" />
        </button>
        <span className="sm-awake-toggle-label">Keep PC awake</span>
        <span className="sm-awake-status" role="status">
          {!status ? "Checking…" : !power ? "Unverified" : isOn ? "On" : "Off"}
          {isOn && timerEndsAt !== null && ` · ${formatRemaining(timerEndsAt, nowUnix)}`}
        </span>
      </div>

      <PowerTable power={power} />

      <Collapsible open={isOn} notice>
        <WarnNote>
          Awake stays on when you close ERX Tools. Turn it off here to restore your settings.
        </WarnNote>
      </Collapsible>

      <div className="sm-awake-options">
        <button
          type="button"
          className="sm-awake-options-toggle"
          onClick={() => setOptionsOpen((open) => !open)}
          aria-expanded={optionsOpen}
          aria-controls={optionsId}
        >
          {optionsOpen ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
          Options
        </button>
        <Collapsible open={optionsOpen} id={optionsId}>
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
            <p className="sm-note-info">If the timer expires while ERX Tools is closed, settings are restored the next time it opens.</p>
          </div>
        </Collapsible>
      </div>

      <InfoNote>
        Windows timeouts refresh every 5 seconds. Turning Awake off restores the previous
        values and keeps any manual changes.
      </InfoNote>
      <InfoNote>
        Awake only blocks automatic sleep and screen-off. Clicking Sleep or shutting down still
        works, and closing a laptop lid follows your Windows lid setting.
      </InfoNote>
    </SectionCard>
  );
}
