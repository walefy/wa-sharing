import "@fontsource/chakra-petch/600.css";
import "@fontsource/chakra-petch/700.css";
import "@fontsource/barlow/400.css";
import "@fontsource/barlow/500.css";
import "@fontsource/barlow/600.css";
import "./style.css";
import { backend, type Check, type JoinRequest, type Quality, type Source, type Stats } from "./backend";

type View = "share" | "watch" | "check";
const accents: Record<string, string> = { Cereja: "#ff3d68", Laranja: "#ff7a2f", Ciano: "#35d0e6", Roxo: "#a77bff" };
const state = {
  view: "share" as View, tab: "window" as Source["kind"], sources: [] as Source[], picked: "",
  quality: { height: 1080, fps: 60 } as Quality,
  live: false, busy: false, stats: null as Stats | null, checks: [] as Check[], checking: false, notice: "",
  requests: [] as JoinRequest[], watching: false, joining: "" as "" | "searching" | "waiting", joinError: "", joinCode: "", name: localStorage.getItem("name") ?? "",
};
const app = document.querySelector<HTMLDivElement>("#app")!;
// Títulos de janelas e nomes vêm de fora: sempre escapar.
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const icons = {
  share: '<path d="M3 4h18v12H3zM8 20h8M12 13V7m-3 3 3-3 3 3"/>',
  watch: '<path d="M3 4h18v12H3zM8 20h8M10 7.5v5l4.5-2.5z"/>',
  check: '<path d="M2 12h5l3-8 4 16 3-8h5"/>',
};
const icon = (name: View) => `<svg viewBox="0 0 24 24" aria-hidden="true">${icons[name]}</svg>`;
const problems = () => state.checks.filter((c) => c.level !== "ok").length;

function nav() {
  const item = (view: View, label: string) =>
    `<button class="nav-item" data-view="${view}" ${state.view === view ? 'aria-current="page"' : ""}>${icon(view)}<span>${label}</span>${view === "check" && !state.checking && problems() ? `<b class="count" aria-label="${problems()} avisos">${problems()}</b>` : ""}</button>`;
  return `<nav class="rail"><div class="brand" aria-label="WA Sharing"><i></i><i></i></div>
    ${item("share", "Transmitir")}${item("watch", "Assistir")}${item("check", "Diagnóstico")}
    <div class="accents" role="group" aria-label="Cor do app">${Object.entries(accents).map(([name, color]) => `<button data-accent="${name}" style="--swatch:${color}" aria-label="${name}" title="${name}" aria-pressed="${accent === name}"></button>`).join("")}</div></nav>`;
}

function option(key: "height" | "fps", value: number, label: string) {
  return `<button data-${key}="${value}" aria-pressed="${state.quality[key] === value}">${label}</button>`;
}

function picker() {
  const list = state.sources.filter((s) => s.kind === state.tab);
  const picked = state.sources.find((s) => s.id === state.picked);
  return `<section class="stage"><header><h1>O que você quer mostrar?</h1>
      <div class="switch" role="group" aria-label="Tipo de captura"><button data-tab="window" aria-pressed="${state.tab === "window"}">Janelas</button><button data-tab="screen" aria-pressed="${state.tab === "screen"}">Telas</button></div></header>
    <div class="sources">${list.map((s) => `<button class="source" data-source="${s.id}" aria-pressed="${s.id === state.picked}"><span class="thumb ${s.kind}"><i></i></span><strong>${esc(s.title)}</strong><small>${esc(s.detail)}</small></button>`).join("")}</div></section>
  <aside class="setup"><h2>Qualidade</h2>
    <div class="field"><span>Resolução</span><div class="switch">${option("height", 720, "720p")}${option("height", 1080, "1080p")}</div></div>
    <div class="field"><span>Quadros por segundo</span><div class="switch">${option("fps", 30, "30")}${option("fps", 60, "60")}</div></div>
    <div class="launch"><p>${picked ? `Vai mostrar <strong>${esc(picked.title)}</strong>` : "Escolha uma janela ou tela para começar."}</p>
    <button class="primary" id="start" ${picked && !state.busy ? "" : "disabled"}>${state.busy ? "Abrindo sala…" : "Transmitir"}</button></div></aside>`;
}

function live() {
  const source = state.sources.find((s) => s.id === state.picked)!;
  const s = state.stats;
  return `<section class="stage"><header><h1>${esc(source.title)}</h1><span class="on-air">Ao vivo</span></header>
    <div class="preview thumb ${source.kind}"><i></i><p>Sem prévia aqui, para poupar o PC.</p></div>
    <dl class="meters"><div><dt>Quadros por segundo</dt><dd>${s ? Math.round(s.fps) : "–"}</dd></div><div><dt>Vídeo</dt><dd>${s ? s.mbps.toFixed(1).replace(".", ",") : "–"} <small>Mbps</small></dd></div><div><dt>Upload total</dt><dd>${s ? (s.mbps * s.viewers.length).toFixed(1).replace(".", ",") : "–"} <small>Mbps</small></dd></div></dl></section>
  <aside class="setup"><h2>Código da sala</h2><output class="code">${esc(s?.code ?? "Criando código…")}</output><button class="secondary" id="copy" ${s?.code ? "" : "disabled"}>Copiar código</button>
    ${s?.ready ? "" : `<p class="opening" role="status">Conectando a sala. Se esta mensagem não sumir em alguns segundos, confira sua internet.</p>`}
    ${state.requests.map((q) => `<div class="request"><p><strong>${esc(q.name)}</strong> quer assistir</p><div><button class="primary" data-accept="${q.id}">Aceitar</button><button class="secondary" data-refuse="${q.id}">Recusar</button></div></div>`).join("")}
    <h2>Assistindo</h2><ul class="viewers">${(s?.viewers ?? []).map((v) => `<li>${esc(v)}</li>`).join("") || "<li class='empty'>Envie o código para alguém entrar.</li>"}</ul>
    <div class="launch"><button class="danger" id="stop">Parar transmissão</button></div></aside>`;
}

const watch = () => state.watching
  ? `<section class="join"><h1>Você está assistindo</h1><p>O vídeo abriu em outra janela. Dê dois cliques nele para usar a tela cheia.</p><button class="danger" id="leave">Sair da sala</button></section>`
  : `<section class="join"><h1>Entrar em uma sala</h1><p>Cole o código que seu amigo enviou. Ele precisa aceitar sua entrada.</p>
  <form id="join"><label for="name">Seu nome</label><div><input id="name" maxlength="24" autocomplete="off" value="${esc(state.name)}" required></div>
  <label for="code">Código da sala</label><div><input id="code" autocomplete="off" spellcheck="false" value="${esc(state.joinCode)}" required><button class="primary" ${state.joining ? "disabled" : ""}>${{ "": "Entrar", searching: "Procurando sala…", waiting: "Aguardando aceite…" }[state.joining]}</button></div>
  ${state.joinError ? `<p class="join-error" role="alert">${esc(state.joinError)}</p>` : ""}</form></section>`;

function diagnosis() {
  const areas = [...new Set(state.checks.map((c) => c.area))];
  const failed = state.checks.some((c) => c.level === "fail");
  const title = state.checking ? "Verificando seu PC" : failed ? "Algo impede a transmissão" : problems() ? "Pronto para transmitir, com avisos" : "Tudo pronto para transmitir";
  const label = { ok: "OK", warn: "Atenção", fail: "Problema" };
  return `<section class="report"><header><h1 aria-live="polite">${title}</h1><div class="actions"><button class="secondary" id="copy-report" ${state.checking ? "disabled" : ""}>Copiar relatório</button><button class="primary" id="rerun" ${state.checking ? "disabled" : ""}>Rodar diagnóstico</button></div></header>
    <div class="areas">${areas.map((a) => `<div><h2>${a}</h2><ul>${state.checks.filter((c) => c.area === a).map((c) => `<li class="${c.level}"><i role="img" aria-label="${label[c.level]}"></i><span>${esc(c.name)}</span><b>${esc(c.result)}</b>${c.fix ? `<p>${esc(c.fix)}</p>` : ""}</li>`).join("")}</ul></div>`).join("")}</div></section>`;
}

function render() {
  const focus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const key = focus?.id ? `#${focus.id}` : focus && Object.entries(focus.dataset)[0] ? `[data-${Object.entries(focus.dataset)[0][0]}="${Object.entries(focus.dataset)[0][1]}"]` : "";
  const caret = focus instanceof HTMLInputElement ? focus.selectionStart : null;
  const body = state.view === "share" ? (state.live ? live() : picker()) : state.view === "watch" ? watch() : diagnosis();
  app.innerHTML = `${nav()}<main class="${state.view}">${body}</main>${backend.demo ? '<div class="demo">Demonstração: os dados não são reais</div>' : ""}<div class="notice" role="status">${esc(state.notice)}</div>`;
  const next = key ? app.querySelector<HTMLElement>(key) : null;
  next?.focus();
  if (next instanceof HTMLInputElement && caret !== null) next.setSelectionRange(caret, caret);
}

let noticeTimer = 0;
function notify(text: string) {
  state.notice = text; render(); clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(() => { state.notice = ""; app.querySelector(".notice")!.textContent = ""; }, 4000);
}
async function copy(text: string, done: string) {
  try { await navigator.clipboard.writeText(text); notify(done); } catch { notify("Não foi possível copiar."); }
}
async function runChecks() {
  if (state.checking) return;
  state.checking = true; state.checks = [];
  try { await backend.diagnose((c) => { state.checks.push(c); if (state.view === "check") render(); }); }
  catch { state.notice = "O diagnóstico parou antes de terminar. Rode de novo."; }
  state.checking = false; if (state.view !== "watch") render();
}
let accent = "Cereja";
function setAccent(name: string) {
  accent = name in accents ? name : "Cereja"; localStorage.setItem("accent", accent);
  document.documentElement.style.setProperty("--accent", accents[accent]);
}

app.addEventListener("click", async (event) => {
  const button = (event.target as Element).closest<HTMLButtonElement>("button");
  if (!button) return;
  const d = button.dataset;
  if (d.view) state.view = d.view as View;
  else if (d.accent) setAccent(d.accent);
  else if (d.tab) { state.tab = d.tab as Source["kind"]; state.picked = ""; }
  else if (d.source) state.picked = d.source;
  else if (d.height) state.quality.height = Number(d.height) as Quality["height"];
  else if (d.fps) state.quality.fps = Number(d.fps) as Quality["fps"];
  else if (button.id === "start") {
    state.busy = true; render();
    try { await backend.start(state.picked, state.quality); state.live = true; state.stats = await backend.stats(); }
    catch (e) { state.busy = false; return notify(failure(e)); }
    state.busy = false;
  } else if (button.id === "stop") { await backend.stop(); return shareEnded(null); }
  else if (button.id === "leave") { await backend.leave(); state.watching = false; }
  else if (d.accept || d.refuse) {
    const id = (d.accept ?? d.refuse)!;
    state.requests = state.requests.filter((q) => q.id !== id);
    await backend.answer(id, Boolean(d.accept));
  }
  else if (button.id === "copy") return copy(state.stats?.code ?? "", "Código copiado");
  else if (button.id === "copy-report") return copy(state.checks.map((c) => `[${c.level}] ${c.area} / ${c.name}: ${c.result}`).join("\n"), "Relatório copiado");
  else if (button.id === "rerun") return runChecks();
  else return;
  render();
});
app.addEventListener("input", (e) => {
  const t = e.target as HTMLInputElement;
  if (t.id === "code") state.joinCode = t.value;
  if (t.id === "name") { state.name = t.value; localStorage.setItem("name", t.value); }
});
app.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (state.joining) return;
  state.joining = "searching"; state.joinError = ""; render();
  try { await backend.join(state.joinCode, state.name); state.watching = true; } catch (e) { state.joinError = failure(e); }
  state.joining = ""; render();
});
const failure = (e: unknown) => (e instanceof Error ? e.message : String(e));
function shareEnded(reason: string | null) {
  state.live = false; state.stats = null; state.requests = [];
  notify(reason ? `A transmissão parou: ${reason}` : "A transmissão terminou."); loadSources();
}
async function loadSources() {
  state.sources = await backend.sources();
  if (!state.live && !state.sources.some((s) => s.id === state.picked)) state.picked = "";
  if (state.view === "share" && !state.busy) render();
}
backend.listen({
  request(r) { if (state.live) { state.requests.push(r); state.view = "share"; render(); setTimeout(() => { if (state.requests.includes(r)) { state.requests.splice(state.requests.indexOf(r), 1); render(); } }, 75000); } },
  shareEnded,
  joinWaiting() { if (state.joining) { state.joining = "waiting"; render(); } },
  watchEnded(reason) { state.watching = false; notify(reason ?? "Você saiu da sala."); },
});
window.addEventListener("focus", () => { if (state.view === "share" && !state.live && !state.busy) loadSources(); });
setInterval(async () => {
  if (!state.live) return;
  try { state.stats = await backend.stats(); } catch { return; }
  if (state.live && state.view === "share") render();
}, 1000);

setAccent(localStorage.getItem("accent") ?? "Cereja");
render();
loadSources();
runChecks();
