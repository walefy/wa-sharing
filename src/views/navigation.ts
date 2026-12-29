import { accents } from "../accents";
import { each, when } from "../html";
import { problemCount, state, type View } from "../state";

const tabs: { view: View; label: string; icon: string }[] = [
  {
    view: "share",
    label: "Transmitir",
    icon: '<path d="M3 4h18v12H3zM8 20h8M12 13V7m-3 3 3-3 3 3"/>',
  },
  {
    view: "watch",
    label: "Assistir",
    icon: '<path d="M3 4h18v12H3zM8 20h8M10 7.5v5l4.5-2.5z"/>',
  },
  {
    view: "check",
    label: "Diagnóstico",
    icon: '<path d="M2 12h5l3-8 4 16 3-8h5"/>',
  },
];

export const navigation = () => `
  <nav class="rail">
    <div class="brand" aria-label="WA Sharing"><i></i><i></i></div>
    ${each(tabs, tabButton)}
    <div class="accents" role="group" aria-label="Cor do app">
      ${each(Object.entries(accents), accentButton)}
    </div>
  </nav>`;

const tabButton = ({ view, label, icon }: (typeof tabs)[number]) => `
  <button class="nav-item" data-view="${view}" ${when(state.view === view, 'aria-current="page"')}>
    <svg viewBox="0 0 24 24" aria-hidden="true">${icon}</svg>
    <span>${label}</span>
    ${when(view === "check", problemBadge())}
  </button>`;

function problemBadge() {
  const count = problemCount();
  return when(!state.isChecking && count, `<b class="count" aria-label="${count} avisos">${count}</b>`);
}

const accentButton = ([name, color]: [string, string]) => `
  <button
    data-accent="${name}"
    style="--swatch:${color}"
    aria-label="${name}"
    title="${name}"
    aria-pressed="${state.accent === name}"
  ></button>`;
