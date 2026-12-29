import type { ScoreChoice } from "../session/protocol.ts";

export const SCORES = [
  { choice: "guitar", title: "Guitar, 8 empty bars", tab: "Guitar" },
  { choice: "electricGuitar6", title: "Electric guitar, 6 strings", tab: "Electric 6" },
  { choice: "electricGuitar7", title: "Electric guitar, 7 strings", tab: "Electric 7" },
  { choice: "electricGuitar8", title: "Electric guitar, 8 strings", tab: "Electric 8" },
  { choice: "electricGuitar9", title: "Electric guitar, 9 strings", tab: "Electric 9" },
  { choice: "bass4", title: "Bass, 4 strings", tab: "Bass" },
  { choice: "longGuitar", title: "Guitar riff, 256 bars", tab: "Guitar riff" },
  { choice: "guitarDuo", title: "Guitar duo, 20 bars", tab: "Guitar duo" },
  { choice: "piano", title: "Piano", tab: "Piano" },
  { choice: "percussion", title: "Drums", tab: "Drums" },
  { choice: "clarinet", title: "Clarinet in B♭", tab: "Clarinet in B♭" },
] as const satisfies readonly { readonly choice: ScoreChoice; readonly title: string; readonly tab: string }[];
