import { each, escapeHtml, when } from "../html";
import { ALL_PROGRAMS, isMissingProgram, programNames, programOption } from "../sound";
import { state } from "../state";

export const soundSetup = () => `
  <h2>Som</h2>
  <div class="switch" role="group" aria-label="Enviar som">
    ${soundButton("on", "Ligado", state.sound.isOn)}
    ${soundButton("off", "Desligado", !state.sound.isOn)}
  </div>
  ${when(state.sound.isOn, state.sound.automatic ? automaticSource() : programPicker())}`;

const soundButton = (value: string, label: string, isPressed: boolean) => `
  <button data-sound="${value}" aria-pressed="${isPressed}">${label}</button>`;

const automaticSource = () => `
  <p class="hint">${
    state.sourceKind === "window"
      ? "Vai só o som do programa escolhido."
      : "Vai o som do PC todo, menos o do Discord."
  }</p>`;

const programPicker = () => `
  <div class="field">
    <label for="sound-program">De onde vem o som</label>
    <select id="sound-program">
      ${when(state.sourceKind === "window", option("", "Escolha o programa"))}
      ${option(ALL_PROGRAMS, "PC todo, menos o Discord")}
      ${each(programNames(), (name) => option(programOption(name), name))}
    </select>
    ${when(
      isMissingProgram(),
      '<p class="hint">Sem escolher, a transmissão vai sem som. Aparecem aqui os programas que estão tocando algo.</p>',
    )}
  </div>`;

const option = (value: string, label: string) => `
  <option value="${escapeHtml(value)}" ${when(value === state.sound.option, "selected")}>${escapeHtml(label)}</option>`;
