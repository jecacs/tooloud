import type { Pitch } from "@too-loud/notation-adapter";
import type { Editor } from "../editor/editor.ts";

const STEPS: Readonly<Record<Pitch["step"], number>> = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const START_TIMEOUT_MS = 5000;
const LEAD_SECONDS = 0.03;
const NOTE_SECONDS = 0.2;
const GAP_SECONDS = 0.035;
const PEAK = 0.08;
const noop = () => {};

let stopActive: (() => void) | undefined;

function scoreIsPlaying(editor: Editor): boolean {
  const { phase } = editor.playback();
  return phase === "starting" || phase === "playing";
}

/** Plays an ordered set of sounding open pitches from a Play button gesture. */
export function auditionTuning(
  editor: Editor,
  pitches: readonly Pitch[],
  onError: (message: string) => void,
): () => void {
  stopActive?.();
  const page = editor.state()?.page;
  if (!page || scoreIsPlaying(editor)) return noop;
  const { score, staff } = page;
  const part = score.parts.find(({ staves }) => staves.some((candidate) => candidate.staff === staff));
  if (part?.instrument.kind !== "fretted") return noop;

  const track = editor.trackPreview(score, part.part);
  if (!track) return noop;
  const tracks = score.parts.flatMap(({ part }) => editor.trackPreview(score, part) ?? []);
  const master = editor.previewLevel();
  const settings = track.snapshot();
  if (master.muted || settings.muted || (!settings.solo && tracks.some((track) => track.snapshot().solo))) return noop;
  const level = (master.volume / 100) * (settings.volume / 100);
  if (level === 0) return noop;

  if (pitches.length < 1 || pitches.length > 9) return noop;
  const keys = pitches.map(({ step, octave, alteration }) => (octave + 1) * 12 + STEPS[step] + alteration);
  if (keys.some((key) => !Number.isInteger(key) || key < 0 || key > 127)) return noop;

  let context: AudioContext;
  try {
    if (typeof AudioContext !== "function") throw new Error("Audio output is unavailable.");
    context = new AudioContext();
  } catch {
    onError("Audio output is unavailable.");
    return noop;
  }

  const nodes: AudioNode[] = [];
  const unsubscribe: (() => void)[] = [];
  let lastSource: OscillatorNode | undefined;
  let timer: ReturnType<typeof setTimeout>;
  let cancel = noop;
  const cancelled = new Promise<void>((resolve) => {
    cancel = resolve;
  });
  const stop = () => {
    if (stopActive !== stop) return;
    stopActive = undefined;
    cancel();
    clearTimeout(timer);
    context.onstatechange = null;
    if (lastSource) lastSource.onended = null;
    for (const remove of unsubscribe) remove();
    for (const node of nodes) node.disconnect();
    if (context.state !== "closed") void context.close().catch(noop);
  };
  const fail = (message: string) => {
    if (stopActive !== stop) return;
    stop();
    onError(message);
  };
  const checkCurrent = (): boolean => {
    if (stopActive !== stop) return false;
    const currentPage = editor.state()?.page;
    if (
      currentPage?.score !== score ||
      currentPage.staff !== staff ||
      editor.trackPreview(score, part.part) !== track ||
      scoreIsPlaying(editor)
    ) {
      stop();
      return false;
    }
    return true;
  };

  stopActive = stop;
  unsubscribe.push(editor.subscribe(checkCurrent), editor.subscribePlayback(checkCurrent), editor.subscribeLevel(stop));
  for (const handle of tracks) unsubscribe.push(handle.subscribe(stop));

  void (async () => {
    try {
      timer = setTimeout(() => fail("Tuning preview did not start in time."), START_TIMEOUT_MS);
      // WebKit requires resume within the initiating user gesture.
      await Promise.race([context.resume(), cancelled]);
      if (!checkCurrent()) return;
      clearTimeout(timer);
      if (context.state !== "running") {
        fail("Audio output could not start.");
        return;
      }
      context.onstatechange = () => {
        if (context.state !== "running") fail("Audio output was interrupted.");
      };

      const stereo = context.createChannelMerger(2);
      nodes.push(stereo);
      stereo.connect(context.destination);
      const pan = settings.pan / 100;
      const channels = [level * (1 - Math.max(0, pan)), level * (1 + Math.min(0, pan))].map((gain, index) => {
        const channel = context.createGain();
        nodes.push(channel);
        channel.gain.value = gain;
        channel.connect(stereo, 0, index);
        return channel;
      });

      const first = context.currentTime + LEAD_SECONDS;
      let end = first;
      for (const [index, key] of keys.entries()) {
        const source = context.createOscillator();
        nodes.push(source);
        const envelope = context.createGain();
        nodes.push(envelope);
        source.type = "triangle";
        source.frequency.value = 440 * 2 ** ((key - 69) / 12);
        const start = first + index * (NOTE_SECONDS + GAP_SECONDS);
        end = start + NOTE_SECONDS;
        envelope.gain.setValueAtTime(0, start);
        envelope.gain.linearRampToValueAtTime(PEAK, start + 0.006);
        envelope.gain.setValueAtTime(PEAK, end - 0.035);
        envelope.gain.linearRampToValueAtTime(0, end);
        source.connect(envelope);
        for (const channel of channels) envelope.connect(channel);
        if (context.currentTime >= start) throw new Error("Tuning preview could not schedule audio in time.");
        source.start(start);
        source.stop(end);
        lastSource = source;
      }
      if (lastSource) lastSource.onended = stop;
      // The final onended normally releases the graph. Still bound its lifetime if the event is lost.
      timer = setTimeout(stop, Math.ceil((end - context.currentTime) * 1000) + 100);
    } catch (error) {
      fail(error instanceof Error ? error.message : "Tuning preview failed.");
    }
  })();
  return stop;
}
