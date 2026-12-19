// Targeted MusicXML semantic probes for alphaTab 1.9.0.
// Expectations are written from the MusicXML 4.0 reference, NOT from alphaTab behaviour.
// Usage: node musicxml_semantics.mjs /path/to/alphaTab.core.mjs
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const at = await import(pathToFileURL(resolve(process.argv[2])).href)
let logs = []
at.Logger.logLevel = at.LogLevel.Warning
at.Logger.log = { debug() {}, info() {}, warning(c, m) { logs.push('W:' + m) }, error(c, m) { logs.push('E:' + m) } }

const results = []
function check(caseName, what, expected, actual) {
  const pass = JSON.stringify(expected) === JSON.stringify(actual)
  results.push({ case: caseName, what, pass, expected, actual })
}
function load(xml) {
  logs = []
  return at.importer.ScoreLoader.loadScoreFromBytes(new TextEncoder().encode(xml))
}
const doc = (partList, parts) => `<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="4.0"><part-list>${partList}</part-list>${parts}</score-partwise>`
const one = (measures, name = 'P') => doc(`<score-part id="P1"><part-name>${name}</part-name></score-part>`,
  `<part id="P1">${measures}</part>`)
const n = (step, oct, dur, type, extra = '', alter = '') =>
  `<note><pitch><step>${step}</step>${alter !== '' ? `<alter>${alter}</alter>` : ''}<octave>${oct}</octave></pitch><duration>${dur}</duration>${extra.pre ?? ''}<type>${type}</type>${extra.post ?? ''}</note>`
const r = (dur, type, extra = '') => `<note><rest/><duration>${dur}</duration>${extra}<type>${type}</type></note>`
const attrs = (div, beats = 4, bt = 4, more = '') =>
  `<attributes><divisions>${div}</divisions><key><fifths>0</fifths></key><time><beats>${beats}</beats><beat-type>${bt}</beat-type></time>${more}<clef><sign>G</sign><line>2</line></clef></attributes>`
const beatsOf = (staff, bar = 0, voice = 0) => staff.bars[bar].voices[voice].beats
const notesOf = staff => staff.bars.flatMap(b => b.voices.flatMap(v => v.beats.flatMap(x => x.notes)))
const spell = note => ({ real: note.realValue, display: note.displayValue, acc: at.model.NoteAccidentalMode[note.accidentalMode] })

// 1. Nested tuplets: quarter-note triplet (3:2) whose last member is split into an eighth triplet (3:2 inside 3:2).
//    divisions 18 per quarter. Outer triplet quarter = 12 divisions; inner eighth-triplet note = 2 divisions (9:4 overall).
{
  const tm = (a, b) => ({ pre: '', post: `<time-modification><actual-notes>${a}</actual-notes><normal-notes>${b}</normal-notes></time-modification>` })
  const xml = one(`<measure number="1">${attrs(18, 2, 4)}
    ${n('C', 4, 12, 'quarter', tm(3, 2))}${n('D', 4, 12, 'quarter', tm(3, 2))}
    ${n('E', 4, 4, 'eighth', tm(9, 4))}${n('F', 4, 4, 'eighth', tm(9, 4))}${n('G', 4, 4, 'eighth', tm(9, 4))}
  </measure>`)
  const s = load(xml)
  const beats = beatsOf(s.tracks[0].staves[0])
  // 960 ticks/quarter in alphaTab: outer = 640, inner = 213.33.. (exact 640/3)
  check('nested-tuplet', 'playback durations (ticks, 960/quarter)', [640, 640, 640 / 3, 640 / 3, 640 / 3], beats.map(b => b.playbackDuration))
  check('nested-tuplet', 'tuplet ratio stored per beat', ['3:2', '3:2', '9:4', '9:4', '9:4'], beats.map(b => `${b.tupletNumerator}:${b.tupletDenominator}`))
  check('nested-tuplet', 'nesting hierarchy representable (outer group containing inner group)', true, false)
  results.at(-1).note = 'Beat has a single tupletNumerator/Denominator and one tupletGroup; no parent link exists in the model (Beat fields listed in d.ts).'
}

// 2. Pickup measure: implicit quarter-note pickup in 4/4.
{
  const xml = one(`<measure number="0" implicit="yes">${attrs(1)}${n('G', 4, 1, 'quarter')}</measure>
    <measure number="1">${n('C', 5, 4, 'whole')}</measure>`)
  const s = load(xml)
  const mb = s.masterBars[0]
  check('pickup', 'first master bar isAnacrusis', true, mb.isAnacrusis)
  check('pickup', 'pickup duration in ticks (respectAnacrusis)', 960, mb.calculateDuration(true))
  check('pickup', 'beats in pickup bar (no padding rest)', 1, beatsOf(s.tracks[0].staves[0]).filter(b => !b.isEmpty).length)
  check('pickup', 'second bar starts at tick 960', 960, s.masterBars[1].start)
}

// 3. Mid-score key/time change at bar start, and a mid-measure clef change.
{
  const xml = one(`<measure number="1">${attrs(1)}${n('C', 4, 4, 'whole')}</measure>
    <measure number="2"><attributes><key><fifths>-3</fifths><mode>dorian</mode></key><time><beats>3</beats><beat-type>4</beat-type></time></attributes>
      ${n('C', 4, 1, 'quarter')}<attributes><clef><sign>F</sign><line>4</line></clef></attributes>${n('C', 3, 2, 'half')}</measure>
    <measure number="3">${n('C', 3, 3, 'half', { post: '<dot/>' })}</measure>`)
  const s = load(xml)
  const st = s.tracks[0].staves[0]
  check('key-time-clef', 'bar 2 key fifths', -3, st.bars[1].keySignature)
  check('key-time-clef', 'bar 2 key mode dorian preserved', 'dorian', at.model.KeySignatureType[st.bars[1].keySignatureType])
  check('key-time-clef', 'bar 2 time 3/4', '3/4', `${s.masterBars[1].timeSignatureNumerator}/${s.masterBars[1].timeSignatureDenominator}`)
  check('key-time-clef', 'mid-bar clef F4 present somewhere in bar 2 (or bar 3 clef = F4)', 'F4', at.model.Clef[st.bars[2].clef])
}

// 4. Transposing instrument with key signature: Bb clarinet, written G major (1 sharp), concert F major.
{
  const xml = one(`<measure number="1"><attributes><divisions>1</divisions><key><fifths>1</fifths></key>
      <time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>G</sign><line>2</line></clef>
      <transpose><diatonic>-1</diatonic><chromatic>-2</chromatic></transpose></attributes>
      ${n('F', 4, 1, 'quarter', '', 1)}${n('B', 4, 1, 'quarter')}${n('E', 5, 1, 'quarter', '', 1)}${n('D', 4, 1, 'quarter', '', -1)}</measure>`, 'Clarinet in Bb')
  const s = load(xml)
  const st = s.tracks[0].staves[0]
  // written F#4 (66) -> sounding E4 (64); written B4 (71)-> A4 (69); written E#5 (77)-> D#5 (75); written Db4 (61)-> Cb4 (59)
  check('transposing', 'sounding MIDI pitches', [64, 69, 75, 59], notesOf(st).map(x => x.realValue))
  check('transposing', 'written (display) MIDI pitches', [66, 71, 77, 61], notesOf(st).map(x => x.displayValue))
  check('transposing', 'written key fifths kept', 1, st.bars[0].keySignature)
  check('transposing', 'accidental modes of written notes', ['ForceSharp', 'ForceNatural', 'ForceSharp', 'ForceFlat'], notesOf(st).map(x => at.model.NoteAccidentalMode[x.accidentalMode]))
  check('transposing', 'diatonic interval of transposition kept (-1 step)', -1, st.displayTranspositionDiatonic ?? null)
}

// 5. Two voices with different rhythms (backup).
{
  const xml = one(`<measure number="1">${attrs(2)}
    ${n('E', 5, 4, 'half', { pre: '<voice>1</voice>' })}${n('F', 5, 4, 'half', { pre: '<voice>1</voice>' })}
    <backup><duration>8</duration></backup>
    ${n('C', 4, 3, 'quarter', { pre: '<voice>2</voice>', post: '<dot/>' })}${n('D', 4, 1, 'eighth', { pre: '<voice>2</voice>' })}${n('E', 4, 4, 'half', { pre: '<voice>2</voice>' })}
  </measure>`)
  const s = load(xml)
  const bar = s.tracks[0].staves[0].bars[0]
  check('two-voices', 'voice count with content', 2, bar.voices.filter(v => v.beats.some(b => !b.isEmpty)).length)
  check('two-voices', 'voice 1 starts', [0, 1920], bar.voices[0].beats.map(b => b.playbackStart))
  check('two-voices', 'voice 2 starts', [0, 1440, 1920], bar.voices[1].beats.map(b => b.playbackStart))
}

// 6. Ties across a bar line: (a) with both <tie> and <tied>; (b) only <tie> (sound) — legal MusicXML; (c) only <tied>.
for (const [label, start, stop] of [
  ['tie+tied', '<tie type="start"/>', '<tie type="stop"/>'],
  ['tie-only', '<tie type="start"/>', '<tie type="stop"/>'],
  ['tied-only', '', ''],
]) {
  const nt = label === 'tie-only' ? '' : '<notations><tied type="start"/></notations>'
  const ntStop = label === 'tie-only' ? '' : '<notations><tied type="stop"/></notations>'
  const xml = one(`<measure number="1">${attrs(1)}${r(3, 'half', '')}<note><pitch><step>G</step><octave>4</octave></pitch><duration>1</duration>${start}<type>quarter</type>${nt}</note></measure>
    <measure number="2"><note><pitch><step>G</step><octave>4</octave></pitch><duration>4</duration>${stop}<type>whole</type>${ntStop}</note></measure>`)
  const s = load(xml)
  const notes = notesOf(s.tracks[0].staves[0])
  check('ties', `${label}: second note is tie destination`, true, notes[1].isTieDestination)
}

// 7. Repeat with first and second endings.
{
  const xml = one(`<measure number="1">${attrs(1)}<barline location="left"><repeat direction="forward"/></barline>${n('C', 4, 4, 'whole')}</measure>
    <measure number="2"><barline location="left"><ending number="1" type="start"/></barline>${n('D', 4, 4, 'whole')}<barline location="right"><ending number="1" type="stop"/><repeat direction="backward"/></barline></measure>
    <measure number="3"><barline location="left"><ending number="2" type="start"/></barline>${n('E', 4, 4, 'whole')}<barline location="right"><ending number="2" type="discontinue"/></barline></measure>
    <measure number="4">${n('F', 4, 4, 'whole')}</measure>`)
  const s = load(xml)
  check('repeat-endings', 'repeatStart/repeatCount/alternateEndings per bar',
    [[true, 0, 0], [false, 2, 1], [false, 0, 2], [false, 0, 0]],
    s.masterBars.map(m => [m.isRepeatStart, m.repeatCount, m.alternateEndings]))
  globalThis.__repeatScore = s
}

// 8. TAB with capo 2 and drop-D tuning; fret/string given on a single TAB staff.
{
  const tuning = [['D', 2], ['A', 2], ['D', 3], ['G', 3], ['B', 3], ['E', 4]]
  const sd = `<staff-details><staff-lines>6</staff-lines>${tuning.map(([st, o], i) => `<staff-tuning line="${i + 1}"><tuning-step>${st}</tuning-step><tuning-octave>${o}</tuning-octave></staff-tuning>`).join('')}<capo>2</capo></staff-details>`
  const tn = (step, oct, str, fret, alter = '') => `<note><pitch><step>${step}</step>${alter !== '' ? `<alter>${alter}</alter>` : ''}<octave>${oct}</octave></pitch><duration>1</duration><type>quarter</type><notations><technical><string>${str}</string><fret>${fret}</fret></technical></notations></note>`
  // MusicXML pitch is sounding-for-guitar-notation (written octave up conventionally handled via clef octave);
  // We give pitches consistent with: open D2 + capo 2 + fret 0 = E2 (MusicXML fret is relative to capo? -> spec: fret numbers are absolute; capo is separate)
  // Use string 6 fret 2 -> D2+2 = E2; string 1 fret 0 -> E4; string 1 fret 3 -> G4; string 6 fret 0 -> D2.
  const xml = one(`<measure number="1"><attributes><divisions>1</divisions><key><fifths>0</fifths></key><time><beats>4</beats><beat-type>4</beat-type></time><clef><sign>TAB</sign><line>5</line></clef>${sd}</attributes>
    ${tn('E', 2, 6, 2)}${tn('E', 4, 1, 0)}${tn('G', 4, 1, 3)}${tn('D', 2, 6, 0)}</measure>`, 'Guitar')
  const s = load(xml)
  const st = s.tracks[0].staves[0]
  const ns = notesOf(st)
  check('tab-capo', 'tuning (alphaTab order high->low)', [64, 59, 55, 50, 45, 38], st.tuning)
  check('tab-capo', 'capo', 2, st.capo)
  check('tab-capo', 'alphaTab string numbers (1 = lowest in alphaTab) ', [1, 6, 6, 1], ns.map(x => x.string))
  check('tab-capo', 'frets kept', [2, 0, 3, 0], ns.map(x => x.fret))
  check('tab-capo', 'sounding pitch derived from string+fret (MusicXML pitch E2,E4,G4,D2 => 40,64,67,38)', [40, 64, 67, 38], ns.map(x => x.realValue))
  results.at(-1).note = 'If capo is added on top of the absolute MusicXML fret, values are +2.'
}

// 9. Quarter-tone and other alterations.
{
  const xml = one(`<measure number="1">${attrs(1)}${n('C', 4, 1, 'quarter', { post: '<accidental>quarter-sharp</accidental>' }, 0.5)}${n('E', 4, 1, 'quarter', { post: '<accidental>three-quarters-flat</accidental>' }, -1.5)}${n('F', 4, 1, 'quarter', { post: '<accidental>triple-sharp</accidental>' }, 3)}${n('B', 4, 1, 'quarter', {}, -1)}</measure>`)
  const s = load(xml)
  const ns = notesOf(s.tracks[0].staves[0])
  check('microtones', 'sounding values (ideal 60.5, 62.5, 68, 70)', [60.5, 62.5, 68, 70], ns.map(x => x.realValue))
  check('microtones', 'any warning emitted for lost alteration', true, logs.length > 0)
  results.at(-1).logs = logs.slice()
  check('microtones', 'spelling modes', ['?', '?', 'triple-sharp', 'ForceFlat'], ns.map(x => at.model.NoteAccidentalMode[x.accidentalMode]))
}

// 10. Unpitched percussion with two score-instruments.
{
  const xml = doc(`<score-part id="P1"><part-name>Drums</part-name>
      <score-instrument id="P1-I36"><instrument-name>Bass Drum 1</instrument-name></score-instrument>
      <score-instrument id="P1-I39"><instrument-name>Acoustic Snare</instrument-name></score-instrument>
      <midi-instrument id="P1-I36"><midi-channel>10</midi-channel><midi-unpitched>36</midi-unpitched></midi-instrument>
      <midi-instrument id="P1-I39"><midi-channel>10</midi-channel><midi-unpitched>39</midi-unpitched></midi-instrument></score-part>`,
    `<part id="P1"><measure number="1"><attributes><divisions>1</divisions><time><beats>2</beats><beat-type>4</beat-type></time><clef><sign>percussion</sign></clef><staff-details><staff-lines>5</staff-lines></staff-details></attributes>
      <note><unpitched><display-step>F</display-step><display-octave>4</display-octave></unpitched><duration>1</duration><instrument id="P1-I36"/><type>quarter</type></note>
      <note><unpitched><display-step>C</display-step><display-octave>5</display-octave></unpitched><duration>1</duration><instrument id="P1-I39"/><type>quarter</type></note>
    </measure></part>`)
  const s = load(xml)
  const st = s.tracks[0].staves[0]
  const ns = notesOf(st)
  check('percussion', 'staff isPercussion', true, st.isPercussion)
  check('percussion', 'output MIDI keys (GM 36 bass drum, 39 hand clap per GM; MusicXML gives 1-based -> 35/38?)', [35, 38], ns.map(x => x.percussionArticulation >= 0 ? s.tracks[0].percussionArticulations[x.percussionArticulation].outputMidiNumber : null))
  results.at(-1).note = 'MusicXML midi-unpitched is 1-based (1-128), so 36 means MIDI key 35 and 39 means key 38.'
  check('percussion', 'instrument names preserved', ['Bass Drum 1', 'Acoustic Snare'], ns.map(x => x.percussionArticulation >= 0 ? s.tracks[0].percussionArticulations[x.percussionArticulation].elementType : null))
}

// 11. Tempo: measure-level <sound tempo> vs direction <sound tempo>; dotted-quarter metronome in 6/8; mid-bar tempo.
{
  const xml = one(`<measure number="1">${attrs(2, 6, 8)}<sound tempo="90"/>${n('C', 4, 6, 'half', { post: '<dot/>' })}</measure>
    <measure number="2"><direction><direction-type><metronome><beat-unit>quarter</beat-unit><beat-unit-dot/><per-minute>60</per-minute></metronome></direction-type></direction>${n('C', 4, 3, 'quarter', { post: '<dot/>' })}
      <direction><direction-type><words>rit.</words></direction-type><sound tempo="72"/></direction>${n('C', 4, 3, 'quarter', { post: '<dot/>' })}</measure>`)
  const s = load(xml)
  const ta = s.masterBars.map(m => m.tempoAutomations.map(a => [a.value, a.ratioPosition]))
  check('tempo', 'bar 1 tempo from measure-level <sound tempo="90"> at ratio 0', [[90, 0]], ta[0])
  check('tempo', 'bar 2 tempos: dotted-quarter=60 -> 90 q/min at 0; 72 q/min at 0.5', [[90, 0], [72, 0.5]], ta[1])
}

// 12. Clefs not in the alphaTab Clef enum and clef-octave-change +2.
{
  const xml = one(`<measure number="1"><attributes><divisions>1</divisions><time><beats>1</beats><beat-type>4</beat-type></time><clef><sign>F</sign><line>3</line></clef></attributes>${n('C', 3, 1, 'quarter')}</measure>
    <measure number="2"><attributes><clef><sign>C</sign><line>1</line></clef></attributes>${n('C', 4, 1, 'quarter')}</measure>
    <measure number="3"><attributes><clef><sign>G</sign><line>2</line><clef-octave-change>2</clef-octave-change></clef></attributes>${n('C', 6, 1, 'quarter')}</measure>`)
  const s = load(xml)
  const st = s.tracks[0].staves[0]
  check('clefs', 'clefs F3, C1, G2^15', ['F3', 'C1', 'G2'], st.bars.map(b => at.model.Clef[b.clef]))
  check('clefs', 'bar 3 clef ottava 15ma', '_15ma', at.model.Ottavia[st.bars[2].clefOttava])
}

// 13. Additive and composite time signatures, common vs cut.
{
  const xml = one(`<measure number="1"><attributes><divisions>2</divisions><time><beats>3+2</beats><beat-type>8</beat-type></time></attributes>${n('C', 4, 5, 'quarter', { post: '<dot/><dot/>' })}</measure>
    <measure number="2"><attributes><time symbol="cut"><beats>2</beats><beat-type>2</beat-type></time></attributes>${n('C', 4, 8, 'whole')}</measure>`)
  const s = load(xml)
  check('time-sig', 'bar1 numerator grouping 3+2 preserved', '3+2', String(s.masterBars[0].timeSignatureNumerator))
  check('time-sig', 'bar2 cut (not common)', 'cut', s.masterBars[1].timeSignatureCommon ? 'common-or-cut' : 'normal')
}

// 14. Cue note and grace note.
{
  const xml = one(`<measure number="1">${attrs(1, 2, 4)}<note><cue/><pitch><step>A</step><octave>4</octave></pitch><duration>1</duration><type>quarter</type></note>${n('B', 4, 1, 'quarter')}</measure>`)
  const s = load(xml)
  check('cue', 'cue note kept as non-sounding (2 notes in bar)', 2, notesOf(s.tracks[0].staves[0]).length)
}

// 15. Septuplet with divisions=7 (non-integer alphaTab ticks).
{
  const tm = { post: '<time-modification><actual-notes>7</actual-notes><normal-notes>4</normal-notes></time-modification>' }
  const xml = one(`<measure number="1">${attrs(7, 1, 4)}${Array.from({ length: 7 }, () => n('C', 5, 1, '16th', tm)).join('')}</measure>`)
  const s = load(xml)
  const bs = beatsOf(s.tracks[0].staves[0])
  check('septuplet', 'durations exact 960/7 each', Array(7).fill(960 / 7), bs.map(b => b.playbackDuration))
  check('septuplet', 'starts are integers', true, bs.every(b => Number.isInteger(b.playbackStart)))
  results.at(-1).actualDetail = bs.map(b => b.playbackStart)
}

// 16. Part groups: two parts in a bracket group + piano with two staves in one part.
{
  const xml = doc(`<part-group number="1" type="start"><group-name>Strings</group-name><group-symbol>bracket</group-symbol></part-group>
      <score-part id="P1"><part-name>Violin I</part-name></score-part><score-part id="P2"><part-name>Violin II</part-name></score-part>
      <part-group number="1" type="stop"/><score-part id="P3"><part-name>Piano</part-name></score-part>`,
    `<part id="P1"><measure number="1">${attrs(1)}${n('A', 4, 4, 'whole')}</measure></part>
     <part id="P2"><measure number="1">${attrs(1)}${n('E', 4, 4, 'whole')}</measure></part>
     <part id="P3"><measure number="1"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time><staves>2</staves><clef number="1"><sign>G</sign><line>2</line></clef><clef number="2"><sign>F</sign><line>4</line></clef></attributes>
       ${n('C', 5, 4, 'whole', { pre: '<voice>1</voice>', post: '<staff>1</staff>' })}<backup><duration>4</duration></backup>${n('C', 3, 4, 'whole', { pre: '<voice>5</voice>', post: '<staff>2</staff>' })}</measure></part>`)
  const s = load(xml)
  check('part-groups', 'tracks and staves', [['Violin I', 1], ['Violin II', 1], ['Piano', 2]], s.tracks.map(t => [t.name, t.staves.length]))
  results.at(-1).nameCodes = s.tracks.map(t => [...t.name].map(c => c.charCodeAt(0)))
  check('part-groups', 'group name "Strings" retained anywhere in the model', true, at.model.JsonConverter.scoreToJson(s).includes('Strings'))
}

// 17. D.S. al Coda structure.
{
  const xml = one(`<measure number="1">${attrs(1)}${n('C', 4, 4, 'whole')}</measure>
    <measure number="2"><direction placement="above"><direction-type><segno/></direction-type><sound segno="s1"/></direction>${n('D', 4, 4, 'whole')}</measure>
    <measure number="3">${n('E', 4, 4, 'whole')}<direction placement="above"><direction-type><words>To Coda</words></direction-type><sound tocoda="c1"/></direction></measure>
    <measure number="4">${n('F', 4, 4, 'whole')}<direction placement="above"><direction-type><words>D.S. al Coda</words></direction-type><sound dalsegno="s1"/></direction></measure>
    <measure number="5"><direction placement="above"><direction-type><coda/></direction-type><sound coda="c1"/></direction>${n('G', 4, 4, 'whole')}</measure>`)
  const s = load(xml)
  check('ds-al-coda', 'directions per bar', [[], ['TargetSegno'], ['JumpDaCoda'], ['JumpDalSegnoAlCoda'], ['TargetCoda']],
    s.masterBars.map(m => [...(m.directions ?? [])].map(d => at.model.Direction[d])))
  globalThis.__dsScore = s
}

// Playback order of repeat/endings and D.S. al Coda via MIDI generation (bar sequence).
function barSequence(score) {
  const midi = new at.midi.MidiFile()
  const handler = new at.midi.AlphaSynthMidiFileHandler(midi, true)
  const gen = new at.midi.MidiFileGenerator(score, new at.Settings(), handler)
  gen.generate()
  const seq = []
  for (const mb of gen.tickLookup.masterBars) seq.push(mb.masterBar.index + 1)
  return seq
}
{
  const mb4 = globalThis.__dsScore.masterBars[3]
  mb4.directions.delete(at.model.Direction.JumpDalSegno)
  mb4.directions.add(at.model.Direction.JumpDalSegnoAlCoda)
  check('ds-al-coda', 'control: same score with bar 4 direction replaced by JumpDalSegnoAlCoda (GP model)', [1, 2, 3, 4, 2, 3, 5], barSequence(globalThis.__dsScore))
  mb4.directions.delete(at.model.Direction.JumpDalSegnoAlCoda)
  mb4.directions.add(at.model.Direction.JumpDalSegno)
}
check('repeat-endings', 'played bar order (1-based)', [1, 2, 1, 3, 4], barSequence(globalThis.__repeatScore))
check('ds-al-coda', 'played bar order (1-based)', [1, 2, 3, 4, 2, 3, 5], barSequence(globalThis.__dsScore))

for (const x of results) console.log(JSON.stringify(x))
const pass = results.filter(x => x.pass).length
console.error(`checks: ${results.length}, matching the MusicXML expectation: ${pass}, deviating: ${results.length - pass}`)
