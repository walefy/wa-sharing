import { escapeHtml } from "../html";
import { state } from "../state";
import { progressLabel } from "../update";

export function updateOffer() {
  const { version } = state.update;
  const isBusy = state.isLive || state.isStarting || state.isWatching || state.joinStep !== "idle";
  if (!version || isBusy) return "";
  return `
    <div class="update" role="status">
      <p>Saiu a versão <strong>${escapeHtml(version)}</strong> do app.</p>
      <button class="secondary" id="postpone-update">Depois</button>
      <button class="primary" id="install-update">Atualizar</button>
    </div>`;
}

export const updating = () => `
  <section class="join">
    <h1>Atualizando para a ${escapeHtml(state.update.version ?? "nova versão")}</h1>
    <p id="update-label" role="status">${progressLabel()}</p>
    <progress id="update-progress" max="100" value="${state.update.percent}"></progress>
  </section>`;
