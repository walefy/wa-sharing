// Contrato entre a interface e o núcleo. No navegador, sem o núcleo, usa dados de demonstração.
import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Source = { id: string; kind: "screen" | "window"; title: string; detail: string };
export type Level = "ok" | "warn" | "fail";
export type Check = { area: string; name: string; level: Level; result: string; fix?: string };
export type Quality = { height: 720 | 1080; fps: 30 | 60 };
export type Stats = { code: string | null; ready: boolean; fps: number; mbps: number; viewers: string[] };

export type JoinRequest = { id: string; name: string };
export type Events = { request(r: JoinRequest): void; shareEnded(reason: string | null): void; watchEnded(reason: string | null): void; joinWaiting(): void };

export interface Backend {
  demo: boolean;
  sources(): Promise<Source[]>;
  start(sourceId: string, quality: Quality): Promise<void>;
  stop(): Promise<void>;
  stats(): Promise<Stats>;
  answer(id: string, accept: boolean): Promise<void>;
  join(code: string, name: string): Promise<void>;
  leave(): Promise<void>;
  listen(events: Events): void;
  diagnose(onCheck: (check: Check) => void): Promise<void>;
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

let demoStart = 0;

const checks: Check[] = [
  { area: "Sistema", name: "Versão do sistema", level: "ok", result: "Compatível" },
  { area: "Sistema", name: "Arquivos do app", level: "ok", result: "Completos" },
  { area: "Vídeo", name: "Captura de janela", level: "ok", result: "Disponível" },
  { area: "Vídeo", name: "Codificação na GPU", level: "ok", result: "H.264 em 1080p60" },
  { area: "Rede", name: "Serviço das salas", level: "ok", result: "6 de 6 servidores" },
  { area: "Rede", name: "IPv6", level: "warn", result: "Não encontrado", fix: "Ative o IPv6 no roteador. Ele ajuda a conectar direto com seus amigos." },
  { area: "Rede", name: "CGNAT", level: "warn", result: "Provável", fix: "A conexão direta ainda pode funcionar. Teste com um amigo para confirmar." },
];

const demo: Backend = {
  demo: true,
  async sources() {
    return [
      { id: "s1", kind: "screen", title: "Tela 1", detail: "2560 × 1440, 165 Hz" },
      { id: "s2", kind: "screen", title: "Tela 2", detail: "1920 × 1080, 60 Hz" },
      { id: "w1", kind: "window", title: "Counter-Strike 2", detail: "cs2.exe" },
      { id: "w2", kind: "window", title: "Clipe da final - VLC", detail: "vlc.exe" },
      { id: "w3", kind: "window", title: "Firefox", detail: "firefox.exe" },
      { id: "w4", kind: "window", title: "OBS Studio", detail: "obs64.exe" },
    ];
  },
  async start() { await wait(500); demoStart = Date.now(); },
  async stop() {},
  async stats() {
    return { code: "X7K2-MQ9D-RT4B-HW3P", ready: Date.now() - demoStart > 6000, fps: 59 + Math.round(Math.random()), mbps: 9.4 + Math.random(), viewers: ["Bia", "Teco"] };
  },
  async answer() {},
  async leave() {},
  listen(events) { setTimeout(() => events.request({ id: "1", name: "Nando" }), 4000); },
  async join() { await wait(600); throw new Error("A conexão ainda não existe nesta versão de demonstração."); },
  async diagnose(onCheck) { for (const check of checks) { await wait(160); onCheck(check); } },
};

const native: Backend = {
  demo: false,
  sources: () => invoke("sources"),
  start: (source, quality) => invoke("start_share", { source, quality }),
  stop: () => invoke("stop_share"),
  stats: () => invoke("share_stats"),
  answer: (id, accept) => invoke("answer_request", { id, accept }),
  join: (code, name) => invoke("join_room", { code, name }),
  leave: () => invoke("leave_room"),
  listen(events) {
    listen<[string, string]>("join-request", (e) => events.request({ id: e.payload[0], name: e.payload[1] }));
    listen<string | null>("share-ended", (e) => events.shareEnded(e.payload));
    listen("join-waiting", () => events.joinWaiting());
    listen<string | null>("watch-ended", (e) => events.watchEnded(e.payload));
  },
  diagnose(onCheck) { const channel = new Channel<Check>(); channel.onmessage = onCheck; return invoke("diagnose", { onCheck: channel }); },
};

export const backend = isTauri() ? native : demo;
