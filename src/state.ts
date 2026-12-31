import type { Check, Friend, JoinRequest, Quality, Source, SourceKind, Stats } from "./backend";

export type View = "share" | "watch" | "check";
export type JoinStep = "idle" | "searching" | "waiting";

type Sound = {
  isOn: boolean;
  automatic: boolean;
  programs: string[];
  option: string;
};

type OnAir = {
  source: Source;
  sound: Sound;
};

type Update = {
  version: string | null;
  percent: number;
  isInstalling: boolean;
};

type State = {
  view: View;
  accent: string;
  notice: string;
  sourceKind: SourceKind;
  sources: Source[];
  selectedId: string;
  quality: Omit<Quality, "kbps">;
  sharpness: number;
  sound: Sound;
  volume: number;
  isStarting: boolean;
  isLive: boolean;
  isSwitching: boolean;
  onAir: OnAir | null;
  stats: Stats | null;
  requests: JoinRequest[];
  name: string;
  friends: Friend[];
  joinCode: string;
  joiningFriend: string;
  joinStep: JoinStep;
  joinError: string;
  isWatching: boolean;
  isReconnecting: boolean;
  update: Update;
  checks: Check[];
  isChecking: boolean;
};

export const state: State = {
  view: "share",
  accent: "",
  notice: "",
  sourceKind: "window",
  sources: [],
  selectedId: "",
  quality: { height: 1080, fps: 60 },
  sharpness: 0,
  sound: { isOn: true, automatic: true, programs: [], option: "" },
  volume: Number(localStorage.getItem("volume") ?? 100),
  isStarting: false,
  isLive: false,
  isSwitching: false,
  onAir: null,
  stats: null,
  requests: [],
  name: localStorage.getItem("name") ?? "",
  friends: [],
  joinCode: "",
  joiningFriend: "",
  joinStep: "idle",
  joinError: "",
  isWatching: false,
  isReconnecting: false,
  update: { version: null, percent: 0, isInstalling: false },
  checks: [],
  isChecking: false,
};

export const selectedSource = () => state.sources.find((source) => source.id === state.selectedId);

export const isOnAir = () => state.isLive && !state.isSwitching;

export const isChoosingSource = () => state.view === "share" && !state.isStarting && !isOnAir();

export const problemCount = () => state.checks.filter((check) => check.level !== "ok").length;
