import "@fontsource/chakra-petch/600.css";
import "@fontsource/chakra-petch/700.css";
import "@fontsource/barlow/400.css";
import "@fontsource/barlow/500.css";
import "@fontsource/barlow/600.css";
import "./styles/index.css";
import { restoreAccent } from "./accents";
import {
  joinRequested,
  joinWaiting,
  loadSoundPrograms,
  loadSources,
  refreshStats,
  runChecks,
  shareEnded,
  watchEnded,
} from "./actions";
import { backend } from "./backend";
import { listenToUser } from "./events";
import { render } from "./render";
import { state } from "./state";

const STATS_INTERVAL_MS = 1000;
const PROGRAMS_INTERVAL_MS = 2000;

function reloadSourcesOnReturn() {
  const isChoosing = state.view === "share" && !state.isLive && !state.isStarting;
  if (isChoosing) loadSources();
}

restoreAccent();
render();
listenToUser();
backend.listen({ joinRequested, joinWaiting, shareEnded, watchEnded });
window.addEventListener("focus", reloadSourcesOnReturn);
setInterval(refreshStats, STATS_INTERVAL_MS);
setInterval(loadSoundPrograms, PROGRAMS_INTERVAL_MS);
loadSources();
loadSoundPrograms();
runChecks();
