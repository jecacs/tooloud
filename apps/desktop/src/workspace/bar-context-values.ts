import type { Clef, MeasureHead } from "@too-loud/notation-adapter";
import {
  type BarContextChoice,
  type BarContextDraft,
  type BarContextKind,
  barContextMeterChoices,
} from "../editor/editor.ts";

export const BAR_CONTEXT_LABELS = {
  meter: "Time signature",
  key: "Key signature",
  clef: "Clef",
} as const satisfies Record<BarContextKind, string>;

export const CLEF_LABELS = {
  treble: "Treble",
  bass: "Bass",
  alto: "Alto",
  tenor: "Tenor",
  trebleOctaveDown: "Treble, octave down",
  bassOctaveDown: "Bass, octave down",
  percussion: "Percussion",
} as const satisfies Record<Clef, string>;

export const meterName = ({ beats, unit }: NonNullable<MeasureHead["meter"]>) => `${beats}/${unit}`;

function keyName(fifths: number): string {
  if (fifths === 0) return "0 (no sharps or flats)";
  const sign = fifths > 0 ? "+" : "−";
  const count = Math.abs(fifths);
  const direction = fifths > 0 ? "sharp" : "flat";
  return `${sign}${count} ${direction}${count === 1 ? "" : "s"}`;
}

interface Value {
  readonly value: string;
  readonly label: string;
}

interface Option extends Value {
  readonly choice: BarContextChoice;
}

interface Values {
  readonly current: Value;
  readonly options: readonly Option[];
  readonly inherited?: string | undefined;
}

const keyOptions: readonly Option[] = Array.from({ length: 15 }, (_, index) => {
  const fifths = index - 7;
  return { value: String(fifths), label: keyName(fifths), choice: { kind: "key", fifths } };
});

const pitchedClefs = ["treble", "bass", "alto", "tenor", "trebleOctaveDown", "bassOctaveDown"] as const;
const clefOptions: readonly Option[] = pitchedClefs.map((clef) => ({
  value: clef,
  label: CLEF_LABELS[clef],
  choice: { kind: "clef", clef },
}));

export function barContextValues({ kind, bar, measure, number }: BarContextDraft): Values {
  switch (kind) {
    case "meter": {
      const meter = measure.meter;
      const label = meter ? meterName(meter) : "Unmetered";
      const options = barContextMeterChoices(bar, measure).map(({ beats, unit }): Option => {
        const name = meterName({ beats, unit });
        return { value: name, label: name, choice: { kind, beats, unit } };
      });
      return { current: { value: meter ? label : "", label }, options };
    }
    case "key": {
      const previous = bar.inheritedKey;
      const removable = number > 1 && bar.explicitKey === true && previous !== undefined;
      return {
        current: { value: String(bar.writtenKey), label: keyName(bar.writtenKey) },
        options: removable
          ? [...keyOptions, { value: "inherit", label: "Inherit previous", choice: { kind, fifths: "inherit" } }]
          : keyOptions,
        inherited: removable ? keyName(previous) : undefined,
      };
    }
    case "clef": {
      const previous = bar.inheritedClef;
      const removable = number > 1 && bar.explicitClef === true && previous !== undefined;
      return {
        current: { value: bar.clef, label: CLEF_LABELS[bar.clef] },
        options: removable
          ? [...clefOptions, { value: "inherit", label: "Inherit previous", choice: { kind, clef: "inherit" } }]
          : clefOptions,
        inherited: removable ? CLEF_LABELS[previous] : undefined,
      };
    }
  }
}
