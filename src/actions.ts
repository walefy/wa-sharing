import { backend, type Decision, type Destination, type JoinRequest } from "./backend";
import { loadFriends } from "./friends";
import { notify, refreshLive, render, renderIfViewing } from "./render";
import { chosenQuality } from "./quality";
import { soundChoice } from "./sound";
import { isChoosingSource, isOnAir, selectedSource, state } from "./state";
import { loadThumbnails } from "./thumbnails";

const REQUEST_LIFETIME_MS = 75_000;
const FRIEND_SAVING_MS = 500;

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

export async function loadSources() {
  state.sources = await backend.sources();
  const isStillAvailable = state.sources.some((source) => source.id === state.selectedId);
  if (!isOnAir() && !isStillAvailable) state.selectedId = "";
  if (state.isStarting) return;
  renderIfViewing("share");
  if (isChoosingSource()) loadThumbnails();
}

export async function loadSoundPrograms() {
  if (state.view !== "share" || state.isStarting) return;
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
    await backend.startShare(state.selectedId, chosenQuality(), soundChoice(), state.name);
    state.isLive = true;
    rememberOnAir();
    state.stats = await backend.stats();
    state.isStarting = false;
    render();
  } catch (error) {
    state.isStarting = false;
    notify(messageOf(error));
  }
}

function rememberOnAir() {
  const source = selectedSource();
  if (source) state.onAir = { source, sound: { ...state.sound } };
}

export function chooseAnotherSource() {
  state.isSwitching = true;
  render();
  loadSources();
}

export function keepSource() {
  const { onAir } = state;
  if (onAir) {
    state.selectedId = onAir.source.id;
    state.sourceKind = onAir.source.kind;
    Object.assign(state.sound, { isOn: onAir.sound.isOn, option: onAir.sound.option });
  }
  state.isSwitching = false;
  render();
}

export async function switchShare() {
  state.isStarting = true;
  render();
  try {
    await backend.switchShare(state.selectedId, soundChoice());
    state.isSwitching = false;
    rememberOnAir();
  } catch (error) {
    if (state.isLive) state.notice = messageOf(error);
  }
  state.isStarting = false;
  notify(state.notice);
}

export async function soundChanged() {
  if (!state.isLive || state.isSwitching) return;
  rememberOnAir();
  try {
    await backend.changeSound(soundChoice());
  } catch (error) {
    notify(messageOf(error));
  }
}

export async function stopShare() {
  await backend.stopShare();
  shareEnded(null);
}

export function shareEnded(reason: string | null) {
  state.isLive = false;
  state.isSwitching = false;
  state.onAir = null;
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
  if (isOnAir()) refreshLive();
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

export async function answerRequest(id: string, decision: Decision) {
  forgetRequest(id);
  await backend.answerRequest(id, decision);
  render();
  if (decision === "always") setTimeout(loadFriends, FRIEND_SAVING_MS);
}

export const joinWithCode = () => joinRoom({ code: state.joinCode });

export async function joinRoom(destination: Destination) {
  if (state.joinStep !== "idle") return;
  state.joinStep = "searching";
  state.joiningFriend = "friend" in destination ? destination.friend : "";
  state.joinError = "";
  render();
  try {
    await backend.joinRoom(destination, state.name);
    state.isWatching = true;
    state.isReconnecting = false;
    await applyVolume();
  } catch (error) {
    state.joinError = messageOf(error);
  }
  state.joinStep = "idle";
  await loadFriends();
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

export function watchReconnecting(isReconnecting: boolean) {
  state.isReconnecting = isReconnecting;
  renderIfViewing("watch");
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
