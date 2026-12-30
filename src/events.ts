import { setAccent } from "./accents";
import {
  answerRequest,
  changeVolume,
  copyText,
  joinRoom,
  leaveRoom,
  runChecks,
  startShare,
  stopShare,
} from "./actions";
import type { Quality, SourceKind } from "./backend";
import { app, render } from "./render";
import { ALL_PROGRAMS } from "./sound";
import { state, type View } from "./state";
import { reportText } from "./views/diagnosis";

type Handler = (value: string) => void;

const buttonsById: Record<string, () => void> = {
  start: startShare,
  stop: stopShare,
  leave: leaveRoom,
  "copy-code": () => copyText(state.stats?.code ?? "", "Código copiado"),
  "copy-report": () => copyText(reportText(), "Relatório copiado"),
  "run-checks": runChecks,
};

const buttonsByData: Record<string, Handler> = {
  accept: (id) => answerRequest(id, true),
  refuse: (id) => answerRequest(id, false),
  view: changing((view) => (state.view = view as View)),
  accent: changing(setAccent),
  source: changing((id) => (state.selectedId = id)),
  height: changing((height) => (state.quality.height = Number(height) as Quality["height"])),
  fps: changing((fps) => (state.quality.fps = Number(fps) as Quality["fps"])),
  sound: changing((value) => (state.sound.isOn = value === "on")),
  kind: changing((kind) => {
    state.sourceKind = kind as SourceKind;
    state.sound.option = kind === "screen" ? ALL_PROGRAMS : "";
    state.selectedId = "";
  }),
};

const inputsById: Record<string, Handler> = {
  volume: changeVolume,
  "sound-program": changing((option) => (state.sound.option = option)),
  code: (code) => (state.joinCode = code),
  name: (name) => {
    state.name = name;
    localStorage.setItem("name", name);
  },
};

function changing(change: Handler): Handler {
  return (value) => {
    change(value);
    render();
  };
}

function handleClick(event: MouseEvent) {
  const button = (event.target as Element).closest("button");
  if (!button) return;
  buttonsById[button.id]?.();
  for (const [name, value] of Object.entries(button.dataset)) {
    buttonsByData[name]?.(value ?? "");
  }
}

function handleInput(event: Event) {
  const input = event.target as HTMLInputElement;
  inputsById[input.id]?.(input.value);
}

function handleSubmit(event: SubmitEvent) {
  event.preventDefault();
  joinRoom();
}

export function listenToUser() {
  app.addEventListener("click", handleClick);
  app.addEventListener("input", handleInput);
  app.addEventListener("submit", handleSubmit);
}
