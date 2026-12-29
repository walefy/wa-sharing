import { isTauri } from "@tauri-apps/api/core";
import { demo } from "./demo";
import { native } from "./native";

export type * from "./types";

export const backend = isTauri() ? native : demo;
