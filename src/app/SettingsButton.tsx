import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Info, RotateCcw, Settings, X } from "lucide-react";
import logoUrl from "../assets/erx-logo.png";
import Appearance from "./Appearance";

/** Number of logo clicks inside the About dialog that triggers the Easter egg. */
const EGG_CLICKS = 5;

interface EggMessage {
  kind: "ok" | "error";
  text: string;
}

interface SettingsProps {
  version: string | null;
  glow: boolean;
  onGlowChange: (enabled: boolean) => void;
  onReset: () => void;
}

export default function SettingsButton({ version, glow, onGlowChange, onReset }: SettingsProps) {
  const settings = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  const [linkError, setLinkError] = useState<string | null>(null);
  const [eggMessage, setEggMessage] = useState<EggMessage | null>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const closeRef = useRef<HTMLButtonElement>(null);
  const eggClicksRef = useRef(0);
  const eggBusyRef = useRef(false);
  const eggDoneRef = useRef(false);

  const close = useCallback(() => {
    setOpen(false);
    setLinkError(null);
    setEggMessage(null);
    eggClicksRef.current = 0;
    eggDoneRef.current = false;
  }, []);

  // Dialog open: focus the close button, close on Escape, give focus back on close.
  useEffect(() => {
    if (!open) return;
    closeRef.current?.focus();
    return () => buttonRef.current?.focus();
  }, [open]);

  const openGithub = useCallback(async () => {
    setLinkError(null);
    try {
      await invoke("open_github_page");
    } catch (error) {
      setLinkError(typeof error === "string" ? error : "Couldn't open your browser.");
    }
  }, []);

  // Easter egg: EGG_CLICKS clicks on the logo save the wallpaper to Downloads.
  const onLogoClick = useCallback(async () => {
    if (eggBusyRef.current || eggDoneRef.current) return;
    eggClicksRef.current += 1;
    if (eggClicksRef.current < EGG_CLICKS) return;
    eggClicksRef.current = 0;
    eggBusyRef.current = true;
    try {
      const fileName = await invoke<string>("save_wallpaper_to_downloads");
      eggDoneRef.current = true;
      setEggMessage({
        kind: "ok",
        text: `The suggested ERX Tools wallpaper was saved to your Downloads folder (${fileName}).`,
      });
    } catch (error) {
      setEggMessage({
        kind: "error",
        text: typeof error === "string" ? error : "Couldn't save the wallpaper.",
      });
    } finally {
      eggBusyRef.current = false;
    }
  }, []);

  return (
    <>
      <button
        type="button"
        className="settings-fab"
        title="Settings"
        aria-label="Settings"
        onClick={() => settings.current?.showModal()}
      >
        <Settings size={20} aria-hidden="true" />
      </button>

      <dialog
        ref={settings}
        className="settings-modal"
        aria-label={open ? "About ERX Tools" : "Settings"}
        onClick={(event) => {
          if (event.target !== event.currentTarget) return;
          if (open) close();
          else settings.current?.close();
        }}
        onCancel={(event) => {
          if (open) {
            event.preventDefault();
            close();
          }
        }}
      >
        <div className="about-dialog" style={{ display: open ? "none" : undefined }}>
          <button type="button" className="about-close" aria-label="Close" onClick={() => settings.current?.close()}>
            <X size={18} aria-hidden="true" />
          </button>
          <h2 className="about-title">Settings</h2>
          <Appearance />
          <div className="home-options">
            <label className="glow-setting">
              Tile border glow
              <input type="checkbox" role="switch" checked={glow}
                onChange={event => onGlowChange(event.target.checked)} />
            </label>
            <button type="button" className="button-secondary" onClick={() => {
              settings.current?.close();
              onReset();
            }}>
              <RotateCcw size={16} aria-hidden="true" /> Reset Tile Order
            </button>
          </div>
          <button ref={buttonRef} type="button" className="button-secondary about-link" onClick={() => setOpen(true)}>
            <Info size={18} aria-hidden="true" /> About ERX Tools
          </button>
        </div>

        {open && (
          <div className="about-dialog">
            <button ref={closeRef} type="button" className="about-close" title="Close" aria-label="Close" onClick={close}>
              <X size={18} strokeWidth={2} aria-hidden="true" />
            </button>

            <div className="about-header">
              <img
                src={logoUrl}
                alt=""
                className="about-logo"
                width={72}
                height={72}
                draggable={false}
                onClick={() => void onLogoClick()}
              />
              <h2 id="about-title" className="about-title">ERX Tools</h2>
              {version !== null && <p className="about-version">Version {version}</p>}
            </div>

            <div className="about-body">
              <p>
                ERX Tools is a small, offline toolbox for Windows. In Ehsan&rsquo;s opinion, it is a set of
                tools that almost everyone who uses Windows will need at some point.
              </p>
              <p className="about-license">
                Passphrase words in the Quantum Resistance Vault come from the EFF Large Wordlist
                for Passphrases by the Electronic Frontier Foundation, licensed under CC BY 3.0 US
                (https://creativecommons.org/licenses/by/3.0/us/). The dice numbers were removed
                from the list.
              </p>
              <p className="about-license">
                Released under the MIT License. The ERX Tools name and logo are not covered by the MIT License.
              </p>
            </div>

            {eggMessage !== null && (
              <p
                className={eggMessage.kind === "ok" ? "about-egg" : "about-egg about-egg-error"}
                role="status"
                aria-live="polite"
              >
                {eggMessage.text}
              </p>
            )}

            <div className="about-footer">
              <button type="button" className="button-secondary" onClick={() => void openGithub()}>
                View on GitHub
              </button>
              {linkError !== null && (
                <p className="about-error" role="alert">{linkError}</p>
              )}
            </div>
          </div>
        )}
      </dialog>
    </>
  );
}
