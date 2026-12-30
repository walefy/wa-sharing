import { backend } from "./backend";
import { app, notify, render } from "./render";
import { state } from "./state";

const CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

export function watchForUpdates() {
  checkUpdate();
  setInterval(checkUpdate, CHECK_INTERVAL_MS);
}

async function checkUpdate() {
  if (state.update.isInstalling) return;
  try {
    state.update.version = await backend.checkUpdate();
  } catch {
    return;
  }
  if (state.update.version) render();
}

export function postponeUpdate() {
  state.update.version = null;
  render();
}

export async function installUpdate() {
  state.update.isInstalling = true;
  state.update.percent = 0;
  render();
  try {
    await backend.installUpdate(showProgress);
  } catch (error) {
    state.update.isInstalling = false;
    notify(String(error));
  }
}

function showProgress(percent: number) {
  state.update.percent = percent;
  const progress = app.querySelector<HTMLProgressElement>("#update-progress");
  const label = app.querySelector("#update-label");
  if (progress) progress.value = percent;
  if (label) label.textContent = progressLabel();
}

export const progressLabel = () =>
  state.update.percent < 100
    ? `Baixando, ${state.update.percent}%`
    : "Testando a versão nova neste PC. O app vai reabrir sozinho.";
