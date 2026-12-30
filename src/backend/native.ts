import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Backend, Check } from "./types";

export const native: Backend = {
  isDemo: false,
  sources: () => invoke("sources"),

  async thumbnail(source) {
    const image = await invoke<ArrayBuffer>("thumbnail", { source });
    return image.byteLength > 0 ? new Blob([image], { type: "image/bmp" }) : null;
  },

  soundPrograms: () => invoke("sound_programs"),
  startShare: (source, quality, sound) => invoke("start_share", { source, quality, sound }),
  stopShare: () => invoke("stop_share"),
  stats: () => invoke("share_stats"),
  answerRequest: (id, accept) => invoke("answer_request", { id, accept }),
  joinRoom: (code, name) => invoke("join_room", { code, name }),
  leaveRoom: () => invoke("leave_room"),
  setVolume: (volume) => invoke("set_volume", { volume }),

  diagnose(onCheck) {
    const channel = new Channel<Check>();
    channel.onmessage = onCheck;
    return invoke("diagnose", { onCheck: channel });
  },

  listen(events) {
    listen<[string, string]>("join-request", ({ payload: [id, name] }) => events.joinRequested({ id, name }));
    listen("join-waiting", () => events.joinWaiting());
    listen<string | null>("share-ended", ({ payload }) => events.shareEnded(payload));
    listen<string | null>("watch-ended", ({ payload }) => events.watchEnded(payload));
  },
};
