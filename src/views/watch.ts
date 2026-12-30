import { disabledIf, escapeHtml, when } from "../html";
import { type JoinStep, state } from "../state";

const joinLabels: Record<JoinStep, string> = {
  idle: "Entrar",
  searching: "Procurando sala…",
  waiting: "Aguardando aceite…",
};

export const watch = () => (state.isWatching ? watching() : joinForm());

const watching = () => `
  <section class="join">
    <h1>Você está assistindo</h1>
    <p>O vídeo abriu em outra janela. Dê dois cliques nele para usar a tela cheia.</p>
    <div class="volume">
      <label for="volume">Volume</label>
      <input id="volume" type="range" min="0" max="100" value="${state.volume}">
    </div>
    <button class="danger" id="leave">Sair da sala</button>
  </section>`;

const joinForm = () => `
  <section class="join">
    <h1>Entrar em uma sala</h1>
    <p>Cole o código que seu amigo enviou. Ele precisa aceitar sua entrada.</p>
    <form id="join">
      <label for="name">Seu nome</label>
      <div>
        <input id="name" maxlength="24" autocomplete="off" value="${escapeHtml(state.name)}" required>
      </div>
      <label for="code">Código da sala</label>
      <div>
        <input id="code" autocomplete="off" spellcheck="false" value="${escapeHtml(state.joinCode)}" required>
        <button class="primary" ${disabledIf(state.joinStep !== "idle")}>${joinLabels[state.joinStep]}</button>
      </div>
      ${when(state.joinError, `<p class="join-error" role="alert">${escapeHtml(state.joinError)}</p>`)}
    </form>
  </section>`;
