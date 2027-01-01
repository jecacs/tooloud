// Bounded Rust worker adapter for the pinned alphaTab core. The Rust worker
// identifies the format and supplies a GP5 stream or one checked GPIF
// payload in a canonical filesystem or stored ZIP. The adapter opens no paths.
const argumentsForReader = process.argv.slice(2);
const staged = argumentsForReader[0] === "--staged";
const [mode, evidence] = staged ? argumentsForReader.slice(1) : argumentsForReader;
const core = staged ? "./alphaTab.core.mjs" : "../../../node_modules/@coderline/alphatab/dist/alphaTab.core.mjs";
const { Environment, io, meta, model, Settings } = await import(new URL(core, import.meta.url).href);

const MAX_INPUT = 16 * 1024 * 1024 + 1024;
const MAX_OUTPUT = 16 * 1024 * 1024;
const MAX_PROJECTION = 65536;
const MAX_TRACKS = 8;
const MAX_BARS = 1024;
const MAX_EDITABLE_EVENTS_PER_BAR = 128;
const MAX_ELECTRIC_STRINGS = 9;
const STANDARD_GUITAR = [64, 59, 55, 50, 45, 40];
const PICK_VALUES = [1, 2, 4, 8, 16];
const VIBRATO_METERS = new Set(["2/2", "2/4", "3/4", "4/4", "6/8", "9/8", "12/8"]);

const IMPORTER = { gp5: "Guitar Pro 3-5", gpx: "Guitar Pro 6", gpif: "Guitar Pro 7-8" };

class Refusal extends Error {
  constructor(message, location) {
    super(message);
    this.location = location;
  }
}

class TiedNote extends Error {
  constructor(track, bar, voice, beat, sourceVoice) {
    super();
    let sourceBeat = 0;
    for (const previous of voice.beats) {
      if (previous.graceType === 0) sourceBeat++;
      if (previous === beat) break;
    }
    this.location = {
      part: track.index + 1,
      staff: bar.staff.index + 1,
      voice: sourceVoice,
      measure: bar.index + 1,
      element: sourceBeat,
    };
  }
}

class TieLinkError extends Error {
  constructor(location) {
    super();
    this.location = location;
  }
}

function isTied(note) {
  return note.isTieDestination || note.isTieOrigin || note.tieOrigin != null || note.tieDestination != null;
}

function guardGp5Notes(reader) {
  const { readNote, readVoice } = reader;
  insist(
    typeof readNote === "function" && typeof readVoice === "function",
    "The pinned GP5 reader cannot check tie markings and binary voice slots.",
  );
  const voiceSlots = new WeakMap();
  let currentBar;
  let sourceVoice = 0;
  // The reader calls this for both binary voice slots, including an empty one.
  reader.readVoice = function (track, bar) {
    sourceVoice = bar === currentBar ? sourceVoice + 1 : 1;
    currentBar = bar;
    return readVoice.call(this, track, bar);
  };
  // GP5 stores the tie on the continuation. alphaTab can clear an orphaned
  // continuation during chaining, so check the parsed note before that step.
  reader.readNote = function (track, bar, voice, beat, stringIndex) {
    insist(bar === currentBar && sourceVoice <= 2, "The pinned GP5 reader did not identify a binary voice slot.");
    voiceSlots.set(voice, sourceVoice);
    const note = readNote.call(this, track, bar, voice, beat, stringIndex);
    if (note && isTied(note)) throw new TiedNote(track, bar, voice, beat, sourceVoice);
    return note;
  };
  return voiceSlots;
}

function checkGp5Links(score, voiceSlots) {
  for (const track of score.tracks) {
    for (const staff of track.staves) {
      for (const bar of staff.bars) {
        for (const voice of bar.voices) {
          const tied = voice.beats.find((beat) => beat.notes.some(isTied));
          if (tied) throw new TiedNote(track, bar, voice, tied, voiceSlots.get(voice) ?? 0);
        }
      }
    }
  }
}

function insist(condition, message, location) {
  if (!condition) throw new Refusal(message, location);
}

async function sourceBytes() {
  const chunks = [];
  let length = 0;
  for await (const chunk of process.stdin) {
    length += chunk.byteLength;
    insist(length <= MAX_INPUT, "The GP reader input exceeds its byte limit.");
    chunks.push(chunk);
  }
  return Buffer.concat(chunks, length);
}

function readScore(bytes, format) {
  insist(
    meta.version === "1.9.0" && meta.commit === "9f1aa10460df1b326123d28a2222f7b20d081e61",
    "The pinned GP reader is unavailable.",
  );
  insist(Object.hasOwn(IMPORTER, format), "Unknown GP reader mode.");
  const readers = Environment.buildImporters().filter((reader) => reader.name === IMPORTER[format]);
  insist(readers.length === 1, "The pinned format-specific GP reader is unavailable.");
  const settings = new Settings();
  settings.importer.maxDecodingBufferSize = MAX_INPUT;
  const bytesIn = io.ByteBuffer.fromBuffer(bytes);
  const reader = readers[0];
  reader.init(bytesIn, settings);
  const voiceSlots = format === "gp5" ? guardGp5Notes(reader) : null;
  const score = reader.readScore();
  if (voiceSlots) {
    insist(bytesIn.position === bytesIn.length, "The GP5 reader did not consume the complete file.");
    checkGp5Links(score, voiceSlots);
  }
  return score;
}

function project(score, mode, evidence) {
  const paired = evidence === "paired";
  const transitionsVibrato = evidence === "transitionsVibrato";
  const writtenVibrato = evidence === "vibrato" || evidence === "vibratoChangingDynamics" || transitionsVibrato;
  const changingDynamics = evidence === "changingDynamics" || evidence === "vibratoChangingDynamics";
  const transitions = evidence === "transitions" || transitionsVibrato;
  const bends = evidence === "bends";
  const pickStroke = evidence === "pickStroke";
  const paddedBeaming = evidence === "paddedBeaming";
  const beatText = evidence === "beatText";
  const annotations = paddedBeaming || beatText;
  insist(
    !annotations || (mode === "gpif" && score.tracks.length === 1),
    "GP annotation evidence requires one GP7 track.",
  );
  const annotationOwners = annotations
    ? { paddedBeaming, beatText, beats: new Set(), notes: new Set(), marked: 0 }
    : null;
  insist(!writtenVibrato || (mode !== "gp5" && score.tracks.length === 1), "Written GP vibrato requires one track.");
  const vibratoOwners = writtenVibrato ? { beats: new Set(), notes: new Set() } : null;
  insist(!paired || mode === "gpif", "Paired GP requires a GP7 or GP8 score.");
  const pairOwners = paired ? { beats: new Set(), notes: new Set() } : null;
  insist(!transitions || (mode === "gpif" && score.tracks.length === 1), "Written GP transitions require one track.");
  const transitionOwners = transitions ? new Map() : null;
  insist(!bends || (mode === "gpif" && score.tracks.length === 1), "Written GP bends require one GP7 track.");
  const bendOwners = bends ? { beats: new Set(), notes: new Set() } : null;
  insist(!pickStroke || (mode === "gpif" && score.tracks.length === 1), "GP pick strokes require one GP7 track.");
  const pickOwners = pickStroke ? { beats: new Set(), notes: new Set() } : null;
  const maxTracks = mode === "gpif" ? MAX_TRACKS : 1;
  insist(
    score.tracks.length >= 1 && score.tracks.length <= maxTracks,
    maxTracks === 1 ? "One guitar track is supported." : "One to eight GP tracks are supported.",
  );
  insist(
    score.masterBars.length >= 1 && score.masterBars.length <= MAX_BARS,
    "The GP projection exceeds its master bar limit.",
  );
  let events = 0;
  const count = (amount, location) => {
    events += amount;
    insist(events <= MAX_PROJECTION, "The GP projection exceeds its event limit.", location);
  };
  const allowExtended = mode === "gpif" && score.tracks.length === 1;
  const identities = new WeakMap();
  const tied = [];
  const remember = (note, projection, location) => {
    if (identities.has(note)) throw new TieLinkError(location);
    identities.set(note, {
      part: location.part,
      staff: location.staff,
      voice: location.voice,
      measure: location.measure,
      beat: location.element,
      string: projection.string,
    });
    tied.push({ note, projection, location });
  };
  const tracks = score.tracks.map((track, index) =>
    projectTrack(
      score,
      track,
      index,
      count,
      mode,
      allowExtended,
      remember,
      pairOwners,
      changingDynamics,
      vibratoOwners,
      transitionOwners,
      bendOwners,
      pickOwners,
      annotationOwners,
    ),
  );
  insist(
    !paired || tracks.some((track) => track.bars[0].secondVoice !== undefined),
    "The paired GP reader needs two occupied original voices on at least one guitar.",
  );
  if (beatText) {
    insist(annotationOwners.marked > 0, "The GP reader omitted all written beat text.");
  }
  if (paired && tracks.length > 1) checkPairedMasterGrid(score.masterBars);
  if (transitionOwners) projectTransitions(transitionOwners, transitionsVibrato);
  for (const { note, projection, location } of tied) {
    if (mode !== "gpif") throw new TieLinkError(location);
    const previous = note.tieOrigin == null ? null : identities.get(note.tieOrigin);
    const next = note.tieDestination == null ? null : identities.get(note.tieDestination);
    if (
      note.isTieDestination !== (previous != null) ||
      note.isTieOrigin !== (next != null) ||
      (note.tieOrigin != null && (!previous || note.tieOrigin.tieDestination !== note)) ||
      (note.tieDestination != null && (!next || note.tieDestination.tieOrigin !== note))
    ) {
      throw new TieLinkError(location);
    }
    projection.tie = { origin: note.isTieOrigin, destination: note.isTieDestination, previous, next };
  }
  return tracks;
}

function checkPairedMasterGrid(masterBars) {
  let start = 0;
  for (const [index, master] of masterBars.entries()) {
    const ticks = (3840 * master.timeSignatureNumerator) / master.timeSignatureDenominator;
    insist(
      Number.isSafeInteger(ticks) && ticks > 0 && master.start === start && master.calculateDuration() === ticks,
      "The paired GP reader changed the exact master bar grid.",
      { part: 0, staff: 0, voice: 0, measure: index + 1, element: 0 },
    );
    start += ticks;
  }
}

// A voice added by ModelUtils.appendPlaceholderVoice is marked empty, but
// exposes a quarter-length rest through the reader model. Require the exact
// empty shape before identifying it as a possible source-verified blank bar.
function isBlankPlaceholder(bar, master, voice) {
  const [beat] = voice.beats;
  return (
    bar.isEmpty &&
    bar.isRestOnly &&
    bar.voices.length === 1 &&
    bar.simileMark === 0 &&
    bar.sustainPedals.length === 0 &&
    bar.barLineLeft === 0 &&
    bar.barLineRight === 0 &&
    !master.isAnacrusis &&
    !master.isRepeatStart &&
    !master.isRepeatEnd &&
    master.alternateEndings === 0 &&
    !master.isFreeTime &&
    master.tripletFeel === 0 &&
    !master.isSectionStart &&
    master.tempoAutomations.length === 0 &&
    !master.syncPoints?.length &&
    !master.fermata?.size &&
    !master.directions?.size &&
    voice.isEmpty &&
    voice.beats.length === 1 &&
    beat.index === 0 &&
    beat.voice === voice &&
    beat.isEmpty &&
    beat.isRest &&
    beat.duration === 4 &&
    beat.dots === 0 &&
    beat.tupletNumerator === -1 &&
    beat.tupletDenominator === -1 &&
    beat.graceType === 0 &&
    beat.notes.length === 0 &&
    beat.automations.length === 0 &&
    // Beat.finish inherits these summary flags from previous beats. They do
    // not add a note to this placeholder or authorize a release across bars.
    beat.isLetRing === (beat.previousBeat?.isLetRing ?? false) &&
    beat.isPalmMute === (beat.previousBeat?.isPalmMute ?? false) &&
    !beat.deadSlapped &&
    !beat.slashed &&
    !beat.isContinuedWhammy &&
    !beat.hasWhammyBar &&
    beat.vibrato === 0 &&
    beat.fermata === null
  );
}

function checkPairedVoices(bar, voiceCount, singleTrack, location) {
  const message = singleTrack
    ? "The paired GP reader needs two occupied original voices."
    : "The paired GP reader needs fixed occupied original slots 1 or 1 and 2.";
  const atVoice = (voice) => (singleTrack ? location : { ...location, voice });
  insist(
    voiceCount >= 1 && voiceCount <= 2 && (!singleTrack || voiceCount === 2) && bar.voices.length === voiceCount,
    message,
    atVoice(Math.min(bar.voices.length, voiceCount, 2) + 1),
  );
  for (const [index, lane] of bar.voices.entries()) {
    insist(
      lane?.index === index &&
        lane.bar === bar &&
        !lane.isEmpty &&
        lane.beats.length > 0 &&
        lane.beats.length <= MAX_EDITABLE_EVENTS_PER_BAR &&
        lane.isRestOnly === lane.beats.every((beat) => beat.notes.length === 0),
      message,
      atVoice(index + 1),
    );
  }
}

function projectTrack(
  score,
  track,
  index,
  count,
  mode,
  allowExtended,
  remember,
  pairOwners,
  changingDynamics,
  vibratoOwners,
  transitionOwners,
  bendOwners,
  pickOwners,
  annotationOwners,
) {
  const { masterBars } = score;
  const paired = pairOwners !== null;
  const transitionsVibrato = transitionOwners !== null && vibratoOwners !== null;
  const part = { part: index + 1, staff: 0, voice: 0, measure: 0, element: 0 };
  insist(
    track.index === index &&
      (!(paired || vibratoOwners || transitionOwners || bendOwners || pickOwners || annotationOwners) ||
        track.score === score),
    "The GP reader changed the track order.",
    part,
  );
  insist(track.staves.length === 1, "Each GP guitar needs one staff.", part);
  const staff = track.staves[0];
  const staffLocation = { ...part, staff: 1 };
  insist(staff.index === 0 && staff.track === track, "The GP staff is out of order.", staffLocation);
  insist(
    !staff.isPercussion && track.playbackInfo.program >= 24 && track.playbackInfo.program <= 31,
    "The selected GP track must identify a guitar instrument.",
    part,
  );
  // Rust independently admits extended GPIF setups and checks every pitch.
  const strings = staff.tuning.length;
  const extended = allowExtended && track.playbackInfo.program === 29 && strings > 6 && strings <= MAX_ELECTRIC_STRINGS;
  insist(
    (strings === 6 || extended) && staff.transpositionPitch === 0 && staff.displayTranspositionPitch === -12,
    "A supported guitar tuning with octave-down written transposition is required.",
    staffLocation,
  );
  if (pickOwners || annotationOwners) {
    insist(
      [24, 25].includes(track.playbackInfo.program) &&
        staff.capo === 0 &&
        strings === STANDARD_GUITAR.length &&
        STANDARD_GUITAR.every((pitch, index) => staff.tuning[index] === pitch),
      pickOwners
        ? "The GP reader needs one standard acoustic guitar for pick strokes."
        : "GP annotation evidence requires one standard acoustic guitar.",
      staffLocation,
    );
  }
  insist(staff.bars.length === masterBars.length, "The GP stave and master bar counts disagree.", staffLocation);
  const voiceCount = staff.bars[0].voices.length;
  return {
    tuning: staff.tuning,
    capo: staff.capo,
    program: track.playbackInfo.program,
    bars: staff.bars.map((bar, i) => {
      const master = masterBars[i];
      const measure = { ...staffLocation, measure: i + 1 };
      insist(bar.index === i && bar.staff === staff, "The GP bars are out of order.", measure);
      const voice = bar.voices[0];
      if (paired) {
        checkPairedVoices(bar, voiceCount, score.tracks.length === 1, measure);
      } else {
        insist(
          voice?.index === 0 && bar.voices.slice(1).every((other) => other.isEmpty),
          "The GP score must use only voice 1.",
          measure,
        );
      }
      insist(
        bar.clef === 4 && bar.clefOttava === 2,
        "The GP guitar needs a treble clef with ordinary octave placement.",
        measure,
      );
      if (paired || vibratoOwners || transitionOwners || bendOwners || pickOwners || annotationOwners) {
        insist(
          master.index === i &&
            master.score === score &&
            bar.masterBar === master &&
            !master.isFreeTime &&
            master.tripletFeel === 0 &&
            master.alternateEndings === 0 &&
            !master.directions?.size &&
            !master.fermata?.size &&
            !bar.simileMark,
          paired ? "The paired GP reader changed the linear measure." : "The GP reader changed the linear measure.",
          measure,
        );
      }
      if (transitionOwners || bendOwners) {
        insist(
          voice.bar === bar &&
            !voice.isEmpty &&
            (!(bendOwners || transitionsVibrato) || bar.voices.length === 1) &&
            voice.beats.length === 4 &&
            !master.isAnacrusis &&
            !master.isRepeatStart &&
            !master.isRepeatEnd &&
            master.timeSignatureNumerator === 4 &&
            master.timeSignatureDenominator === 4,
          bendOwners
            ? "Written GP bends require a full, linear 4/4 voice."
            : "Written GP transitions require a full, linear 4/4 voice.",
          measure,
        );
      }
      if (vibratoOwners) {
        insist(
          voice.bar === bar &&
            !voice.isEmpty &&
            voice.beats.length > 0 &&
            voice.beats.length <= MAX_EDITABLE_EVENTS_PER_BAR &&
            !master.isAnacrusis &&
            !master.isRepeatStart &&
            !master.isRepeatEnd &&
            VIBRATO_METERS.has(`${master.timeSignatureNumerator}/${master.timeSignatureDenominator}`),
          "Written GP vibrato requires a full, linear voice in a supported meter.",
          measure,
        );
      }
      if (pickOwners) {
        insist(
          bar.voices.length === 1 &&
            voice.bar === bar &&
            !voice.isEmpty &&
            voice.beats.length > 0 &&
            voice.beats.length <= MAX_EDITABLE_EVENTS_PER_BAR &&
            !master.isAnacrusis &&
            !master.isRepeatStart &&
            !master.isRepeatEnd &&
            master.timeSignatureNumerator === 4 &&
            master.timeSignatureDenominator === 4 &&
            master.start === i * 3840 &&
            master.calculateDuration() === 3840 &&
            bar.keySignatureType === 0,
          "The GP reader needs a full linear 4/4 voice in a major key for pick strokes.",
          measure,
        );
      }
      const emptyPlaceholder = mode === "gpif" && isBlankPlaceholder(bar, master, voice);
      const meterTicks = 960 * master.timeSignatureNumerator;
      if (annotationOwners) {
        insist(
          bar.voices.length === 1 &&
            voice.bar === bar &&
            voice.beats.length > 0 &&
            voice.beats.length <= MAX_EDITABLE_EVENTS_PER_BAR &&
            voice.isRestOnly === voice.beats.every((beat) => beat.notes.length === 0) &&
            (emptyPlaceholder ? annotationOwners.paddedBeaming : !voice.isEmpty && !bar.isEmpty) &&
            !master.isAnacrusis &&
            !master.isRepeatStart &&
            !master.isRepeatEnd &&
            !master.isSectionStart &&
            !master.syncPoints?.length &&
            bar.sustainPedals.length === 0 &&
            bar.barLineLeft === 0 &&
            bar.barLineRight === 0 &&
            [2, 4].includes(master.timeSignatureNumerator) &&
            master.timeSignatureNumerator === masterBars[0].timeSignatureNumerator &&
            master.timeSignatureDenominator === 4 &&
            master.start === i * meterTicks &&
            master.calculateDuration() === meterTicks &&
            bar.keySignatureType === 0,
          "The GP reader changed the linear measure required for annotation evidence.",
          measure,
        );
      }
      let pickOnset = 0;
      let annotationOnset = 0;
      const projectVoice = (lane) =>
        lane.beats.map((beat, index) => {
          const location = { ...measure, voice: lane.index + 1, element: index + 1 };
          count(1 + beat.notes.length, location);
          insist(beat.graceType === 0, "GP grace notes are outside the projected profile.", location);
          const pairedChord = paired && score.tracks.length > 1 && beat.notes.length === 2;
          if (paired || transitionOwners || bendOwners) {
            insist(
              beat.voice === lane &&
                beat.index === index &&
                !beat.isEmpty &&
                beat.isRest === (beat.notes.length === 0) &&
                (!paired || ((beat.notes.length <= 1 || pairedChord) && rememberOwner(beat, pairOwners.beats))) &&
                !beat.slashed &&
                !beat.deadSlapped &&
                !beat.vibrato &&
                !beat.fermata &&
                !beat.hasWhammyBar &&
                !beat.isContinuedWhammy &&
                (!bendOwners ||
                  (beat.duration === 4 &&
                    beat.dots === 0 &&
                    !beat.hasTuplet &&
                    beat.notes.length <= strings &&
                    new Set(beat.notes.map((note) => note.string)).size === beat.notes.length &&
                    rememberOwner(beat, bendOwners.beats))),
              paired
                ? "The paired GP reader needs ordinary correctly owned beat occurrences."
                : bendOwners
                  ? "The GP reader needs ordinary correctly owned bend beats."
                  : "The GP reader needs ordinary correctly owned transition beats.",
              location,
            );
          }
          // Keep the ordinary projection and its diagnostics in this mode.
          // Only an owned, correctly ordered model occurrence can attest its level.
          const ownedDynamic =
            changingDynamics &&
            track.score === score &&
            lane.bar === bar &&
            beat.voice === lane &&
            beat.index === index &&
            !beat.isEmpty &&
            beat.isRest === (beat.notes.length === 0) &&
            beat.notes.every(
              (note, noteIndex) => note.beat === beat && note.index === noteIndex && note.dynamics === beat.dynamics,
            );
          if (vibratoOwners) {
            insist(
              beat.voice === lane &&
                beat.index === index &&
                !beat.isEmpty &&
                beat.isRest === (beat.notes.length === 0) &&
                !beat.hasTuplet &&
                [1, 2, 4, 8, 16, 32, 64, 128].includes(beat.duration) &&
                [0, 1, 2].includes(beat.dots) &&
                !beat.deadSlapped &&
                !beat.fermata &&
                !beat.hasWhammyBar &&
                !beat.isContinuedWhammy &&
                checkVibratoOwner(beat, vibratoOwners.beats),
              "The GP reader changed the owner of an ordinary written attack or rest.",
              location,
            );
          }
          const ticks =
            paired || transitionOwners || vibratoOwners || bendOwners || pickOwners || annotationOwners
              ? [beat.displayStart, beat.displayDuration, beat.playbackStart, beat.playbackDuration]
              : undefined;
          if (pickOwners) {
            const length = 3840 / beat.duration;
            insist(
              beat.voice === lane &&
                beat.index === index &&
                !beat.isEmpty &&
                beat.isRest === (beat.notes.length === 0) &&
                PICK_VALUES.includes(beat.duration) &&
                beat.dots === 0 &&
                !beat.hasTuplet &&
                !beat.slashed &&
                !beat.deadSlapped &&
                !beat.vibrato &&
                !beat.fermata &&
                !beat.hasWhammyBar &&
                !beat.isContinuedWhammy &&
                !beat.slap &&
                !beat.pop &&
                !beat.tap &&
                !beat.golpe &&
                !beat.rasgueado &&
                beat.brushType === 0 &&
                beat.brushDuration === 0 &&
                Object.hasOwn(beat, "pickStroke") &&
                [0, 1, 2].includes(beat.pickStroke) &&
                (beat.pickStroke === 0 || beat.notes.length === 1) &&
                beat.notes.length <= strings &&
                new Set(beat.notes.map((note) => note.string)).size === beat.notes.length &&
                rememberOwner(beat, pickOwners.beats) &&
                ticks[0] === pickOnset &&
                ticks[1] === length &&
                ticks[2] === pickOnset &&
                ticks[3] === length,
              "The GP reader changed the owner, timing or ordinary shape of a pick stroke beat.",
              location,
            );
            pickOnset += length;
          }
          let text;
          if (annotationOwners) {
            text = checkAnnotationBeat(beat, lane, index, strings, emptyPlaceholder, annotationOwners, location);
            const length = 3840 / beat.duration;
            insist(
              ticks[0] === annotationOnset &&
                ticks[1] === length &&
                ticks[2] === annotationOnset &&
                ticks[3] === length,
              "The GP reader changed the timing of an annotation occurrence.",
              location,
            );
            if (emptyPlaceholder) {
              insist(
                beat.dynamics === model.DynamicValue.F,
                "The GP reader changed the default level of the blank placeholder.",
                location,
              );
            } else {
              annotationOnset += length;
            }
          }
          const level = beat.dynamics;
          if (pairedChord) {
            const previous = lane.beats[index - 1];
            const start = previous ? previous.displayStart + previous.displayDuration : 0;
            const [first, second] = beat.notes;
            insist(
              beat.duration === 4 &&
                beat.dots === 0 &&
                !beat.hasTuplet &&
                Number.isSafeInteger(start) &&
                start >= 0 &&
                ticks[0] === start &&
                ticks[1] === 960 &&
                ticks[2] === start &&
                ticks[3] === 960 &&
                Number.isInteger(level) &&
                level >= 0 &&
                level <= 7 &&
                first !== second &&
                first.string !== second.string &&
                first.realValue !== second.realValue,
              "The paired GP reader needs two distinct tones on an ordinary quarter attack.",
              location,
            );
          }
          if (transitionsVibrato) {
            const start = index * 960;
            insist(
              beat.duration === 4 &&
                beat.dots === 0 &&
                ticks[0] === start &&
                ticks[1] === 960 &&
                ticks[2] === start &&
                ticks[3] === 960 &&
                Number.isInteger(level) &&
                level >= 0 &&
                level <= 7 &&
                new Set(beat.notes.map((note) => note.string)).size === beat.notes.length,
              "The GP reader changed the timing, level or string ownership of a transition and vibrato beat.",
              location,
            );
          }
          return {
            empty: beat.isEmpty,
            vibrato: vibratoOwners ? { width: beat.vibrato, level, ticks } : undefined,
            ticks:
              paired || transitionOwners || bendOwners || pickOwners || annotationOwners?.beatText ? ticks : undefined,
            pick: pickOwners ? beat.pickStroke : undefined,
            beatText: annotationOwners?.beatText ? text : undefined,
            dynamic: paired || ownedDynamic || transitionOwners || bendOwners ? level : undefined,
            base: beat.duration,
            dots: beat.dots,
            tuplet: beat.hasTuplet ? [beat.tupletNumerator, beat.tupletDenominator] : null,
            notes: beat.notes.map((note, noteIndex) => {
              insist(
                note.isStringed &&
                  note.string >= 1 &&
                  note.string <= strings &&
                  (!(transitionsVibrato || pickOwners || annotationOwners) || Number.isInteger(note.string)),
                "A GP note has no valid guitar string.",
                location,
              );
              if (paired) {
                insist(
                  note.beat === beat &&
                    note.index === noteIndex &&
                    note.dynamics === level &&
                    !note.isHarmonic &&
                    !note.hasBend &&
                    !note.isHammerPullOrigin &&
                    !note.isHammerPullDestination &&
                    !note.slideInType &&
                    !note.slideOutType &&
                    !note.vibrato &&
                    !note.isLeftHandTapped &&
                    rememberOwner(note, pairOwners.notes),
                  "The paired GP reader needs ordinary correctly owned fretted tones.",
                  location,
                );
              }
              if (vibratoOwners) {
                insist(
                  note.beat === beat &&
                    note.index === noteIndex &&
                    note.dynamics === level &&
                    !isTied(note) &&
                    !note.isHarmonic &&
                    !note.hasBend &&
                    !note.slideInType &&
                    (transitionsVibrato ||
                      (!note.isHammerPullOrigin && !note.isHammerPullDestination && !note.slideOutType)) &&
                    !note.isLeftHandTapped &&
                    checkVibratoOwner(note, vibratoOwners.notes),
                  "The GP reader changed the owner of a written guitar tone.",
                  location,
                );
              }
              if (pickOwners) {
                insist(
                  note.beat === beat &&
                    note.index === noteIndex &&
                    note.dynamics === level &&
                    !isTied(note) &&
                    !note.isHarmonic &&
                    !note.hasBend &&
                    !note.isContinuedBend &&
                    !note.isHammerPullOrigin &&
                    !note.isHammerPullDestination &&
                    !note.slideInType &&
                    !note.slideOutType &&
                    !note.vibrato &&
                    !note.isLeftHandTapped &&
                    !note.isTrill &&
                    !note.isLetRing &&
                    !note.isPalmMute &&
                    !note.isDead &&
                    !note.isStaccato &&
                    !note.accentuated &&
                    rememberOwner(note, pickOwners.notes),
                  "The GP reader changed the owner or technique of a pick stroke tone.",
                  location,
                );
              }
              if (annotationOwners) {
                checkAnnotationTone(note, beat, noteIndex, annotationOwners.notes, location);
              }
              const projection = {
                vibrato: vibratoOwners ? note.vibrato : undefined,
                string: strings + 1 - note.string,
                fret: note.fret,
                sounding: note.realValue,
                written: bendOwners ? note.displayValueWithoutBend : note.displayValue,
                accidental: note.accidentalMode,
                letRing: note.isLetRing,
                palmMute: note.isPalmMute,
                dead: note.isDead,
                staccato: note.isStaccato,
                accentuated: note.accentuated,
              };
              if (pairedChord) {
                const expected = staff.tuning[projection.string - 1] + staff.capo + projection.fret;
                insist(
                  Number.isInteger(projection.string) &&
                    Number.isInteger(projection.fret) &&
                    projection.fret >= 0 &&
                    projection.fret <= 24 &&
                    projection.sounding === expected &&
                    projection.written === expected + 12 &&
                    Number.isInteger(projection.accidental) &&
                    projection.accidental >= 0 &&
                    projection.accidental <= 6 &&
                    !isTied(note) &&
                    !projection.letRing &&
                    !projection.palmMute &&
                    !projection.dead &&
                    !projection.staccato &&
                    !projection.accentuated,
                  "The paired GP reader changed the stop, pitch or technique of a quarter chord member.",
                  location,
                );
              }
              if (bendOwners) {
                insist(
                  note.beat === beat &&
                    note.index === noteIndex &&
                    note.dynamics === level &&
                    !isTied(note) &&
                    !note.isHarmonic &&
                    !note.isLetRing &&
                    !note.isPalmMute &&
                    !note.isDead &&
                    !note.isStaccato &&
                    !note.accentuated &&
                    !note.isHammerPullOrigin &&
                    !note.isHammerPullDestination &&
                    note.hammerPullOrigin == null &&
                    note.hammerPullDestination == null &&
                    !note.slideInType &&
                    !note.slideOutType &&
                    note.slideOrigin == null &&
                    note.slideTarget == null &&
                    !note.vibrato &&
                    !note.isLeftHandTapped &&
                    !note.isContinuedBend &&
                    note.bendOrigin == null &&
                    rememberOwner(note, bendOwners.notes),
                  "The GP reader changed the owner or technique of a written bend tone.",
                  location,
                );
                projection.bend = bendEvidence(note, location);
              }
              if (transitionOwners) {
                insist(
                  note.beat === beat &&
                    note.index === noteIndex &&
                    note.dynamics === level &&
                    !isTied(note) &&
                    !note.isHarmonic &&
                    !note.hasBend &&
                    !note.slideInType &&
                    (transitionsVibrato || !note.vibrato) &&
                    !note.isLeftHandTapped &&
                    !transitionOwners.has(note),
                  "The GP reader changed the owner or technique of a written transition tone.",
                  location,
                );
                transitionOwners.set(note, {
                  projection,
                  location,
                  address: {
                    part: location.part,
                    staff: location.staff,
                    voice: location.voice,
                    measure: location.measure,
                    beat: location.element,
                    string: projection.string,
                  },
                });
              }
              if (mode !== "gp5" && isTied(note)) {
                if (note.beat !== beat || beat.index !== index || beat.voice !== lane || lane.bar !== bar) {
                  throw new TieLinkError(location);
                }
                remember(note, projection, location);
              }
              return projection;
            }),
          };
        });
      const rule = master.actualBeamingRules;
      if (paired && rule) {
        insist(rule.groups.size === 1, "The paired GP reader returned an ambiguous beaming rule.", measure);
      }
      const paddedRule = annotationOwners?.paddedBeaming ? checkPaddedRule(rule, master, measure) : undefined;
      const projection = {
        meter: [master.timeSignatureNumerator, master.timeSignatureDenominator],
        pickup: master.isAnacrusis,
        key: bar.keySignature,
        minor: bar.keySignatureType === 1,
        repeatStart: master.isRepeatStart,
        repeatCount: master.repeatCount,
        tempo: master.tempoAutomations.map((tempo) => [tempo.value, tempo.ratioPosition]),
        emptyPlaceholder: emptyPlaceholder || undefined,
        beats: projectVoice(voice),
        secondVoice: paired && voiceCount === 2 ? projectVoice(bar.voices[1]) : undefined,
        beamingId: (paired || paddedRule) && rule ? rule.uniqueId : undefined,
        beaming: paired && rule ? [...rule.groups.entries()][0] : paddedRule,
      };
      insist(!pickOwners || pickOnset === 3840, "The GP reader changed the length of a pick stroke bar.", measure);
      insist(
        !annotationOwners || emptyPlaceholder || annotationOnset === meterTicks,
        "The GP reader changed the written length of an annotation measure.",
        measure,
      );
      return projection;
    }),
  };
}

function checkPaddedRule(rule, master, location) {
  const message = "The GP reader omitted or changed the checked beaming rule.";
  insist(rule?.groups instanceof Map && rule.groups.size === 1, message, location);
  const [entry] = rule.groups;
  const [base, groups] = entry;
  const { timeSignatureNumerator: numerator, timeSignatureDenominator: denominator } = master;
  insist(
    [1, 2, 4, 8, 16, 32, 64, 128].includes(base) &&
      Array.isArray(groups) &&
      groups.length >= 1 &&
      groups.length <= 31 &&
      groups.every((group) => Number.isInteger(group) && group >= 1 && group <= 255) &&
      groups.reduce((sum, group) => sum + group, 0) * denominator === numerator * base &&
      rule.timeSignatureNumerator === numerator &&
      rule.timeSignatureDenominator === denominator &&
      rule.uniqueId === `${numerator}_${denominator}__${base}_${groups.join("_")}`,
    message,
    location,
  );
  return entry;
}

function checkAnnotationBeat(beat, voice, index, strings, blank, owners, location) {
  insist(
    beat.voice === voice &&
      beat.index === index &&
      beat.isEmpty === blank &&
      beat.isRest === (beat.notes.length === 0) &&
      PICK_VALUES.includes(beat.duration) &&
      beat.dots === 0 &&
      !beat.hasTuplet &&
      !beat.slashed &&
      !beat.deadSlapped &&
      !beat.vibrato &&
      !beat.fermata &&
      !beat.hasWhammyBar &&
      !beat.isContinuedWhammy &&
      !beat.slap &&
      !beat.pop &&
      !beat.tap &&
      !beat.golpe &&
      !beat.rasgueado &&
      beat.brushType === 0 &&
      beat.brushDuration === 0 &&
      beat.pickStroke === 0 &&
      beat.tremoloPicking === undefined &&
      beat.fade === 0 &&
      beat.barreFret === -1 &&
      beat.barreShape === 0 &&
      beat.wahPedal === 0 &&
      beat.crescendo === 0 &&
      beat.chordId === null &&
      !beat.isLegatoOrigin &&
      beat.ottava === 2 &&
      beat.notes.length <= strings &&
      new Set(beat.notes.map((note) => note.string)).size === beat.notes.length &&
      rememberOwner(beat, owners.beats),
    "The GP reader changed the owner or technique of an annotation occurrence.",
    location,
  );
  insist(Object.hasOwn(beat, "text"), "The GP reader omitted beat text evidence.", location);
  if (beat.text === null) return "";
  insist(
    owners.beatText && beat.notes.length === 1 && validBeatText(beat.text) && ++owners.marked <= 128,
    "The GP reader returned invalid beat text evidence.",
    location,
  );
  return beat.text;
}

function validBeatText(value) {
  // Match BeatText's Rust scalar and whitespace checks without normalizing the value.
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 64 &&
    [...value].length <= 32 &&
    !/^\p{White_Space}|\p{White_Space}$/u.test(value) &&
    !/[<>\p{Cc}\p{Cs}\u2028-\u202e\u2066-\u2069]/u.test(value)
  );
}

function checkAnnotationTone(note, beat, index, seen, location) {
  insist(
    note.beat === beat &&
      note.index === index &&
      note.dynamics === beat.dynamics &&
      !isTied(note) &&
      !note.isHarmonic &&
      !note.hasBend &&
      !note.isContinuedBend &&
      !note.isHammerPullOrigin &&
      !note.isHammerPullDestination &&
      !note.slideInType &&
      !note.slideOutType &&
      !note.vibrato &&
      !note.isLeftHandTapped &&
      !note.isTrill &&
      !note.isLetRing &&
      !note.isPalmMute &&
      !note.isDead &&
      !note.isStaccato &&
      !note.accentuated &&
      rememberOwner(note, seen),
    "The GP reader changed the owner or technique of an annotation tone.",
    location,
  );
}

function rememberOwner(owner, seen) {
  if (!Number.isSafeInteger(owner.id) || seen.has(owner.id)) return false;
  seen.add(owner.id);
  return true;
}

function bendEvidence(note, location) {
  const { bendType: kind, bendPoints } = note;
  if (kind === 0) {
    insist(!note.hasBend && bendPoints === null, "A plain GP tone has unexpected bend points.", location);
    return { kind, points: [] };
  }
  insist(
    note.hasBend &&
      [2, 4, 6, 8].includes(kind) &&
      Array.isArray(bendPoints) &&
      bendPoints.length === (kind === 4 ? 4 : 2) &&
      bendPoints.every(
        ({ offset, value }) =>
          Number.isFinite(offset) &&
          offset >= 0 &&
          offset <= 60 &&
          Number.isInteger(value) &&
          value >= 0 &&
          value <= 12,
      ),
    "The GP reader returned an unsupported bend shape.",
    location,
  );
  return { kind, points: bendPoints.map(({ offset, value }) => [offset, value]) };
}

function projectTransitions(owners, transitionsVibrato) {
  let hasTransition = false;
  let hasVibrato = false;
  for (const [note, { projection, location }] of owners) {
    const slide = note.slideOutType;
    const { slideOrigin, slideTarget, hammerPullOrigin, hammerPullDestination } = note;
    insist(
      [0, 1, 2].includes(slide) &&
        (slide !== 0) === (slideTarget != null) &&
        note.isHammerPullOrigin === (hammerPullDestination != null) &&
        note.isHammerPullDestination === (hammerPullOrigin != null) &&
        !(slideTarget && hammerPullDestination) &&
        !(slideOrigin && hammerPullOrigin),
      "The GP reader changed a slide or hammer-on/pull-off declaration.",
      location,
    );
    const endpoint = (other, reverse, beatDirection) => {
      if (other == null) return null;
      const owner = owners.get(other);
      insist(owner && other[reverse] === note, "The GP reader returned a nonreciprocal transition link.", location);
      if (transitionsVibrato) {
        insist(
          projection.vibrato === 0 &&
            owner.projection.vibrato === 0 &&
            note.beat[beatDirection] === other.beat &&
            note.string === other.string &&
            note.fret !== other.fret,
          "A GP transition must connect consecutive stops on one string with clear endpoint widths.",
          location,
        );
      }
      return owner.address;
    };
    projection.transition = {
      kind: slide === 1 ? "shiftSlide" : slide === 2 ? "legatoSlide" : hammerPullDestination ? "hopo" : null,
      previous: slideOrigin
        ? endpoint(slideOrigin, "slideTarget", "previousBeat")
        : endpoint(hammerPullOrigin, "hammerPullDestination", "previousBeat"),
      next: slideTarget
        ? endpoint(slideTarget, "slideOrigin", "nextBeat")
        : endpoint(hammerPullDestination, "hammerPullOrigin", "nextBeat"),
    };
    hasTransition ||= projection.transition.next !== null;
    hasVibrato ||= projection.vibrato > 0;
  }
  insist(
    !transitionsVibrato || (hasTransition && hasVibrato),
    "The GP reader must return both a transition and independent note vibrato.",
  );
}

function checkVibratoOwner(owner, seen) {
  if (
    !Number.isSafeInteger(owner.id) ||
    !Object.hasOwn(owner, "vibrato") ||
    ![0, 1, 2].includes(owner.vibrato) ||
    seen.has(owner.id)
  )
    return false;
  seen.add(owner.id);
  return true;
}

let response;
try {
  const tracks = project(readScore(await sourceBytes(), mode), mode, evidence);
  const encoded = JSON.stringify(tracks.length === 1 ? { score: tracks[0] } : { tracks });
  insist(Buffer.byteLength(encoded) <= MAX_OUTPUT, "The GP projection exceeds its response limit.");
  response = encoded;
} catch (error) {
  // Parser exceptions may contain arbitrary source text; a short literal refusal
  // is preferable to forwarding a dependency stack or input string.
  if (error instanceof TiedNote || error instanceof TieLinkError) {
    response = JSON.stringify({ tied: error.location });
  } else {
    response = JSON.stringify(
      error instanceof Refusal
        ? { error: error.message.slice(0, 180), location: error.location }
        : { error: "The GP reader rejected this score." },
    );
  }
}
process.stdout.write(response);
