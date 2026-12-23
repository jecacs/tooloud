//! The region in a file: two mappings are one memory.

use std::collections::HashSet;

use librecompose_audio_handoff::{Layout, Region, Sample, Word};
use librecompose_audio_handoff_process::RegionFile;

/// Six inputs, two outputs, two slots of 100 frames: 48 words, 1,600 samples.
fn layout() -> Layout {
    Layout::new(6, 2, 2, 100).expect("it is valid")
}

#[test]
fn a_new_region_is_empty() {
    let region = RegionFile::create(layout()).expect("there is room");
    let region = region.map().expect("it can be mapped");
    assert_eq!((region.words().len(), region.samples().len()), (48, 1_600));
    assert!(region.words().iter().all(|word| word.load() == 0));
    assert!(region.samples().iter().all(|sample| sample.load() == 0));
}

#[test]
fn what_is_written_through_one_mapping_is_read_through_the_other() {
    let file = RegionFile::create(layout()).expect("there is room");
    let [here, there] = [0, 1].map(|_| file.map().expect("it can be mapped"));
    // Every word and every sample gets a value of its own, so a place that is
    // off by one would show.
    for (value, word) in (1..).zip(here.words()) {
        word.store(value << 40 | value);
    }
    for (value, sample) in (1..).zip(there.samples()) {
        sample.store(value);
    }
    let words = there.words().iter().map(Word::load);
    assert!(words.eq((1..=48).map(|value| value << 40 | value)));
    let samples = here.samples().iter().map(Sample::load);
    assert!(samples.eq(1..=1_600));
}

#[test]
fn a_mapping_outlives_its_file_and_the_other_mapping() {
    let file = RegionFile::create(layout()).expect("there is room");
    let [here, there] = [0, 1].map(|_| file.map().expect("it can be mapped"));
    here.words()[47].store(7);
    here.samples()[1_599].store(9);
    drop(file);
    drop(here);
    assert_eq!(there.words()[47].load(), 7);
    assert_eq!(there.samples()[1_599].load(), 9);
}

#[test]
fn a_mapping_gives_all_of_its_addresses_back() {
    let file = RegionFile::create(layout()).expect("there is room");
    let addresses: HashSet<usize> = (0..1_000)
        .map(|_| {
            let region = file.map().expect("it can be mapped");
            region.words().as_ptr().addr()
        })
        .collect();
    // If a page of each one stayed, no two could lie at the same place.
    assert!(addresses.len() < 1_000);
}
