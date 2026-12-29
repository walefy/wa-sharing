import type { Check, JoinRequest, Quality, Source, SourceKind, Stats } from "./backend";

export type View = "share" | "watch" | "check";
export type JoinStep = "idle" | "searching" | "waiting";

type State = {
  view: View;
  accent: string;
  notice: string;
  sourceKind: SourceKind;
  sources: Source[];
  selectedId: string;
  quality: Quality;
  isStarting: boolean;
  isLive: boolean;
  stats: Stats | null;
  requests: JoinRequest[];
  name: string;
  joinCode: string;
  joinStep: JoinStep;
  joinError: string;
  isWatching: boolean;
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
  isStarting: false,
  isLive: false,
  stats: null,
  requests: [],
  name: localStorage.getItem("name") ?? "",
  joinCode: "",
  joinStep: "idle",
  joinError: "",
  isWatching: false,
  checks: [],
  isChecking: false,
};

export const selectedSource = () => state.sources.find((source) => source.id === state.selectedId);

export const problemCount = () => state.checks.filter((check) => check.level !== "ok").length;
