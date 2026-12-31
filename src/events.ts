import { setAccent } from "./accents";
import {
  answerRequest,
  changeVolume,
  chooseAnotherSource,
  copyText,
  joinWithCode,
  keepSource,
  leaveRoom,
  runChecks,
  soundChanged,
  startShare,
  stopShare,
  switchShare,
} from "./actions";
import type { Quality, SourceKind } from "./backend";
import { forgetHost, stopLettingWatch, watchFriend } from "./friends";
import { app, render } from "./render";
import { ALL_PROGRAMS } from "./sound";
import { state, type View } from "./state";
import { installUpdate, postponeUpdate } from "./update";
import { reportText } from "./views/diagnosis";

type Handler = (value: string) => void;

const buttonsById: Record<string, () => void> = {
  start: startShare,
  stop: stopShare,
  "choose-another": chooseAnotherSource,
  "keep-source": keepSource,
  switch: switchShare,
  "install-update": installUpdate,
  "postpone-update": postponeUpdate,
  leave: leaveRoom,
  "copy-code": () => copyText(state.stats?.code ?? "", "Código copiado"),
  "copy-report": () => copyText(reportText(), "Relatório copiado"),
  "run-checks": runChecks,
};

const buttonsByData: Record<string, Handler> = {
  accept: (id) => answerRequest(id, "once"),
  acceptAlways: (id) => answerRequest(id, "always"),
  refuse: (id) => answerRequest(id, "refuse"),
  watchFriend,
  forgetHost,
  stopLettingWatch,
  view: changing((view) => (state.view = view as View)),
  accent: changing(setAccent),
  source: changing((id) => (state.selectedId = id)),
  height: changing((height) => (state.quality.height = Number(height) as Quality["height"])),
  fps: changing((fps) => (state.quality.fps = Number(fps) as Quality["fps"])),
  sharpness: changing((level) => (state.sharpness = Number(level))),
  sound: changingSound((value) => (state.sound.isOn = value === "on")),
  kind: changing((kind) => {
    state.sourceKind = kind as SourceKind;
    state.sound.option = kind === "screen" ? ALL_PROGRAMS : "";
    state.selectedId = "";
  }),
};

const inputsById: Record<string, Handler> = {
  volume: changeVolume,
  "sound-program": changingSound((option) => (state.sound.option = option)),
  code: (code) => (state.joinCode = code),
  name: changeName,
  "host-name": changeName,
};

function changeName(name: string) {
  state.name = name;
  localStorage.setItem("name", name);
}

function changingSound(change: Handler): Handler {
  return (value) => {
    changing(change)(value);
    soundChanged();
  };
}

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
  joinWithCode();
}

export function listenToUser() {
  app.addEventListener("click", handleClick);
  app.addEventListener("input", handleInput);
  app.addEventListener("submit", handleSubmit);
}
