import type { Source, SourceKind } from "../backend";
import { disabledIf, each, escapeHtml, when } from "../html";
import { sharpnessKbps, sharpnessNames } from "../quality";
import { selectedSource, state } from "../state";
import { thumbnailUrl } from "../thumbnails";
import { friendsAllowed } from "./friends";
import { requests } from "./live";
import { soundSetup } from "./sound-setup";

export const sourcePicker = () => `
  <section class="stage">
    <header>
      <h1>O que você quer mostrar?</h1>
      <div class="switch" role="group" aria-label="Tipo de captura">
        ${kindButton("window", "Janelas")}
        ${kindButton("screen", "Telas")}
      </div>
    </header>
    <div class="sources">
      ${each(
        state.sources.filter((source) => source.kind === state.sourceKind),
        sourceButton,
      )}
    </div>
  </section>
  <aside class="setup">
    ${state.isSwitching ? requests() : qualitySetup()}
    ${soundSetup()}
    ${when(!state.isSwitching, hostName() + friendsAllowed())}
    ${state.isSwitching ? switching() : launch()}
  </aside>`;

const qualitySetup = () => `
    <h2>Qualidade</h2>
    <div class="field">
      <span>Resolução</span>
      <div class="switch">
        ${qualityButton("height", 720, "720p")}
        ${qualityButton("height", 1080, "1080p")}
      </div>
    </div>
    <div class="field">
      <span>Quadros por segundo</span>
      <div class="switch">
        ${qualityButton("fps", 30, "30")}
        ${qualityButton("fps", 60, "60")}
      </div>
    </div>
    <div class="field">
      <span>Nitidez, em Mbps</span>
      <div class="switch sharpness" role="group" aria-label="Nitidez, em Mbps">
        ${each(sharpnessNames, sharpnessButton)}
      </div>
      <p class="hint">
        <strong>${sharpnessNames[state.sharpness]}</strong>
        Usa até ${mbps(state.sharpness)} Mbps do seu upload por pessoa assistindo.
      </p>
    </div>`;

const mbps = (level: number) => (sharpnessKbps(level) / 1000).toLocaleString("pt-BR");

const sharpnessButton = (name: string, level: number) => `
  <button data-sharpness="${level}" aria-pressed="${state.sharpness === level}" title="${name}">${mbps(level)}</button>`;

const hostName = () => `
  <div class="field">
    <label for="host-name">Seu nome para os amigos</label>
    <input id="host-name" maxlength="24" autocomplete="off" value="${escapeHtml(state.name)}">
  </div>`;

const kindButton = (kind: SourceKind, label: string) => `
  <button data-kind="${kind}" aria-pressed="${state.sourceKind === kind}">${label}</button>`;

export function preview({ id, kind }: Source) {
  const url = thumbnailUrl(id);
  const content = url ? `<img src="${url}" alt="" decoding="sync">` : "<i></i>";
  return `<span class="thumb ${kind}">${content}</span>`;
}

const sourceButton = (source: Source) => `
  <button class="source" data-source="${source.id}" aria-pressed="${source.id === state.selectedId}">
    ${preview(source)}
    <strong>${escapeHtml(source.title)}</strong>
    <small>${escapeHtml(source.detail)}</small>
  </button>`;

const qualityButton = (setting: keyof typeof state.quality, value: number, label: string) => `
  <button data-${setting}="${value}" aria-pressed="${state.quality[setting] === value}">${label}</button>`;

const switching = () => `
  <div class="launch">
    <p>Quem assiste continua conectado.</p>
    <button class="primary" id="switch" ${disabledIf(!selectedSource() || state.isStarting)}>
      ${state.isStarting ? "Trocando…" : "Trocar"}
    </button>
    <button class="secondary" id="keep-source" ${disabledIf(state.isStarting)}>Cancelar</button>
  </div>`;

function launch() {
  const source = selectedSource();
  const summary = source
    ? `Vai mostrar <strong>${escapeHtml(source.title)}</strong>`
    : "Escolha uma janela ou tela para começar.";
  return `
    <div class="launch">
      <p>${summary}</p>
      <button class="primary" id="start" ${disabledIf(!source || state.isStarting)}>
        ${state.isStarting ? "Abrindo sala…" : "Transmitir"}
      </button>
    </div>`;
}
