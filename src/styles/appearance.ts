export type Mode = "system" | "light" | "dark";

const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
let current: Mode = "system";

export function applyAppearance(mode: Mode) {
  current = mode;
  const dark = mode === "dark" || (mode === "system" && systemDark.matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}

systemDark.addEventListener("change", () => applyAppearance(current));
applyAppearance(current);
