import { disabledIf, escapeHtml, when } from "../html";
import { friendsToWatch } from "./friends";
import { isWindows } from "../platform";
import { type JoinStep, state } from "../state";

const joinLabels: Record<JoinStep, string> = {
  idle: "Entrar",
  searching: "Procurando sala…",
  waiting: "Aguardando aceite…",
};

export const watch = () => (state.isWatching ? watching() : joinForm());

const fullscreenTip = isWindows
  ? "Para usar a tela cheia, clique nele e aperte Alt+Enter."
  : "Dê dois cliques nele para usar a tela cheia.";
const watchingText = `O vídeo abriu em outra janela. ${fullscreenTip}`;
const reconnectingText = "A conexão caiu. O app tenta voltar por um minuto, sem pedir entrada de novo.";

const watching = () => `
  <section class="join">
    <h1>${state.isReconnecting ? "Reconectando…" : "Você está assistindo"}</h1>
    <p role="status">${state.isReconnecting ? reconnectingText : watchingText}</p>
    <div class="volume">
      <label for="volume">Volume</label>
      <input id="volume" type="range" min="0" max="100" value="${state.volume}">
    </div>
    <button class="danger" id="leave">Sair da sala</button>
  </section>`;

const joinForm = () => `
  <section class="join">
    <h1>Entrar em uma sala</h1>
    ${friendsToWatch()}
    <p>Cole o código que seu amigo enviou. Ele precisa aceitar sua entrada.</p>
    <form id="join">
      <label for="name">Seu nome</label>
      <div>
        <input id="name" maxlength="24" autocomplete="off" value="${escapeHtml(state.name)}" required>
      </div>
      <label for="code">Código da sala</label>
      <div>
        <input id="code" autocomplete="off" spellcheck="false" value="${escapeHtml(state.joinCode)}" required>
        <button class="primary" ${disabledIf(state.joinStep !== "idle")}>${joinLabels[state.joiningFriend ? "idle" : state.joinStep]}</button>
      </div>
      ${when(state.joinError, `<p class="join-error" role="alert">${escapeHtml(state.joinError)}</p>`)}
    </form>
  </section>`;
