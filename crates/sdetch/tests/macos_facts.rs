//! The parsing half of the macOS platform, on hand-written `diskutil` plists. Nothing here
//! runs a command or opens a disk.

use sdetch::platform::Disk;
use sdetch::platform::macos::{disk_from_plist, system_disks, whole_disks};
use sdetch_core::policy::{Policy, Refusal, check};

fn plist(name: &str) -> plist::Value {
    let path = format!(
        "{}/tests/fixtures/diskutil/{name}.plist",
        env!("CARGO_MANIFEST_DIR")
    );
    plist::Value::from_file(path).unwrap()
}

fn disk(name: &str, system: &[String]) -> Disk {
    disk_from_plist(&plist(name), system).unwrap()
}

fn verdict(d: &Disk) -> Result<(), Refusal> {
    check(&d.facts, &Policy::DEFAULT)
}

#[test]
fn system_disks_of_the_boot_volume() {
    let mut got = system_disks(&plist("root"));
    got.sort();
    assert_eq!(got, ["disk0", "disk3"]);
}

#[test]
fn usb_stick_and_builtin_card_reader_are_accepted() {
    let system = system_disks(&plist("root"));
    let usb = disk("usb-stick", &system);
    assert_eq!(
        (usb.id.as_str(), usb.name.as_str()),
        ("disk4", "Example Reader")
    );
    assert_eq!(usb.node(), "/dev/disk4");
    assert_eq!(usb.raw_node(), "/dev/rdisk4");
    assert_eq!(verdict(&usb), Ok(()));
    assert_eq!(verdict(&disk("sd-builtin", &system)), Ok(()));
}

#[test]
fn the_rest_is_refused() {
    let system = system_disks(&plist("root"));
    assert_eq!(verdict(&disk("internal", &system)), Err(Refusal::System));
    assert_eq!(verdict(&disk("internal", &[])), Err(Refusal::Internal));
    assert_eq!(verdict(&disk("dmg", &system)), Err(Refusal::Virtual));
    assert_eq!(
        verdict(&disk("missing-keys", &system)),
        Err(Refusal::NotWhole)
    );
    // A disk with no registry name falls back to the media name.
    assert_eq!(disk("dmg", &system).name, "Example Image");
}

#[test]
fn a_usb_stick_in_the_system_list_is_refused() {
    let d = disk("usb-stick", &["disk4".to_string()]);
    assert_eq!(verdict(&d), Err(Refusal::System));
}

#[test]
fn no_device_identifier_is_no_disk() {
    let empty = plist::Value::Dictionary(plist::Dictionary::new());
    assert!(disk_from_plist(&empty, &[]).is_none());
}

#[test]
fn whole_disks_of_the_list() {
    assert_eq!(whole_disks(&plist("list")), ["disk0", "disk4", "disk6"]);
}
