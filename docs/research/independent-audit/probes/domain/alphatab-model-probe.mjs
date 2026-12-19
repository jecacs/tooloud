// Constructive probe against alphaTab 1.9.0 (npm) for domain questions.
// Usage: node alphatab-model-probe.mjs <alphaTab.mjs>
import { pathToFileURL } from 'node:url';
const at = await import(pathToFileURL(process.argv[2]).href);
const settings = new at.Settings();
const tex = (s) => { const i = new at.importer.AlphaTexImporter(); i.initFromString(s, settings); return i.readScore(); };
const xml = (s) => at.importer.ScoreLoader.loadScoreFromBytes(new TextEncoder().encode(s), settings);
const out = (k, v) => console.log(k.padEnd(58), JSON.stringify(v));

// 1. Two voices, same string, different frets, overlapping in time.
const s1 = tex(`\\track "Gtr" \\staff{tabs} \\tuning E4 B3 G3 D3 A2 E2
  \\voice 5.3.1 |
  \\voice 7.3.4 9.3.4 7.3.4 9.3.4 |`);
const bar = s1.tracks[0].staves[0].bars[0];
out('1a voices in bar', bar.voices.length);
out('1b voice0 notes (string,fret,realValue,start,dur)', bar.voices[0].beats.map(b => b.notes.map(n => [n.string, n.fret, n.realValue, b.playbackStart, b.playbackDuration])).flat());
out('1c voice1 notes', bar.voices[1].beats.map(b => b.notes.map(n => [n.string, n.fret, n.realValue, b.playbackStart, b.playbackDuration])).flat());
// Round trip through the GP7 exporter and back.
const bytes = new at.exporter.Gp7Exporter().export(s1, settings);
const r1 = at.importer.ScoreLoader.loadScoreFromBytes(bytes, settings);
const rb = r1.tracks[0].staves[0].bars[0];
out('1d after GP7 export+reimport: voices, v0 fret, v1 frets', [rb.voices.length, rb.voices[0].beats[0].notes[0].fret, rb.voices[1].beats.map(b => b.notes[0]?.fret)]);
// MIDI generation: does the synth plan contain both overlapping notes?
const midiEvents = (score) => {
  const midi = new at.midi.MidiFile();
  const gen = new at.midi.MidiFileGenerator(score, settings, new at.midi.AlphaSynthMidiFileHandler(midi));
  gen.generate();
  return midi.tracks.flatMap(t => t.events);
};
const T = at.midi.MidiEventType;
const noteOns = midiEvents(s1).filter(e => e.type === T.NoteOn).map(e => [e.tick, e.noteKey]);
out('1e generated NoteOn events (tick,key)', noteOns);

// 2. Spelling: MusicXML C#4 vs Db4 on a non-transposing part.
const mx = (step, alter) => `<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0"><part-list><score-part id="P1"><part-name>P</part-name></score-part></part-list>
<part id="P1"><measure number="1"><attributes><divisions>1</divisions><key><fifths>0</fifths></key><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef></attributes>
<note><pitch><step>${step}</step><alter>${alter}</alter><octave>4</octave></pitch><duration>4</duration><type>whole</type></note></measure></part></score-partwise>`;
for (const [st, al] of [['C', 1], ['D', -1], ['B', 1], ['C', 0], ['E', 2], ['F', -1]]) {
  const n = xml(mx(st, al)).tracks[0].staves[0].bars[0].voices[0].beats[0].notes[0];
  out(`2 MusicXML ${st} alter ${al}: (octave,tone,realValue,accidentalMode)`, [n.octave, n.tone, n.realValue, at.model.NoteAccidentalMode[n.accidentalMode] ?? n.accidentalMode]);
}

// 3. Fret-canonical behaviour: change tuning/capo after the fact -> sounding pitch moves.
const s3 = tex(`\\track "Gtr" \\staff{tabs} \\tuning E4 B3 G3 D3 A2 E2 \\capo 0 0.1.4 2.1.4 |`);
const st3 = s3.tracks[0].staves[0];
const before = st3.bars[0].voices[0].beats.map(b => b.notes[0].realValue);
st3.capo = 2;
const afterCapo = st3.bars[0].voices[0].beats.map(b => b.notes[0].realValue);
st3.stringTuning = new at.model.Tuning('Drop', [62, 59, 55, 50, 45, 38], false);
const afterTuning = st3.bars[0].voices[0].beats.map(b => b.notes[0].realValue);
out('3 realValue string1 frets 0,2: base / capo2 / tuning D4 top', [before, afterCapo, afterTuning]);

// 4. Harmonics: natural harmonic at fret 7 and 5 on string 6, artificial +12 on string 3 fret 2.
const s4 = tex(`\\track "Gtr" \\staff{tabs} \\tuning E4 B3 G3 D3 A2 E2 7.6{nh}.4 5.6{nh}.4 2.3{ah 12}.4 3.2.4 |`);
for (const b of s4.tracks[0].staves[0].bars[0].voices[0].beats) {
  const n = b.notes[0];
  out(`4 fret ${n.fret} str ${n.string} harm ${at.model.HarmonicType[n.harmonicType]} value ${n.harmonicValue}`, { realValue: n.realValue, withoutHarmonic: n.realValueWithoutHarmonic, displayValue: n.displayValue });
}

// 5. Bend: displayed/real value with a pre-bend.
const s5 = tex(`\\track "Gtr" \\staff{tabs} \\tuning E4 B3 G3 D3 A2 E2 7.3{b (4 4)}.4 7.3{b (0 4)}.4 |`);
for (const b of s5.tracks[0].staves[0].bars[0].voices[0].beats) {
  const n = b.notes[0];
  out(`5 fret ${n.fret} bendPoints ${JSON.stringify((n.bendPoints ?? []).map(p => [p.offset, p.value]))}`, { realValue: n.realValue, displayValue: n.displayValue });
}

// 6. Tuplets: nested tuplets representable?  alphaTab stores one ratio per beat.
const s6 = tex(`\\track "P" 3.3.8{tu 3} 3.3.8{tu 3} 3.3.8{tu 3} r.4 r.2 |`);
const b6 = s6.tracks[0].staves[0].bars[0].voices[0].beats[0];
out('6 tuplet fields on Beat (num,den,group size)', [b6.tupletNumerator, b6.tupletDenominator, b6.tupletGroup?.beats.length]);

// 7. One chord tone bent, the other not: which MIDI events carry the bend?
const s7 = tex(`\\track "Gtr" \\staff{tabs} \\tuning (E4 B3 G3 D3 A2 E2) (7.3{b (0 4)} 5.1).2 r.2 |`);
const ev7 = midiEvents(s7).filter(e => e.type === T.PitchBend || e.type === T.PerNotePitchBend || e.type === T.NoteOn);
const kinds = {};
for (const e of ev7) { const k = T[e.type]; kinds[k] = (kinds[k] || 0) + 1; }
out('7 chord with one bent tone: event kinds', kinds);
out('7 per-note bend target keys', [...new Set(ev7.filter(e => e.type === T.PerNotePitchBend).map(e => e.noteKey))]);
const byKey = {};
for (const e of ev7.filter(e => e.type === T.PerNotePitchBend)) (byKey[e.noteKey] ??= []).push([e.tick, e.value]);
out('7 per-note bend (tick,value) by key', byKey);
