//! Boundaries hold for source and project independently, including pre-roll.
mod common;

use common::registration;

#[test]
fn device_zero_and_file_zero_are_independent_of_source_zero() {
    let mut reg = registration();
    reg.offset = 256;
    assert_eq!(reg.position(1024, 1024).unwrap(), (256, 48_160));
    assert_eq!(reg.position(1024, 7680).unwrap(), (6912, 54_816));
    assert!(reg.position(1024, 1023).is_err());
    reg.placement = -500;
    reg.correction = 30;
    assert_eq!(reg.position(1024, 1024).unwrap(), (256, -214));
}

#[test]
fn conversion_checks_the_final_signed_value_and_unsigned_source() {
    let mut reg = registration();
    reg.placement = i64::MIN;
    reg.correction = -1;
    assert!(reg.validate().is_err());
    reg.offset = 1;
    assert_eq!(reg.position(0, 0).unwrap(), (1, i64::MIN));
    reg.offset = u64::MAX;
    reg.correction = 0;
    assert_eq!(reg.position(0, 0).unwrap(), (u64::MAX, i64::MAX));
    assert!(reg.position(0, 1).is_err());
    assert!(reg.validate().is_err());
    reg.correction = 1;
    assert!(reg.validate().is_err());
}

#[test]
fn unrepresentable_placement_cannot_arm_or_publish_a_registration() {
    let dir = common::Temp::new();
    let mut device = librecompose_capture::Recorder::prepare(common::setup()).unwrap();
    let mut reg = registration();
    reg.placement = i64::MAX;
    reg.correction = 1;
    let store = librecompose_capture::Store::new(dir.path(), reg.lineage);
    assert!(matches!(
        device.arm(&store, reg, 256),
        Err(librecompose_capture::Error::Invalid(_))
    ));
    assert!(store.scan_all().unwrap().is_empty());
}
