import type { Quality } from "./backend";
import { state } from "./state";

export const sharpnessNames = ["Normal", "Bom", "Alto", "Extremo", "Você realmente precisa disso?"];

const NORMAL_KBPS: Record<Quality["height"], Record<Quality["fps"], number>> = {
  720: { 30: 4_000, 60: 6_000 },
  1080: { 30: 6_500, 60: 10_000 },
};

export const sharpnessKbps = (level: number) =>
  NORMAL_KBPS[state.quality.height][state.quality.fps] * (level + 1);

export const chosenQuality = (): Quality => ({ ...state.quality, kbps: sharpnessKbps(state.sharpness) });
