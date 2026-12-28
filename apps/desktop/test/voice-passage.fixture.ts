const openStrings = [
  ["E", 2],
  ["A", 2],
  ["D", 3],
  ["G", 3],
  ["B", 3],
  ["E", 4],
] as const;

const tuning = openStrings
  .map(
    ([pitch, octave], index) =>
      `<staff-tuning line="${index + 1}"><tuning-step>${pitch}</tuning-step>` +
      `<tuning-octave>${octave}</tuning-octave></staff-tuning>`,
  )
  .join("");
const setup =
  "<attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time>" +
  "<clef><sign>G</sign><line>2</line><clef-octave-change>-1</clef-octave-change></clef>" +
  `<staff-details><staff-lines>6</staff-lines>${tuning}<capo>0</capo></staff-details>` +
  "<transpose><diatonic>0</diatonic><chromatic>0</chromatic><octave-change>-1</octave-change></transpose>" +
  "</attributes>";

function quarter(voice: 1 | 4, string?: number, tie?: "start" | "stop", chord = false): string {
  const rhythm = `<voice>${voice}</voice><type>quarter</type>`;
  if (string === undefined) return `<note><rest/><duration>1</duration>${rhythm}</note>`;
  const pitch = openStrings.at(-string);
  if (!pitch) throw new Error(`The exercise has no string ${string}.`);
  const [step, octave] = pitch;
  const join = chord ? "<chord/>" : "";
  const sound = tie ? `<tie type="${tie}"/>` : "";
  const ink = tie ? `<tied type="${tie}"/>` : "";
  return (
    `<note>${join}<pitch><step>${step}</step><octave>${octave + 1}</octave></pitch>` +
    `<duration>1</duration>${sound}${rhythm}<notations>${ink}` +
    `<technical><string>${string}</string><fret>0</fret></technical></notations></note>`
  );
}

/** An original two-voice exercise with a single tied chord and a different occupied destination. */
export function voicePassageMusicXml(): Buffer {
  const lower = new Map([
    ["16.4", quarter(4, 2, "start") + quarter(4, 3, undefined, true)],
    ["17.1", quarter(4, 2, "stop")],
    ["18.3", quarter(4, 6)],
    ["18.4", quarter(4, 4)],
    ["19.1", quarter(4, 5)],
    ["19.2", quarter(4, 6)],
  ]);
  return passageMusicXml(20, lower);
}

/** An original exercise with a tie into bar 17 and a matching quarter after its destination. */
export function incomingTieMusicXml(): Buffer {
  return passageMusicXml(
    32,
    new Map([
      ["16.4", quarter(4, 2, "start") + quarter(4, 3, undefined, true)],
      ["17.1", quarter(4, 2, "stop")],
      ["17.2", quarter(4, 2)],
    ]),
  );
}

function passageMusicXml(count: number, lower: ReadonlyMap<string, string>): Buffer {
  const measures = Array.from({ length: count }, (_, index) => {
    const bar = index + 1;
    const upper = [quarter(1, 1), quarter(1), quarter(1), quarter(1, 1)].join("");
    const voice4 = [1, 2, 3, 4].map((beat) => lower.get(`${bar}.${beat}`) ?? quarter(4)).join("");
    return (
      `<measure number="${bar}">${bar === 1 ? setup : ""}${upper}<backup><duration>4</duration></backup>` +
      `${voice4}</measure>`
    );
  }).join("");
  return Buffer.from(
    '<?xml version="1.0" encoding="UTF-8"?><score-partwise version="4.0">' +
      '<part-list><score-part id="guitar"><part-name>Guitar</part-name></score-part></part-list>' +
      `<part id="guitar">${measures}</part></score-partwise>`,
  );
}
