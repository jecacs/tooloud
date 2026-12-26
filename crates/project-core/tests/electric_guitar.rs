use librecompose_project_core::{Capo, Fret, FrettedInstrument, Transposition, Tuning, ValueError};

#[test]
fn electric_identity_is_explicit_with_its_own_string_limit() {
    let standard = Tuning::standard_guitar();
    let highest = Fret::new(22);
    let capo = Capo::NONE;
    let transposition = Transposition::OCTAVE_DOWN;
    let generic = FrettedInstrument::new(standard.clone(), highest, capo, transposition).unwrap();
    let electric =
        FrettedInstrument::electric_guitar(standard.clone(), highest, capo, transposition).unwrap();
    assert_eq!(generic, FrettedInstrument::standard_guitar(capo).unwrap());
    assert_eq!(
        generic,
        FrettedInstrument::guitar(standard.clone(), highest, capo).unwrap()
    );
    assert_eq!(
        generic,
        FrettedInstrument::bass(standard.clone(), highest, capo).unwrap()
    );
    assert!(!generic.is_electric_guitar());
    assert_ne!(generic, electric);
    assert!(electric.is_electric_guitar());
    assert_eq!(electric.tuning(), generic.tuning());
    assert_eq!(electric.highest_fret(), generic.highest_fret());
    assert_eq!(electric.capo(), generic.capo());
    assert_eq!(electric.transposition(), generic.transposition());

    let nine = Tuning::new(standard.open_strings().iter().copied().cycle().take(9)).unwrap();
    let electric =
        FrettedInstrument::electric_guitar(nine.clone(), highest, capo, transposition).unwrap();
    assert_eq!(electric.tuning(), &nine);
    let ten = Tuning::new(standard.open_strings().iter().copied().cycle().take(10)).unwrap();
    assert_eq!(
        FrettedInstrument::electric_guitar(ten.clone(), highest, capo, transposition),
        Err(ValueError::TooManyElectricGuitarStrings(10))
    );
    let generic = FrettedInstrument::new(ten.clone(), highest, capo, transposition).unwrap();
    assert_eq!(generic.tuning(), &ten);
    assert!(!generic.is_electric_guitar());
    let full = Tuning::new(standard.open_strings().iter().copied().cycle().take(255)).unwrap();
    let generic = FrettedInstrument::new(full, highest, capo, transposition).unwrap();
    assert_eq!(generic.tuning().open_strings().len(), 255);
}
