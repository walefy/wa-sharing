import type { Backend, Check, Source, SoundStatus } from "./types";

const sources: Source[] = [
  { id: "s1", kind: "screen", title: "Tela 1", detail: "2560 × 1440, 165 Hz" },
  { id: "s2", kind: "screen", title: "Tela 2", detail: "1920 × 1080, 60 Hz" },
  { id: "w1", kind: "window", title: "Counter-Strike 2", detail: "cs2.exe" },
  { id: "w2", kind: "window", title: "Clipe da final - VLC", detail: "vlc.exe" },
  { id: "w3", kind: "window", title: "Firefox", detail: "firefox.exe" },
  { id: "w4", kind: "window", title: "OBS Studio", detail: "obs64.exe, minimizada" },
];

const checks: Check[] = [
  { area: "Sistema", name: "Versão do sistema", level: "ok", result: "Compatível" },
  { area: "Sistema", name: "Arquivos do app", level: "ok", result: "Completos" },
  { area: "Vídeo", name: "Captura de janela", level: "ok", result: "Disponível" },
  { area: "Vídeo", name: "Codificação na GPU", level: "ok", result: "H.264 em 1080p60" },
  { area: "Som", name: "Saída de som", level: "ok", result: "Disponível" },
  { area: "Rede", name: "Serviço das salas", level: "ok", result: "6 de 6 servidores" },
  {
    area: "Rede",
    name: "IPv6",
    level: "warn",
    result: "Não encontrado",
    fix: "Ative o IPv6 no roteador. Ele ajuda a conectar direto com seus amigos.",
  },
  {
    area: "Rede",
    name: "CGNAT",
    level: "warn",
    result: "Provável",
    fix: "A conexão direta ainda pode funcionar. Teste com um amigo para confirmar.",
  },
];

const ROOM_OPENING_MS = 6000;
let shareStartedAt = 0;
let sound: SoundStatus = "off";

const MINIMIZED_WINDOW = "w4";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function drawThumbnail(sourceId: string) {
  const canvas = document.createElement("canvas");
  const isNarrow = sourceId === "w3";
  canvas.width = isNarrow ? 200 : 480;
  canvas.height = 270;
  const context = canvas.getContext("2d")!;
  const hue = sourceId.charCodeAt(1) * 70;
  context.fillStyle = `hsl(${hue} 35% 30%)`;
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.fillStyle = `hsl(${hue} 45% 60%)`;
  context.fillRect(20, 24, canvas.width / 3, 24);
  context.fillRect(20, 70, canvas.width - 40, 170);
  return new Promise<Blob | null>((resolve) => canvas.toBlob(resolve));
}

export const demo: Backend = {
  isDemo: true,

  async sources() {
    return sources;
  },

  async thumbnail(sourceId) {
    await wait(120);
    return sourceId === MINIMIZED_WINDOW ? null : drawThumbnail(sourceId);
  },

  async soundPrograms() {
    return { automatic: false, names: ["Counter-Strike 2", "Firefox"] };
  },

  async startShare(_source, _quality, { enabled }) {
    sound = enabled ? "on" : "off";
    await wait(500);
    shareStartedAt = Date.now();
  },

  async stopShare() {},

  async stats() {
    return {
      code: "X7K2-MQ9D-RT4B-HW3P",
      ready: Date.now() - shareStartedAt > ROOM_OPENING_MS,
      fps: 59 + Math.round(Math.random()),
      mbps: 9.4 + Math.random(),
      sound,
      viewers: ["Bia", "Teco"],
    };
  },

  async answerRequest() {},

  async joinRoom() {
    await wait(600);
    throw new Error("A conexão ainda não existe nesta versão de demonstração.");
  },

  async leaveRoom() {},

  async setVolume() {},

  async diagnose(onCheck) {
    for (const check of checks) {
      await wait(160);
      onCheck(check);
    }
  },

  listen(events) {
    setTimeout(() => events.joinRequested({ id: "1", name: "Nando" }), 4000);
  },
};
