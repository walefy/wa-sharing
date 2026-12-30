import { joinRoom } from "./actions";
import { backend, type Friend } from "./backend";
import { render } from "./render";
import { state } from "./state";

export const hosts = () => state.friends.filter((friend) => friend.letsMeWatch);

export const guests = () => state.friends.filter((friend) => friend.mayWatchMe);

export async function loadFriends() {
  state.friends = await backend.friends();
  render();
}

export const watchFriend = (friend: Friend["id"]) => joinRoom({ friend });

export async function forgetHost(id: string) {
  await backend.forgetHost(id);
  await loadFriends();
}

export async function stopLettingWatch(id: string) {
  await backend.stopLettingWatch(id);
  await loadFriends();
}
