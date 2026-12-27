import type { BarView, Instrument, Name, PartView, ScoreWindow, StaffView } from "@too-loud/notation-adapter";
import type { Page, StructureAction } from "../session/protocol.ts";
import { currentTuningPreset, guitarSetup } from "./tuning.ts";

const MAX_GUITAR_PARTS = 8;
const PRESET_STRINGS = { guitar: 6, electricGuitar6: 6, electricGuitar7: 7, electricGuitar8: 8, electricGuitar9: 9 };

export function staffVoices(staff: StaffView | undefined): readonly number[] {
  const slots = staff?.bars[0]?.voices;
  if (!Array.isArray(slots)) return [];
  const voices = slots.map((slot) => slot?.voice);
  return voices.every((voice) => Number.isSafeInteger(voice) && voice > 0) && new Set(voices).size === voices.length
    ? voices.sort((a, b) => a - b)
    : [];
}

export function voiceForStaff(score: ScoreWindow, staff: Name, requested: number): number {
  const owner = score.parts.flatMap(({ staves }) => staves).find((candidate) => candidate.staff === staff);
  const voices = staffVoices(owner);
  return voices.includes(requested) ? requested : voices.includes(1) ? 1 : (voices[0] ?? 1);
}

export function guitarPartSetup(part: PartView | undefined) {
  const staff = part?.staves.length === 1 ? part.staves[0] : undefined;
  const voices = staffVoices(staff);
  return voices.includes(1) && voices.every((voice) => voice <= 4) ? guitarSetup(part?.instrument) : null;
}

interface StaffTopology {
  readonly staff: Name;
  readonly voices: readonly number[];
}

interface PartTopology {
  readonly part: Name;
  readonly instrument: Instrument;
  readonly staves: readonly StaffTopology[];
}

/** Checks ordered owners and consistent numbered slots throughout the projected window. */
export function partTopology(score: ScoreWindow): readonly PartTopology[] | null {
  if (!score.measures.length || !score.parts.length) return null;
  const parts: PartTopology[] = [];
  const names = new Set<Name>();
  const claim = (name: unknown): name is Name => {
    if (typeof name !== "string" || !name || names.has(name)) return false;
    names.add(name);
    return true;
  };
  const first = score.measures[0]?.number;
  if (
    first === undefined ||
    !Number.isSafeInteger(first) ||
    first < 1 ||
    !Number.isSafeInteger(score.measureCount) ||
    first + score.measures.length - 1 > score.measureCount ||
    !score.measures.every((head, index) => head?.number === first + index && claim(head.measure))
  )
    return null;

  for (const part of score.parts) {
    if (!claim(part?.part) || !Array.isArray(part.staves) || !part.staves.length || !part.instrument) return null;
    const projected: readonly StaffView[] = part.staves;
    const staves: StaffTopology[] = [];
    for (const staff of projected) {
      if (!claim(staff?.staff) || !Array.isArray(staff.bars) || staff.bars.length !== score.measures.length)
        return null;
      const voices = staffVoices(staff);
      const bars: readonly BarView[] = staff.bars;
      if (
        !voices.length ||
        !bars.every(
          (bar, index) =>
            bar?.measure === score.measures[index]?.measure &&
            Array.isArray(bar.ladder) &&
            Array.isArray(bar.voices) &&
            bar.voices.length === voices.length &&
            bar.voices.every(
              (slot: BarView["voices"][number]) =>
                slot && voices.includes(slot.voice) && Array.isArray(slot.cells) && slot.cells.length > 0,
            ) &&
            new Set(bar.voices.map(({ voice }: BarView["voices"][number]) => voice)).size === voices.length,
        )
      )
        return null;
      staves.push({ staff: staff.staff, voices });
    }
    parts.push({ part: part.part, instrument: part.instrument, staves });
  }
  return parts;
}

export function supportedGuitarScore(score: ScoreWindow): boolean {
  return score.parts.length <= MAX_GUITAR_PARTS && partTopology(score) !== null && score.parts.every(guitarPartSetup);
}

/** Snapshot plain wire values instead of holding a window-owned request object. */
export function structureAction(page: Page, action: StructureAction): StructureAction | null {
  const { parts } = page.score;
  const index = parts.findIndex(({ staves }) => staves[0]?.staff === page.staff);
  const part = parts[index];
  if (!part?.staves.some((staff) => staffVoices(staff).includes(page.voice))) return null;
  if (action.do === "addVoice") {
    const { staff, voice } = action;
    return staff === page.staff &&
      Number.isInteger(voice) &&
      voice >= 2 &&
      voice <= 4 &&
      !staffVoices(part.staves[0]).includes(voice)
      ? Object.freeze({ do: "addVoice", staff, voice })
      : null;
  }
  if (action.part !== part.part) return null;
  switch (action.do) {
    case "addGuitar":
      return parts.length < MAX_GUITAR_PARTS && Object.hasOwn(PRESET_STRINGS, action.preset)
        ? Object.freeze({ do: "addGuitar", part: action.part, preset: action.preset })
        : null;
    case "movePart":
      return (action.direction === "up" && index > 0) || (action.direction === "down" && index < parts.length - 1)
        ? Object.freeze({ do: "movePart", part: action.part, direction: action.direction })
        : null;
    case "deletePart":
      return parts.length > 1 && action.confirmed === true
        ? Object.freeze({ do: "deletePart", part: action.part, confirmed: true })
        : null;
    default:
      return null;
  }
}

export function samePartTopology(before: PartTopology, after: PartTopology): boolean {
  return (
    before.part === after.part &&
    JSON.stringify(before.instrument) === JSON.stringify(after.instrument) &&
    JSON.stringify(before.staves) === JSON.stringify(after.staves)
  );
}

export function structureLanding(action: StructureAction, before: Page, current: Page) {
  const parts = before.score.parts;
  const at = parts.findIndex(({ staves }) => staves[0]?.staff === before.staff);
  const staff =
    action.do === "addGuitar"
      ? current.score.parts.at(-1)?.staves[0]?.staff
      : action.do === "deletePart"
        ? (parts[at + 1] ?? parts[at - 1])?.staves[0]?.staff
        : before.staff;
  const voice = action.do === "addVoice" ? action.voice : action.do === "movePart" ? before.voice : 1;
  return staff ? { staff, voice } : null;
}

export function matchesStructure(action: StructureAction, before: Page, after: Page): boolean {
  const original = partTopology(before.score);
  const changed = partTopology(after.score);
  const landing = structureLanding(action, before, after);
  if (!original || !changed || !landing || landing.staff !== after.staff || landing.voice !== after.voice) return false;
  const expected = [...original];
  const at = expected.findIndex(({ staves }) => staves[0]?.staff === before.staff);
  const owner = expected[at];
  const staff = owner?.staves[0];
  if (!owner || !staff) return false;

  switch (action.do) {
    case "addGuitar": {
      const added = after.score.parts.at(-1);
      const addedStaff = added?.staves[0];
      const topology = changed.at(-1);
      const setup = guitarPartSetup(added);
      const electric = action.preset !== "guitar";
      if (
        !topology ||
        !addedStaff ||
        !setup ||
        (setup.electricGuitar === true) !== electric ||
        setup.capo !== 0 ||
        setup.highestFret !== (electric ? 24 : 22) ||
        setup.strings.length !== PRESET_STRINGS[action.preset] ||
        currentTuningPreset(setup.strings.map(({ open }) => open)) !== "standard" ||
        staffVoices(addedStaff).length !== 1 ||
        original.some(
          ({ part, staves }) => part === topology.part || staves.some(({ staff }) => staff === addedStaff.staff),
        ) ||
        !blankVoice(addedStaff, 1)
      )
        return false;
      expected.push(topology);
      break;
    }
    case "movePart": {
      const to = at + (action.direction === "up" ? -1 : 1);
      const neighbor = expected[to];
      if (!neighbor) return false;
      expected[at] = neighbor;
      expected[to] = owner;
      break;
    }
    case "deletePart":
      expected.splice(at, 1);
      break;
    case "addVoice": {
      const target = after.score.parts[at]?.staves[0];
      if (!target || !blankVoice(target, action.voice)) return false;
      expected[at] = {
        ...owner,
        staves: [{ ...staff, voices: [...staff.voices, action.voice].sort((a, b) => a - b) }],
      };
      break;
    }
  }
  return (
    expected.length === changed.length &&
    expected.every((part, index) => {
      const received = changed[index];
      return !!received && samePartTopology(part, received);
    })
  );
}

/** Empty restored slots have no affected note span for the Rust history caret to follow. */
export function restoredEmptyVoice(before: Page, after: Page): { staff: Name; voice: number } | null {
  const original = partTopology(before.score);
  const current = partTopology(after.score);
  if (!original || !current || original.length !== current.length) return null;
  let slot: { staff: Name; voice: number } | null = null;
  for (const [index, part] of original.entries()) {
    const received = current[index];
    if (!received) return null;
    if (samePartTopology(part, received)) continue;
    const view = after.score.parts[index];
    const staff = view?.staves[0];
    const old = part.staves[0];
    const next = received.staves[0];
    if (slot || !staff || !old || !next || !guitarPartSetup(view) || next.voices.length !== old.voices.length + 1)
      return null;
    const added = next.voices.find((voice) => !old.voices.includes(voice));
    if (
      !added ||
      added < 2 ||
      !blankVoice(staff, added) ||
      !samePartTopology(
        { ...part, staves: [{ ...old, voices: [...old.voices, added].sort((a, b) => a - b) }] },
        received,
      )
    )
      return null;
    slot = { staff: staff.staff, voice: added };
  }
  return slot;
}

function blankVoice(staff: StaffView, voice: number): boolean {
  return staff.bars.every((bar) =>
    bar.voices.find((slot) => slot.voice === voice)?.cells.every((cell) => cell?.kind === "space"),
  );
}
