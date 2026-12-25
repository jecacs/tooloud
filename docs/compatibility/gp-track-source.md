# Guitar Pro 7 and 8 track import

A positively identified GP7 or GP8 container can provide one to eight linked guitar tracks. Import reviews the entire score before replacement. The numbered guitar labels follow the order in `MasterTrack/Tracks`. The review identifies each part whose nonempty source name or short name differs from its numbered label. Source sound names are disclosed when omitted. Each track keeps its own written notes, rests, stops and supported dynamics. All tracks use the source's shared measures, meters, keys and opening quarter-note tempo.

Multipart files must name an explicit matching `GPVersion`. A file identified only by its encoding retains the single-track rules. Each guitar needs one treble staff, voice 1, standard six-string tuning, zero capo and the established written octave transposition. Every track needs an independent staff bar and voice in every master bar. Written notes and rests must account for the entire measure. The importer refuses missing, repeated or orphaned records in a multipart source. Reused beat, note and rhythm definitions can supply separate written occurrences. The importer resolves a beat’s source references once, checks track-dependent beat fields once per track and reads each shared note and rhythm definition once per file. Each repeated occurrence contains only the checked musical values. The 65,536 beat and note occurrence limit applies to the whole score. The container and XML limits also apply to the whole file.

The existing [modern import qualification](import-modern.md) still governs the editable written profile for spelling, rhythms, dynamics and form. GP5, GP6 and unidentified GP-family imports keep their previous track limits. Import approval replaces the score only after all tracks pass source checks and projection validation.

## Static source settings

The review discloses omitted score and staff presentation, source track names, static guitar presets, their names and settings, and slash display where the source encodes it. MIDI preview uses Too Loud's preview instrument. A GP7 clean electric preset qualifies for omission only when program 27, the pitched electric guitar equipment declaration, the Clean Guitar path, the Strat-Guitar patch and pickup position 2 agree. The static Combo Top 30 amp has eight parameters. A GP7 acoustic steel preset can include the Concert Hall reverb with six parameters. The importer checks whether opening sound assignments refer to the declared preset. Sound changes, later automation and unknown settings block editing.

Slash display may come from the part-view configuration or from a beat carrying explicit independent sounded notes. Every bar needs written notes or rests for its full duration, and beat-level slash display needs independent sounded notes.

## Guitar techniques

The [Let ring importer](let-ring-import.md) preserves qualified per-note marks for explicitly identified GP7 and GP8 scores. Unsupported Let ring sources stay outside the editable profile. The review locates authored palm mute, slides, bends, hammer-ons or pull-offs and vibrato at the first affected written beat of each track. Ties are refused. Unrecognized playback and notation semantics still block editing. Diagnostics identify the source part in master-track order and add the measure, voice and beat when those are known.

## Verification

The source tests use original one-bar guitar exercises with different frets, MIDI programs and dynamics. They check reversed declarations, reversed master order, exact time, independent references, track-local omissions, blocked techniques, repeated wide definitions and the aggregate expansion boundary. The import worker controls cover GP7 and GP8 two-guitar containers, further track counts, malformed and unsupported siblings, and technical files with recognized static presets and layout. The [desktop test instructions](../../apps/desktop/README.md#check-it) cover the portable automated suites. Native Apple Silicon interaction and a broader Guitar Pro corpus require separate qualification.
