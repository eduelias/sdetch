//! The helper as the normal user, with the facts from hand-written plists. Nothing here runs
//! as root, runs `diskutil` or changes a device node.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const HELPER: &str = env!("CARGO_BIN_EXE_sdetch-grant");

/// A directory under the system temp directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sdetch-grant-{}-{n}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn plist(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n"
    )
}

fn root_plist(parent: &str) -> String {
    plist(&format!(
        "<key>ParentWholeDisk</key><string>{parent}</string>\n\
         <key>APFSPhysicalStores</key><array><dict>\
         <key>APFSPhysicalStore</key><string>disk0s2</string></dict></array>\n"
    ))
}

fn disk_plist(id: &str, internal: bool, bus: &str, name: &str) -> String {
    let b = |v: bool| if v { "<true/>" } else { "<false/>" };
    plist(&format!(
        "<key>DeviceIdentifier</key><string>{id}</string>\n\
         <key>Internal</key>{}\n\
         <key>WholeDisk</key><true/>\n\
         <key>RemovableMedia</key><true/>\n\
         <key>WritableMedia</key><true/>\n\
         <key>BusProtocol</key><string>{bus}</string>\n\
         <key>TotalSize</key><integer>32000000000</integer>\n\
         <key>DeviceBlockSize</key><integer>512</integer>\n\
         <key>VirtualOrPhysical</key><string>Physical</string>\n\
         <key>IORegistryEntryName</key><string>{name}</string>\n",
        b(internal)
    ))
}

/// A plist directory: `root.plist` (system on `system_disk`), a USB stick `disk4` named
/// `stick_name`, and an internal `disk2`.
fn plists(system_disk: &str, stick_name: &str) -> TempDir {
    let dir = TempDir::new("plists");
    fs::write(dir.0.join("root.plist"), root_plist(system_disk)).unwrap();
    fs::write(
        dir.0.join("disk4.plist"),
        disk_plist("disk4", false, "USB", stick_name),
    )
    .unwrap();
    fs::write(
        dir.0.join("disk2.plist"),
        disk_plist("disk2", true, "PCI-Express", "Example Storage Media"),
    )
    .unwrap();
    dir
}

/// Run the helper with the plists of `dir`, the configuration text `conf` (none: a path
/// that does not exist) and `SUDO_UID` (none: unset).
fn run(dir: &Path, args: &[&str], conf: Option<&str>, sudo_uid: Option<&str>) -> Output {
    let conf_path = dir.join("grant.conf");
    match conf {
        Some(text) => fs::write(&conf_path, text).unwrap(),
        None => {
            let _ = fs::remove_file(&conf_path);
        }
    }
    let mut cmd = Command::new(HELPER);
    cmd.args(args)
        .env("SDETCH_GRANT_TEST_PLIST_DIR", dir)
        .env("SDETCH_GRANT_TEST_CONF", &conf_path)
        .env_remove("SUDO_UID");
    if let Some(uid) = sudo_uid {
        cmd.env("SUDO_UID", uid);
    }
    cmd.output().unwrap()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn granted(o: &Output) {
    assert_eq!(o.status.code(), Some(0), "{}", stderr(o));
    assert!(
        stderr(o).contains("would hand /dev/rdisk4 to uid 501"),
        "{}",
        stderr(o)
    );
}

fn refused(o: &Output) {
    assert_eq!(o.status.code(), Some(1), "{}", stderr(o));
    assert!(stderr(o).starts_with("sdetch-grant: "), "{}", stderr(o));
}

#[test]
fn usb_stick_without_configuration_is_granted() {
    let dir = plists("disk3", "Example Reader Media");
    granted(&run(&dir.0, &["disk4"], None, Some("501")));
}

#[test]
fn internal_disk_is_refused() {
    let dir = plists("disk3", "Example Reader Media");
    refused(&run(&dir.0, &["disk2"], None, Some("501")));
}

#[test]
fn usb_stick_in_the_system_list_is_refused() {
    let dir = plists("disk4", "Example Reader Media");
    refused(&run(&dir.0, &["disk4"], None, Some("501")));
}

#[test]
fn usb_stick_above_max_size_is_refused() {
    let dir = plists("disk3", "Example Reader Media");
    refused(&run(
        &dir.0,
        &["disk4"],
        Some("max_size=1000\n"),
        Some("501"),
    ));
}

#[test]
fn name_prefix() {
    let dir = plists("disk3", "Example Reader Media");
    refused(&run(
        &dir.0,
        &["disk4"],
        Some("name_prefix=RPi-MSD\n"),
        Some("501"),
    ));
    let dir = plists("disk3", "RPi-MSD- 0001");
    granted(&run(
        &dir.0,
        &["disk4"],
        Some("# limits\nname_prefix=RPi-MSD\n"),
        Some("501"),
    ));
}

#[test]
fn bad_configuration_is_refused() {
    let dir = plists("disk3", "Example Reader Media");
    refused(&run(&dir.0, &["disk4"], Some("unknown=1\n"), Some("501")));
    refused(&run(
        &dir.0,
        &["disk4"],
        Some("max_size=5\nmax_size=6\n"),
        Some("501"),
    ));
    refused(&run(
        &dir.0,
        &["disk4"],
        Some("max_size = 5\n"),
        Some("501"),
    ));
}

#[test]
fn bad_arguments_are_refused() {
    let dir = plists("disk3", "Example Reader Media");
    for args in [
        &["disk4s1"][..],
        &["../disk4"],
        &[""],
        &["disk4", "disk4"],
        &[],
    ] {
        refused(&run(&dir.0, args, None, Some("501")));
    }
}

#[test]
fn bad_sudo_uid_is_refused() {
    let dir = plists("disk3", "Example Reader Media");
    for uid in [None, Some("0"), Some("abc"), Some("12345678901"), Some("")] {
        refused(&run(&dir.0, &["disk4"], None, uid));
    }
}

#[test]
fn without_test_variables_a_normal_user_is_refused() {
    let out = Command::new(HELPER)
        .arg("disk4")
        .env_remove("SDETCH_GRANT_TEST_PLIST_DIR")
        .env_remove("SDETCH_GRANT_TEST_CONF")
        .env("SUDO_UID", "501")
        .output()
        .unwrap();
    refused(&out);
    assert!(
        stderr(&out).contains("must run as root"),
        "{}",
        stderr(&out)
    );
}
