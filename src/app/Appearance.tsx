import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Monitor, Moon, Sun } from "lucide-react";
import { applyAppearance, type Mode } from "../styles/appearance";

const choices = [
  { value: "system", label: "System", Icon: Monitor },
  { value: "light", label: "Light", Icon: Sun },
  { value: "dark", label: "Dark", Icon: Moon },
] as const;

function readPreference(): Mode {
  try {
    const saved = localStorage.getItem("appearance");
    if (saved === "light" || saved === "dark") return saved;
  } catch {
    // Storage may be disabled.
  }
  return "system";
}

let preference = readPreference();

function updateAppearance(mode: Mode) {
  preference = mode;
  applyAppearance(mode);
  void invoke("set_appearance", { mode }).catch(() => {
    // Browser previews have no native Notes window.
  });
}

updateAppearance(preference);

export default function Appearance() {
  const [mode, setMode] = useState(preference);
  const [saveFailed, setSaveFailed] = useState(false);

  function choose(value: Mode) {
    setMode(value);
    updateAppearance(value);
    try {
      localStorage.setItem("appearance", value);
      setSaveFailed(false);
    } catch {
      setSaveFailed(true);
    }
  }

  return (
    <fieldset className="appearance">
      <legend>Theme</legend>
      <div className="theme-options">
        {choices.map(({ value, label, Icon }) => (
          <label key={value}>
            <input type="radio" name="theme" value={value} checked={mode === value}
              onChange={() => choose(value)} />
            <Icon size={16} aria-hidden="true" />
            {label}
          </label>
        ))}
      </div>
      {saveFailed && <p role="alert">Could not save your theme preference.</p>}
    </fieldset>
  );
}
