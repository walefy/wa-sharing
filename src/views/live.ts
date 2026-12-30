import type { JoinRequest, SoundStatus } from "../backend";
import { disabledIf, each, escapeHtml, when } from "../html";
import { state } from "../state";
import { soundSetup } from "./sound-setup";

const UNKNOWN = "–";

const soundLabels: Record<SoundStatus, string> = {
  off: "Desligado",
  waiting: "Nada tocando",
  on: "Ligado",
};

export const live = () => `
  <section class="stage">
    <header>
      <h1>${escapeHtml(state.onAir?.source.title ?? "Transmissão")}</h1>
      <span class="on-air">Ao vivo</span>
    </header>
    <div class="preview thumb ${state.onAir?.source.kind ?? "screen"}">
      <i></i>
      <p>Sem prévia aqui, para poupar o PC.</p>
    </div>
    <div id="live-meters">${meters()}</div>
  </section>
  <aside class="setup">
    <div class="room" id="live-room">${roomCode()}</div>
    ${requests()}
    <h2>Assistindo</h2>
    <ul class="viewers" id="live-viewers">${viewers()}</ul>
    ${soundSetup()}
    <div class="launch">
      <button class="secondary" id="choose-another">Trocar janela ou tela</button>
      <button class="danger" id="stop">Parar transmissão</button>
    </div>
  </aside>`;

export const livePanels = {
  "live-meters": meters,
  "live-room": roomCode,
  "live-viewers": viewers,
};

function meters() {
  const { stats } = state;
  const fps = stats ? String(Math.round(stats.fps)) : UNKNOWN;
  const video = stats ? formatMbps(stats.mbps) : UNKNOWN;
  const upload = stats ? formatMbps(stats.mbps * stats.viewers.length) : UNKNOWN;
  return `
    <dl class="meters">
      ${meter("Quadros por segundo", fps)}
      ${meter("Vídeo", `${video} <small>Mbps</small>`)}
      ${meter("Upload total", `${upload} <small>Mbps</small>`)}
      ${meter("Som", stats ? soundLabels[stats.sound] : UNKNOWN)}
    </dl>`;
}

const meter = (label: string, value: string) => `
  <div>
    <dt>${label}</dt>
    <dd>${value}</dd>
  </div>`;

const formatMbps = (mbps: number) => mbps.toFixed(1).replace(".", ",");

function roomCode() {
  const code = state.stats?.code;
  return `
    <h2>Código da sala</h2>
    <output class="code">${escapeHtml(code ?? "Criando código…")}</output>
    <button class="secondary" id="copy-code" ${disabledIf(!code)}>Copiar código</button>
    ${when(
      !state.stats?.ready,
      `<p class="opening" role="status">
        Conectando a sala. Se esta mensagem não sumir em alguns segundos, confira sua internet.
      </p>`,
    )}`;
}

export const requests = () => each(state.requests, requestCard);

const requestCard = ({ id, name, canBeKept }: JoinRequest) => `
  <div class="request">
    <p><strong>${escapeHtml(name)}</strong> quer assistir</p>
    <div>
      <button class="primary" data-accept="${id}">Aceitar</button>
      <button class="secondary" data-refuse="${id}">Recusar</button>
    </div>
    ${when(canBeKept, `<button class="secondary" data-accept-always="${id}">Aceitar sempre</button>`)}
  </div>`;

function viewers() {
  const names = state.stats?.viewers ?? [];
  if (names.length === 0) {
    return '<li class="empty">Envie o código para alguém entrar.</li>';
  }
  return each(names, (name) => `<li>${escapeHtml(name)}</li>`);
}
