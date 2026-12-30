import { backend } from "./backend";
import { escapeHtml, when } from "./html";
import { state, type View } from "./state";
import { diagnosis } from "./views/diagnosis";
import { live } from "./views/live";
import { navigation } from "./views/navigation";
import { preview, sourcePicker } from "./views/source-picker";
import { watch } from "./views/watch";

const NOTICE_DURATION_MS = 4000;

export const app = document.querySelector<HTMLDivElement>("#app")!;

const views: Record<View, () => string> = {
  share: () => (state.isLive ? live() : sourcePicker()),
  watch,
  check: diagnosis,
};

export function render() {
  const restoreFocus = rememberFocus();
  app.innerHTML = `
    ${navigation()}
    <main class="${state.view}">${views[state.view]()}</main>
    ${when(backend.isDemo, '<div class="demo">Demonstração: os dados não são reais</div>')}
    <div class="notice" role="status">${escapeHtml(state.notice)}</div>`;
  restoreFocus();
}

export function renderIfViewing(view: View) {
  if (state.view === view) render();
}

export function showThumbnail(sourceId: string) {
  const source = state.sources.find(({ id }) => id === sourceId);
  const current = app.querySelector(`[data-source="${sourceId}"] .thumb`);
  if (source && current) current.outerHTML = preview(source);
}

let noticeTimer = 0;

export function notify(text: string) {
  state.notice = text;
  render();
  clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(clearNotice, NOTICE_DURATION_MS);
}

function clearNotice() {
  state.notice = "";
  app.querySelector(".notice")!.textContent = "";
}

function rememberFocus() {
  const focused = document.activeElement;
  const selector = focused instanceof HTMLElement ? selectorOf(focused) : null;
  const caret = focused instanceof HTMLInputElement ? focused.selectionStart : null;

  return () => {
    if (!selector) return;
    const element = app.querySelector<HTMLElement>(selector);
    element?.focus();
    if (element instanceof HTMLInputElement && caret !== null) {
      element.setSelectionRange(caret, caret);
    }
  };
}

function selectorOf(element: HTMLElement) {
  if (element.id) return `#${element.id}`;
  const [data] = Object.entries(element.dataset);
  return data ? `[data-${data[0]}="${data[1]}"]` : null;
}
