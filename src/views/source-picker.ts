import type { Quality, Source, SourceKind } from "../backend";
import { disabledIf, each, escapeHtml } from "../html";
import { selectedSource, state } from "../state";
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
    ${soundSetup()}
    ${launch()}
  </aside>`;

const kindButton = (kind: SourceKind, label: string) => `
  <button data-kind="${kind}" aria-pressed="${state.sourceKind === kind}">${label}</button>`;

const sourceButton = ({ id, kind, title, detail }: Source) => `
  <button class="source" data-source="${id}" aria-pressed="${id === state.selectedId}">
    <span class="thumb ${kind}"><i></i></span>
    <strong>${escapeHtml(title)}</strong>
    <small>${escapeHtml(detail)}</small>
  </button>`;

const qualityButton = (setting: keyof Quality, value: number, label: string) => `
  <button data-${setting}="${value}" aria-pressed="${state.quality[setting] === value}">${label}</button>`;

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
