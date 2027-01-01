use std::collections::{BTreeMap, HashMap, HashSet};

use librecompose_project_core::{
    Dynamic, FrettedArticulation, LocalOffset, MeasurePosition, NoteContent, NoteDescription,
    PlaybackEvent, Rational, StaffId, Timeline, VoiceNumber,
};

use super::*;

pub(super) fn compile(
    project: &Project,
    session: SessionId,
    rate: SampleRate,
    parts: &[PartRoute],
    sources: &[SourceRoute],
    sustain: &[Sustain],
) -> Result<ScorePlan, Error> {
    let timeline = project.timeline();
    let end = timeline.end();
    let end_frame = timeline.tempo().frame(end, rate).map_err(Error::Time)?;
    if end_frame.get() <= 0 {
        return Err(Error::EmptyRange);
    }
    if parts.len() > MAX_INPUT_ENTRIES || sources.len() > MAX_INPUT_ENTRIES {
        return Err(Error::Bound(Bound::Routes));
    }
    if sustain.len() > MAX_SUSTAIN {
        return Err(Error::Bound(Bound::Sustain));
    }

    // Include suppressed tie continuations before asking core for either
    // materialized expansion. Also bound descriptions of unperformed measures.
    let mut expanded = 0;
    let mut descriptions = HashMap::new();
    let mut used_parts = HashSet::new();
    let mut marked_voices = HashSet::new();
    for description in project.describe_notes() {
        checked_count(descriptions.len(), 1, Bound::WrittenNotes)?;
        let occurrences = timeline
            .occurrences_of(description.position.measure())
            .len();
        expanded = checked_count(expanded, occurrences, Bound::NoteOccurrencesAndClips)?;
        if occurrences != 0 {
            used_parts.insert(description.part);
            if description.let_ring() {
                marked_voices.insert(description.voice);
            }
        }
        descriptions.insert(description.note, description);
    }
    let mut used_sources = HashSet::new();
    let mut clip_count = 0;
    for track in project.media().tracks() {
        let count = track.clips().len();
        expanded = checked_count(expanded, count, Bound::NoteOccurrencesAndClips)?;
        clip_count += count;
        used_sources.extend(track.clips().iter().map(|clip| clip.source()));
    }
    // Project::playback places clips using Media::source, a linear lookup.
    // Bound that cost as well as storage while retaining core placement.
    if clip_count
        .checked_mul(project.media().sources().len())
        .is_none_or(|lookups| lookups > MAX_MEDIA_LOOKUPS)
    {
        return Err(Error::Bound(Bound::MediaLookups));
    }
    let expected = project
        .playback_entries()
        .and_then(|entries| usize::try_from(entries).ok())
        .filter(|&entries| entries <= expanded)
        .ok_or(Error::Bound(Bound::NoteOccurrencesAndClips))?;

    let mut part_routes = HashMap::new();
    for &binding in parts {
        if binding.route.channel >= 16 {
            return Err(Error::InvalidPartRoute(binding));
        }
        if part_routes.insert(binding.part, binding.route).is_some() {
            return Err(Error::DuplicatePart(binding.part));
        }
        if !used_parts.contains(&binding.part) {
            return Err(Error::UnusedPart(binding.part));
        }
    }
    let mut source_routes = HashMap::new();
    for &binding in sources {
        if source_routes.insert(binding.source, binding.slot).is_some() {
            return Err(Error::DuplicateSource(binding.source));
        }
        if !used_sources.contains(&binding.source) {
            return Err(Error::UnusedSource(binding.source));
        }
    }

    let mut metadata = HashMap::with_capacity(source_routes.len());
    for source in project
        .media()
        .sources()
        .iter()
        .filter(|source| used_sources.contains(&source.id()))
    {
        let slot = *source_routes
            .get(&source.id())
            .ok_or(Error::MissingSource(source.id()))?;
        metadata.insert(source.id(), (source, slot));
    }
    let mut diagnostics = Vec::new();
    if !timeline.written_tempos().is_empty() {
        diagnostics.push(Diagnostic::WrittenTemposIgnored(
            timeline.written_tempos().len(),
        ));
    }
    if !timeline.repeat_markers().is_empty() {
        diagnostics.push(Diagnostic::RepeatMarksIgnored(
            timeline.repeat_markers().len(),
        ));
    }
    let (instruments, dynamics, grace_events) = score_inputs(project, &used_parts, &part_routes)?;
    if grace_events != 0 {
        diagnostics.push(Diagnostic::GraceRealizationUnsupported(grace_events));
    }

    let routes: HashSet<_> = part_routes.values().copied().collect();
    let sustain = place_sustain(timeline, rate, &routes, sustain, end_frame)?;
    let contexts = contexts(timeline, rate)?;

    let playback = project.playback(rate).map_err(Error::Playback)?;
    if let Some(first) = playback.unplaced().first() {
        return Err(Error::Unplaced(first.clone()));
    }
    let continuations = project.tie_continuations().map_err(Error::Playback)?;
    let mut ties = HashMap::with_capacity(continuations.len());
    for tie in continuations {
        let from = PerformedId {
            note: tie.from_note,
            occurrence: tie.from_occurrence,
        };
        let to = PerformedId {
            note: tie.to_note,
            occurrence: tie.to_occurrence,
        };
        if ties.insert(from, to).is_some() {
            return Err(Error::Tie(from));
        }
    }
    let let_ring = let_ring_releases(project, &marked_voices);

    let mut notes = Vec::with_capacity(expected.saturating_sub(clip_count));
    let mut clips = Vec::with_capacity(clip_count);
    for entry in playback.events() {
        match *entry {
            PlaybackEvent::Attack {
                note,
                event,
                occurrence,
                position,
                frame,
            } => {
                let id = PerformedId { note, occurrence };
                let description = descriptions.get(&note).ok_or(Error::Tie(id))?;
                if description.event != event {
                    return Err(Error::Tie(id));
                }
                let (segments, mut release) = resolve_span(timeline, id, &descriptions, &mut ties)?;
                let mut release_frame =
                    timeline.tempo().frame(release, rate).map_err(Error::Time)?;
                if position < PerformancePosition::ORIGIN
                    || position >= release
                    || release > end
                    || frame >= release_frame
                {
                    return Err(Error::NoteRange(id));
                }
                let articulation = description.articulation();
                let dead = articulation == Some(FrettedArticulation::Dead);
                // Tied chains keep their full release. For a single note, set the
                // release in musical time before mapping it through the tempo map.
                let mut ring_start = None;
                if segments.len() == 1 {
                    let overflow = || Error::Time(TempoError::ArithmeticOverflow);
                    let length = description.length.value();
                    let shortened_length = if dead {
                        let cap = Rational::new(1, 8).map_err(|_| overflow())?;
                        (length > cap).then_some(cap)
                    } else if description.palm_mute()
                        || articulation == Some(FrettedArticulation::Staccato)
                    {
                        let half = Rational::new(1, 2).map_err(|_| overflow())?;
                        Some(length.checked_mul(half).ok_or_else(overflow)?)
                    } else {
                        None
                    };
                    let articulated_release = if let Some(length) = shortened_length {
                        Some(position.checked_add(length).ok_or_else(overflow)?)
                    } else if let Some(&offset) = let_ring.get(&note) {
                        ring_start = Some(release);
                        Some(timeline.position(occurrence, offset).ok_or_else(overflow)?)
                    } else {
                        None
                    };
                    if let Some(articulated_release) = articulated_release {
                        release = articulated_release;
                        release_frame =
                            timeline.tempo().frame(release, rate).map_err(Error::Time)?;
                        if frame >= release_frame {
                            return Err(Error::NoteRange(id));
                        }
                    }
                }
                let emphasis = match articulation {
                    Some(FrettedArticulation::Accent) => 16,
                    Some(FrettedArticulation::HeavyAccent) => 32,
                    Some(FrettedArticulation::Tenuto) => 4,
                    _ => 0,
                };
                let dynamic = dynamics.velocity(description.voice, description.position);
                let velocity = if articulation == Some(FrettedArticulation::Ghost) {
                    dynamic.div_ceil(2).max(1)
                } else {
                    dynamic.saturating_add(emphasis).min(127)
                };
                let attack = description.attack();
                notes.push(PerformedNote {
                    part: description.part,
                    voice: description.voice,
                    percussion: attack.percussion_sound(),
                    route: part_routes[&description.part],
                    key: attack.midi().ok_or(Error::UnmappedPercussion(id))?,
                    dead,
                    velocity,
                    start: position,
                    end: release,
                    first_frame: frame,
                    end_frame: release_frame,
                    segments,
                    string: description.fingering().map(|stop| stop.string()),
                    ring_start,
                });
            }
            PlaybackEvent::Clip {
                track,
                clip,
                source,
                range,
                start,
                end,
            } => {
                let &(metadata, slot) =
                    metadata.get(&source).ok_or(Error::MissingSource(source))?;
                clips.push(PlacedClip {
                    track,
                    clip,
                    source,
                    slot,
                    range,
                    start,
                    end,
                    rate: metadata.rate(),
                    source_frames: metadata.frames(),
                });
            }
        }
    }
    if let Some(leftover) = ties.keys().next() {
        return Err(Error::Tie(*leftover));
    }

    // Core preserves score order for attacks rounded to the same frame.
    // Stable sort restores exact ordering inside each such group.
    notes.sort_by_key(|note| note.start);
    let holds = holds(
        &notes,
        |_| true,
        |_| false,
        |attack, held_by| {
            diagnostics.push(Diagnostic::SuppressedAttack { attack, held_by });
        },
    );
    Ok(ScorePlan {
        project: project.id(),
        revision: project.revision(),
        session,
        rate,
        end,
        end_frame,
        instruments,
        notes,
        holds,
        clips,
        sustain,
        contexts,
        diagnostics,
    })
}

fn checked_count(current: usize, add: usize, bound: Bound) -> Result<usize, Error> {
    current
        .checked_add(add)
        .filter(|&count| count <= MAX_INPUT_ENTRIES)
        .ok_or(Error::Bound(bound))
}

type WrittenPosition = (usize, LocalOffset);
type DynamicList = Vec<(WrittenPosition, Dynamic)>;

struct Dynamics {
    measures: HashMap<MeasureId, usize>,
    marks: HashMap<(StaffId, Option<VoiceNumber>), DynamicList>,
}

impl Dynamics {
    fn position(&self, position: MeasurePosition) -> WrittenPosition {
        (self.measures[&position.measure()], position.offset())
    }

    fn velocity(&self, voice: VoiceSlot, position: MeasurePosition) -> u8 {
        let written = self.position(position);
        let last = |scope| {
            let list = self.marks.get(&(voice.staff(), scope))?;
            let past = list.partition_point(|&(position, _)| position <= written);
            list.get(past.checked_sub(1)?).copied()
        };
        // At an equal written position the scoped mark wins. A later staff
        // mark overrides an earlier voice mark, matching Project::dynamic_at.
        let staff = last(None);
        let voice = last(Some(voice.voice()));
        let mark = match (staff, voice) {
            (Some(staff), Some(voice)) if voice.0 >= staff.0 => Some(voice),
            _ => staff.or(voice),
        };
        match mark.map_or(Dynamic::Mf, |(_, dynamic)| dynamic) {
            Dynamic::Ppp => 16,
            Dynamic::Pp => 32,
            Dynamic::P => 48,
            Dynamic::Mp => 64,
            Dynamic::Mf => 80,
            Dynamic::F => 96,
            Dynamic::Ff => 112,
            Dynamic::Fff => 127,
        }
    }
}

fn score_inputs(
    project: &Project,
    used_parts: &HashSet<PartId>,
    routes: &HashMap<PartId, Route>,
) -> Result<(Vec<Instrument>, Dynamics, usize), Error> {
    let mut dynamics = Dynamics {
        measures: project
            .timeline()
            .measures()
            .iter()
            .enumerate()
            .map(|(index, measure)| (measure.id(), index))
            .collect(),
        marks: HashMap::new(),
    };
    let mut instruments = Vec::with_capacity(routes.len());
    let mut mark_count = 0;
    let mut grace_count = 0;
    let parts = project.score().map_or(&[][..], |score| score.parts());
    for part in parts {
        let used = used_parts.contains(&part.id());
        if used {
            let binding = PartRoute {
                part: part.id(),
                route: *routes
                    .get(&part.id())
                    .ok_or(Error::MissingPart(part.id()))?,
            };
            instruments.push(Instrument {
                binding,
                assignment: part.instrument().clone(),
            });
        }
        for staff in part.staves() {
            for voice in staff.voices() {
                grace_count =
                    checked_count(grace_count, voice.grace_events().len(), Bound::GraceEvents)?;
            }
            if used {
                mark_count = checked_count(mark_count, staff.dynamics().len(), Bound::Dynamics)?;
                for mark in staff.dynamics() {
                    let position = dynamics.position(mark.position());
                    dynamics
                        .marks
                        .entry((staff.id(), mark.voice_scope()))
                        .or_default()
                        .push((position, mark.dynamic()));
                }
            }
        }
    }
    Ok((instruments, dynamics, grace_count))
}

fn let_ring_releases(
    project: &Project,
    marked_voices: &HashSet<VoiceSlot>,
) -> HashMap<NoteId, LocalOffset> {
    let mut releases = HashMap::new();
    if marked_voices.is_empty() {
        return releases;
    }
    let Some(score) = project.score() else {
        return releases;
    };
    for staff in score.parts().iter().flat_map(|part| part.staves()) {
        for voice in staff
            .voices()
            .iter()
            .filter(|voice| marked_voices.contains(&VoiceSlot::new(staff.id(), voice.number())))
        {
            let mut next = None;
            let mut next_attacks = HashMap::new();
            for event in voice.events().iter().rev() {
                if event.is_rest() || event.notes().iter().any(|note| note.fingering().is_none()) {
                    next = None;
                    continue;
                }

                let position = event.position();
                let end = event.end();
                let end_position = MeasurePosition::new(position.measure(), end);
                // Exact position equality also keeps the passage in one measure.
                let passage_end = match next {
                    Some((start, passage_end)) if start == end_position => passage_end,
                    _ => {
                        next_attacks.clear();
                        end
                    }
                };
                for note in event.notes() {
                    if let NoteContent::Fretted(fretted) = note.content()
                        && fretted.let_ring()
                    {
                        let string = fretted.fingering().string();
                        let release = next_attacks.get(&string).copied().unwrap_or(passage_end);
                        if release > end {
                            releases.insert(note.id(), release);
                        }
                    }
                }
                // Update only after resolving the whole chord. Chord mates
                // share an onset and cannot be subsequent string attacks.
                next_attacks.extend(
                    event
                        .notes()
                        .iter()
                        .filter_map(|note| Some((note.fingering()?.string(), position.offset()))),
                );
                next = Some((position, passage_end));
            }
        }
    }
    releases
}

fn resolve_span(
    timeline: &Timeline,
    first: PerformedId,
    descriptions: &HashMap<NoteId, NoteDescription>,
    ties: &mut HashMap<PerformedId, PerformedId>,
) -> Result<(Vec<Segment>, PerformancePosition), Error> {
    let mut segment = first;
    let mut segments = Vec::new();
    loop {
        let description = descriptions.get(&segment.note).ok_or(Error::Tie(segment))?;
        segments.push(Segment {
            id: segment,
            event: description.event,
        });
        // Consuming each edge at most once bounds the full traversal by the
        // preflight count. There is no recursive walk across the form.
        match ties.remove(&segment) {
            Some(next) => segment = next,
            None => {
                let end = timeline
                    .position(segment.occurrence, description.end)
                    .ok_or(Error::Time(TempoError::ArithmeticOverflow))?;
                return Ok((segments, end));
            }
        }
    }
}

pub(super) fn holds(
    notes: &[PerformedNote],
    mut can_group: impl FnMut(usize) -> bool,
    mut keep_onset: impl FnMut(usize) -> bool,
    mut suppressed: impl FnMut(PerformedId, PerformedId),
) -> Vec<Hold> {
    let mut holds: Vec<Hold> = Vec::new();
    let mut groups = BTreeMap::<(Route, u8), Vec<usize>>::new();
    for (index, note) in notes.iter().enumerate() {
        let key = (note.route, note.key);
        let mut group = (!note.dead && can_group(index)).then(|| groups.entry(key).or_default());
        let target = group.as_mut().and_then(|active| {
            // A newer split can expire before an earlier overlapping group.
            // Each index is added and retired at most once.
            while let Some(&held) = active.last() {
                if note.start < holds[held].end {
                    return (note.start == holds[held].start || !keep_onset(index)).then_some(held);
                }
                active.pop();
            }
            None
        });
        if let Some(held) = target {
            let hold = &mut holds[held];
            suppressed(
                note.segments[0].id,
                notes[hold.contributors[0]].segments[0].id,
            );
            hold.contributors.push(index);
            if note.end > hold.end {
                hold.end = note.end;
                hold.end_frame = note.end_frame;
            }
        } else {
            if let Some(active) = group {
                active.push(holds.len());
            }
            holds.push(Hold {
                contributors: vec![index],
                route: note.route,
                key: note.key,
                dead: note.dead,
                velocity: note.velocity,
                start: note.start,
                end: note.end,
                first_frame: note.first_frame,
                end_frame: note.end_frame,
            });
        }
    }
    holds
}

pub(super) fn preview_holds(
    notes: &[PerformedNote],
    mut independent: impl FnMut(usize) -> bool,
) -> Vec<Hold> {
    let grouped: Vec<_> = (0..notes.len()).map(|index| !independent(index)).collect();
    let mut releases: Vec<_> = notes
        .iter()
        .filter_map(|note| {
            Some((
                note.ring_start?,
                note.end,
                (note.route, note.key),
                note.string?,
            ))
        })
        .collect();
    releases.sort_by_key(|&(start, ..)| start);
    let mut releases = releases.into_iter().peekable();
    let mut active = HashMap::<_, HashMap<StringNumber, PerformancePosition>>::new();
    let mut distinct_onsets = HashSet::new();
    for (index, note) in notes.iter().enumerate() {
        while let Some(&(start, end, key, string)) = releases.peek() {
            if start > note.start {
                break;
            }
            releases.next();
            active
                .entry(key)
                .or_default()
                .entry(string)
                .and_modify(|latest| *latest = (*latest).max(end))
                .or_insert(end);
        }
        let key = (note.route, note.key);
        if grouped[index]
            && !note.dead
            && let Some(string) = note.string
            && active.get(&key).is_some_and(|strings| {
                strings
                    .iter()
                    .any(|(&held, &end)| held != string && end > note.start)
            })
        {
            distinct_onsets.insert((key, note.start));
        }
    }
    holds(
        notes,
        |index| grouped[index],
        |index| {
            let note = &notes[index];
            distinct_onsets.contains(&((note.route, note.key), note.start))
        },
        |_, _| {},
    )
}

fn place_sustain(
    timeline: &Timeline,
    rate: SampleRate,
    routes: &HashSet<Route>,
    changes: &[Sustain],
    end_frame: OutputFrame,
) -> Result<Vec<PlacedSustain>, Error> {
    let mut placed = Vec::with_capacity(changes.len());
    for &change in changes {
        if !routes.contains(&change.route) {
            return Err(Error::InvalidSustainRoute(change.route));
        }
        if change.at < PerformancePosition::ORIGIN || change.at >= timeline.end() {
            return Err(Error::SustainRange(change));
        }
        let frame = timeline
            .tempo()
            .frame(change.at, rate)
            .map_err(Error::Time)?;
        if frame >= end_frame {
            return Err(Error::SustainRange(change));
        }
        placed.push(PlacedSustain { change, frame });
    }
    placed.sort_by_key(|entry| (entry.frame, entry.change.route));
    for pair in placed.windows(2) {
        if (pair[0].frame, pair[0].change.route) == (pair[1].frame, pair[1].change.route) {
            return Err(Error::SustainOrder(pair[1].change));
        }
    }
    Ok(placed)
}

fn contexts(timeline: &Timeline, rate: SampleRate) -> Result<Vec<Context>, Error> {
    let meters: HashMap<_, _> = timeline
        .measures()
        .iter()
        .map(|measure| (measure.id(), measure.time_signature()))
        .collect();
    let mut occurrences = timeline.occurrences().peekable();
    let mut tempos = timeline
        .tempo()
        .changes()
        .iter()
        .copied()
        .filter(|change| change.at() > PerformancePosition::ORIGIN && change.at() < timeline.end())
        .peekable();
    let max_cuts = occurrences
        .len()
        .checked_add(timeline.tempo().changes().len())
        .ok_or(Error::Bound(Bound::Contexts))?;
    let mut result = Vec::with_capacity(max_cuts);
    let mut active = None;
    let mut tempo = timeline.tempo().mark_at(PerformancePosition::ORIGIN);
    while let Some(at) = occurrences
        .peek()
        .map(|&(_, at)| at)
        .into_iter()
        .chain(tempos.peek().map(|change| change.at()))
        .min()
    {
        if let Some(&(occurrence, start)) = occurrences.peek()
            && at == start
        {
            active = Some(occurrence);
            occurrences.next();
        }
        if let Some(&change) = tempos.peek()
            && at == change.at()
        {
            tempo = change.mark();
            tempos.next();
        }
        let occurrence = active.ok_or(Error::EmptyRange)?;
        let meter = *meters
            .get(&occurrence.measure())
            .ok_or(Error::MissingMeasure(occurrence.measure()))?;
        let frame = timeline.tempo().frame(at, rate).map_err(Error::Time)?;
        result.push(Context {
            at,
            frame,
            occurrence,
            meter,
            tempo,
        });
    }
    Ok(result)
}
