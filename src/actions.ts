import { backend, type JoinRequest } from "./backend";
import { notify, render, renderIfViewing } from "./render";
import { soundChoice } from "./sound";
import { state } from "./state";
import { loadThumbnails } from "./thumbnails";

const REQUEST_LIFETIME_MS = 75_000;

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

export async function loadSources() {
  state.sources = await backend.sources();
  const isStillAvailable = state.sources.some((source) => source.id === state.selectedId);
  if (!state.isLive && !isStillAvailable) state.selectedId = "";
  if (state.isStarting) return;
  renderIfViewing("share");
  if (!state.isLive) loadThumbnails();
}

export async function loadSoundPrograms() {
  const isChoosing = state.view === "share" && !state.isLive && !state.isStarting;
  if (!isChoosing) return;
  const programs = await backend.soundPrograms();
  if (!programs) return;
  const { sound } = state;
  const isSame =
    sound.automatic === programs.automatic && sound.programs.join("\n") === programs.names.join("\n");
  const isPicking = document.activeElement?.id === "sound-program";
  if (isSame || isPicking) return;
  sound.automatic = programs.automatic;
  sound.programs = programs.names;
  if (!state.isStarting) renderIfViewing("share");
}

export async function startShare() {
  state.isStarting = true;
  render();
  try {
    await backend.startShare(state.selectedId, state.quality, soundChoice());
    state.isLive = true;
    state.stats = await backend.stats();
    state.isStarting = false;
    render();
  } catch (error) {
    state.isStarting = false;
    notify(messageOf(error));
  }
}

export async function stopShare() {
  await backend.stopShare();
  shareEnded(null);
}

export function shareEnded(reason: string | null) {
  state.isLive = false;
  state.stats = null;
  state.requests = [];
  notify(reason ? `A transmissão parou: ${reason}` : "A transmissão terminou.");
  loadSources();
}

export async function refreshStats() {
  if (!state.isLive) return;
  try {
    state.stats = await backend.stats();
  } catch {
    return;
  }
  if (state.isLive) renderIfViewing("share");
}

export function joinRequested(request: JoinRequest) {
  if (!state.isLive) return;
  state.requests.push(request);
  state.view = "share";
  render();
  setTimeout(() => expireRequest(request), REQUEST_LIFETIME_MS);
}

function expireRequest(request: JoinRequest) {
  if (!state.requests.includes(request)) return;
  forgetRequest(request.id);
  render();
}

function forgetRequest(id: string) {
  state.requests = state.requests.filter((request) => request.id !== id);
}

export async function answerRequest(id: string, accept: boolean) {
  forgetRequest(id);
  await backend.answerRequest(id, accept);
  render();
}

export async function joinRoom() {
  if (state.joinStep !== "idle") return;
  state.joinStep = "searching";
  state.joinError = "";
  render();
  try {
    await backend.joinRoom(state.joinCode, state.name);
    state.isWatching = true;
    await applyVolume();
  } catch (error) {
    state.joinError = messageOf(error);
  }
  state.joinStep = "idle";
  render();
}

const applyVolume = () => backend.setVolume((state.volume / 100) ** 3);

export function changeVolume(volume: string) {
  state.volume = Number(volume);
  localStorage.setItem("volume", volume);
  applyVolume();
}

export function joinWaiting() {
  if (state.joinStep === "idle") return;
  state.joinStep = "waiting";
  render();
}

export async function leaveRoom() {
  await backend.leaveRoom();
  state.isWatching = false;
  render();
}

export function watchEnded(reason: string | null) {
  state.isWatching = false;
  notify(reason ?? "Você saiu da sala.");
}

export async function runChecks() {
  if (state.isChecking) return;
  state.isChecking = true;
  state.checks = [];
  try {
    await backend.diagnose((check) => {
      state.checks.push(check);
      renderIfViewing("check");
    });
  } catch {
    state.notice = "O diagnóstico parou antes de terminar. Rode de novo.";
  }
  state.isChecking = false;
  if (state.view !== "watch") render();
}

export async function copyText(text: string, confirmation: string) {
  try {
    await navigator.clipboard.writeText(text);
    notify(confirmation);
  } catch {
    notify("Não foi possível copiar.");
  }
}
