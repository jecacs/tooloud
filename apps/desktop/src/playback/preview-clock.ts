export interface FramePass {
  readonly index: number;
  readonly base: number;
  readonly start: number;
  readonly threshold: number;
}

interface PhasePeriod {
  readonly whole: number;
  readonly increment: number;
  readonly denominator: number;
  readonly firstToken: number;
}

export function checkedFrame(frame: number): number {
  if (!Number.isSafeInteger(frame) || frame < 0) throw new Error("MIDI preview exceeded the output clock range.");
  return frame;
}

/** Evaluates both the queued and audible passes on the same captured score phase. */
export class PreviewClock {
  private readonly phase:
    | { readonly divisor: bigint; readonly period: bigint; readonly firstToken: number }
    | undefined;

  constructor(
    private readonly length: number,
    phase?: PhasePeriod,
  ) {
    if (phase) {
      const divisor = BigInt(phase.denominator);
      this.phase = {
        divisor,
        period: BigInt(phase.whole) * divisor + BigInt(phase.increment),
        firstToken: phase.firstToken,
      };
    }
  }

  atElapsed(elapsed: number): FramePass {
    checkedFrame(elapsed);
    const phase = this.phase;
    if (!phase) {
      const base = elapsed - (elapsed % this.length);
      return { index: base / this.length, base, start: base, threshold: 1 };
    }
    const { divisor, period, firstToken } = phase;
    const index = ((BigInt(elapsed) + 1n) * divisor - 1n - BigInt(firstToken)) / period;
    return this.atPass(checkedFrame(Number(index)));
  }

  atPass(index: number): FramePass {
    checkedFrame(index);
    const phase = this.phase;
    if (!phase) {
      const base = checkedFrame(index * this.length);
      return { index, base, start: base, threshold: 1 };
    }
    const numerator = BigInt(index) * phase.period;
    const base = checkedFrame(Number(numerator / phase.divisor));
    const threshold = Number(phase.divisor - (numerator % phase.divisor));
    const start = checkedFrame(base + Number(phase.firstToken >= threshold));
    return { index, base, start, threshold };
  }

  /** Project a score edge onto a pass-local axis, anchored at the first bar. */
  static within(pass: FramePass, relativeFrame: number, token: number): number {
    return relativeFrame + Number(token >= pass.threshold) - (pass.start - pass.base);
  }
}
