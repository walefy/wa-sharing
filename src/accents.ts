import { state } from "./state";

const STORAGE_KEY = "accent";
const DEFAULT_ACCENT = "Cereja";

export const accents: Record<string, string> = {
  Cereja: "#ff3d68",
  Laranja: "#ff7a2f",
  Ciano: "#35d0e6",
  Roxo: "#a77bff",
};

export function setAccent(name: string) {
  state.accent = name in accents ? name : DEFAULT_ACCENT;
  localStorage.setItem(STORAGE_KEY, state.accent);
  document.documentElement.style.setProperty("--accent", accents[state.accent]);
}

export function restoreAccent() {
  setAccent(localStorage.getItem(STORAGE_KEY) ?? DEFAULT_ACCENT);
}
