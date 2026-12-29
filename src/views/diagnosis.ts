import type { Check, Level } from "../backend";
import { disabledIf, each, escapeHtml, when } from "../html";
import { problemCount, state } from "../state";

const levelLabels: Record<Level, string> = {
  ok: "OK",
  warn: "Atenção",
  fail: "Problema",
};

export const diagnosis = () => `
  <section class="report">
    <header>
      <h1 aria-live="polite">${summary()}</h1>
      <div class="actions">
        <button class="secondary" id="copy-report" ${disabledIf(state.isChecking)}>Copiar relatório</button>
        <button class="primary" id="run-checks" ${disabledIf(state.isChecking)}>Rodar diagnóstico</button>
      </div>
    </header>
    <div class="areas">${each(areas(), areaSection)}</div>
  </section>`;

function summary() {
  if (state.isChecking) return "Verificando seu PC";
  if (state.checks.some((check) => check.level === "fail")) return "Algo impede a transmissão";
  if (problemCount() > 0) return "Pronto para transmitir, com avisos";
  return "Tudo pronto para transmitir";
}

const areas = () => [...new Set(state.checks.map((check) => check.area))];

const areaSection = (area: string) => `
  <div>
    <h2>${area}</h2>
    <ul>
      ${each(
        state.checks.filter((check) => check.area === area),
        checkItem,
      )}
    </ul>
  </div>`;

const checkItem = ({ level, name, result, fix }: Check) => `
  <li class="${level}">
    <i role="img" aria-label="${levelLabels[level]}"></i>
    <span>${escapeHtml(name)}</span>
    <b>${escapeHtml(result)}</b>
    ${when(fix, `<p>${escapeHtml(fix ?? "")}</p>`)}
  </li>`;

export const reportText = () =>
  state.checks.map(({ level, area, name, result }) => `[${level}] ${area} / ${name}: ${result}`).join("\n");
