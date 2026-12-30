import type { Friend } from "../backend";
import { hosts, guests } from "../friends";
import { disabledIf, each, escapeHtml, when } from "../html";
import { state } from "../state";

export const friendsToWatch = () =>
  when(
    hosts().length,
    `<h2>Seus amigos</h2>
    <ul class="friends">${each(hosts(), hostRow)}</ul>
    <h2>Outra sala</h2>`,
  );

function hostRow({ id, name }: Friend) {
  const isJoining = state.joinStep !== "idle";
  const label = isJoining && state.joiningFriend === id ? "Procurando…" : "Assistir";
  return `
    <li>
      <strong>${escapeHtml(name)}</strong>
      <button class="quiet" data-forget-host="${id}" ${disabledIf(isJoining)}>Remover</button>
      <button class="primary" data-watch-friend="${id}" ${disabledIf(isJoining)}>${label}</button>
    </li>`;
}

export const friendsAllowed = () =>
  when(
    guests().length,
    `<h2>Entram sem pedir</h2>
    <ul class="allowed">${each(guests(), guestRow)}</ul>`,
  );

const guestRow = ({ id, name }: Friend) => `
  <li>
    <span>${escapeHtml(name)}</span>
    <button class="quiet" data-stop-letting-watch="${id}">Remover</button>
  </li>`;
