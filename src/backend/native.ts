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
  startShare: (source, quality, sound, name) => invoke("start_share", { source, quality, sound, name }),
  switchShare: (source, sound) => invoke("switch_share", { source, sound }),
  changeSound: (sound) => invoke("change_sound", { sound }),
  stopShare: () => invoke("stop_share"),
  stats: () => invoke("share_stats"),
  answerRequest: (id, decision) => invoke("answer_request", { id, decision }),
  friends: () => invoke("friends"),
  forgetHost: (id) => invoke("forget_host", { id }),
  stopLettingWatch: (id) => invoke("stop_letting_watch", { id }),
  joinRoom: (destination, name) => invoke("join_room", { destination, name }),
  leaveRoom: () => invoke("leave_room"),
  setVolume: (volume) => invoke("set_volume", { volume }),

  diagnose(onCheck) {
    const channel = new Channel<Check>();
    channel.onmessage = onCheck;
    return invoke("diagnose", { onCheck: channel });
  },

  checkUpdate: () => invoke("check_update"),

  installUpdate(onProgress) {
    const channel = new Channel<number>();
    channel.onmessage = onProgress;
    return invoke("install_update", { onProgress: channel });
  },

  listen(events) {
    listen<[string, string, boolean]>("join-request", ({ payload: [id, name, canBeKept] }) =>
      events.joinRequested({ id, name, canBeKept }),
    );
    listen("join-waiting", () => events.joinWaiting());
    listen<string | null>("share-ended", ({ payload }) => events.shareEnded(payload));
    listen<boolean>("watch-reconnecting", ({ payload }) => events.watchReconnecting(payload));
    listen<string | null>("watch-ended", ({ payload }) => events.watchEnded(payload));
  },
};
