import type { SoundChoice } from "./backend";
import { state } from "./state";

export const ALL_PROGRAMS = "all";
const PROGRAM_PREFIX = "program:";

export const programOption = (name: string) => `${PROGRAM_PREFIX}${name}`;

export const isMissingProgram = () =>
  !state.sound.automatic && !state.sound.option && state.sourceKind === "window";

export function soundChoice(): SoundChoice {
  const { isOn, option } = state.sound;
  const program = option.startsWith(PROGRAM_PREFIX) ? option.slice(PROGRAM_PREFIX.length) : null;
  return { enabled: isOn && !isMissingProgram(), program };
}

export function programNames() {
  const { program } = soundChoice();
  const names = state.sound.programs;
  return program && !names.includes(program) ? [program, ...names] : names;
}
