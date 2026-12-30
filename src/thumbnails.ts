import { backend } from "./backend";
import { showThumbnail } from "./render";
import { isOnAir, state } from "./state";

const imageUrls = new Map<string, string>();
let latestRound = 0;

export const thumbnailUrl = (sourceId: string) => imageUrls.get(sourceId);

export async function loadThumbnails() {
  const round = ++latestRound;
  forgetClosedSources();
  for (const { id } of visibleKindFirst()) {
    const image = await backend.thumbnail(id).catch(() => null);
    if (round !== latestRound || state.isStarting || isOnAir()) return;
    if (!image) continue;
    replaceImage(id, URL.createObjectURL(image));
    showThumbnail(id);
  }
}

function visibleKindFirst() {
  const isVisible = (kind: string) => Number(kind === state.sourceKind);
  return [...state.sources].sort((a, b) => isVisible(b.kind) - isVisible(a.kind));
}

function replaceImage(id: string, url: string) {
  forgetImage(id);
  imageUrls.set(id, url);
}

function forgetClosedSources() {
  const openIds = new Set(state.sources.map((source) => source.id));
  for (const id of [...imageUrls.keys()]) {
    if (!openIds.has(id)) forgetImage(id);
  }
}

function forgetImage(id: string) {
  const url = imageUrls.get(id);
  if (url) URL.revokeObjectURL(url);
  imageUrls.delete(id);
}
