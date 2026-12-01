//! The rootfs preset on fixture images: a partition copy edited with debugfs, flashed to a
//! target file, and read back with debugfs. Nothing is mounted and no device is opened.

mod common;

use common::tools::require_e2fsprogs;
use common::{
    Fixture, TempDir, ostree_root_script, plain_root_script, root_image_from, rootfs_image,
};
use sdetch::Error;
use sdetch::engine::{Job, prepare, run};
use sdetch::image::Image;
use sdetch::partfile::PartFile;
use sdetch::preset::rootfs::{Applied, apply, root_partition, run_script};
use sdetch::profile::Profile;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExampleXX test@example";

fn profile() -> Profile {
    Profile::parse(&format!(
        "hostname = \"lab-pi\"\n\
         [user]\nname = \"tester\"\n\
         [ssh]\nauthorized_keys = [\"{KEY}\"]\n\
         [wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\ncountry = \"NL\"\n\
         [proxy]\nhttp = \"http://proxy.lan:3128\"\n"
    ))
    .unwrap()
}

/// Apply `p` to the root partition of `fx`, flash the image with that overlay to a target
/// file, and return partition 2 of the target as a file, with what `apply` reported.
fn flash_with(fx: &Fixture, p: &Profile, dir: &TempDir) -> (PathBuf, Applied) {
    let image = Image::open(&fx.path).unwrap();
    let root = root_partition(&image, None).unwrap();
    assert_eq!(root.index, 2);
    let part = PartFile::extract(&image, &root).unwrap();
    let applied = apply(p, &part).unwrap();
    let overlay = part.into_overlay().unwrap();
    let job = Job {
        image,
        overlays: vec![overlay],
        logical_size: None,
        full: false,
        verify: true,
        tail_wipe: false,
    };
    let size = fx.bytes.len() as u64;
    let target_path = dir.0.join("target.bin");
    let target = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&target_path)
        .unwrap();
    target.set_len(size).unwrap();
    let prep = prepare(&job, size).unwrap();
    run(&job, &prep, &target, &|_| {}, &AtomicBool::new(false)).unwrap();
    let disk = fs::read(&target_path).unwrap();
    let (off, len) = fx.parts[1];
    let part2 = dir.0.join("part2.ext4");
    fs::write(&part2, &disk[off as usize..(off + len) as usize]).unwrap();
    (part2, applied)
}

fn debugfs(file: &Path, command: &str) -> String {
    let [debugfs] = require_e2fsprogs(["debugfs"]).unwrap();
    let out = Command::new(debugfs)
        .args(["-R", command])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The token after `key` in `stat` output, e.g. `Mode:` gives `0600`.
fn stat_field(file: &Path, path: &str, key: &str) -> String {
    let out = debugfs(file, &format!("stat {path}"));
    let mut words = out.split_whitespace();
    words
        .find(|w| *w == key)
        .unwrap_or_else(|| panic!("no {key} in stat {path}"));
    words.next().unwrap().to_owned()
}

fn keyfile() -> String {
    "[connection]\nid=home\ntype=wifi\nautoconnect=true\n\n[wifi]\nmode=infrastructure\nssid=home\n\n\
     [wifi-security]\nkey-mgmt=wpa-psk\npsk=example-passphrase\n\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n"
        .to_string()
}

const PROXY: &str =
    "export http_proxy='http://proxy.lan:3128'\nexport HTTP_PROXY='http://proxy.lan:3128'\n";

#[test]
fn plain_all() {
    let Some(fx) = rootfs_image() else { return };
    let dir = TempDir::new("plain-all");
    let (part, applied) = flash_with(&fx, &profile(), &dir);
    assert_eq!(debugfs(&part, "cat /etc/hostname"), "lab-pi\n");
    assert_eq!(
        debugfs(&part, "cat /home/tester/.ssh/authorized_keys"),
        format!("{KEY}\n")
    );
    assert_eq!(
        debugfs(
            &part,
            "cat /etc/NetworkManager/system-connections/sdetch-wifi.nmconnection"
        ),
        keyfile()
    );
    assert_eq!(
        debugfs(&part, "cat /etc/profile.d/90-sdetch-proxy.sh"),
        PROXY
    );
    let keys = "/home/tester/.ssh/authorized_keys";
    assert_eq!(stat_field(&part, keys, "Mode:"), "0600");
    assert_eq!(stat_field(&part, keys, "User:"), "1000");
    assert_eq!(stat_field(&part, keys, "Group:"), "1000");
    assert_eq!(stat_field(&part, "/home/tester/.ssh", "Mode:"), "0700");
    assert_eq!(stat_field(&part, "/home/tester/.ssh", "User:"), "1000");
    assert_eq!(
        stat_field(
            &part,
            "/etc/NetworkManager/system-connections/sdetch-wifi.nmconnection",
            "Mode:"
        ),
        "0600"
    );
    let [e2fsck] = require_e2fsprogs(["e2fsck"]).unwrap();
    let check = Command::new(e2fsck).arg("-fn").arg(&part).output().unwrap();
    assert!(check.status.success(), "{check:?}");
    assert_eq!(applied.files.len(), 4, "{:?}", applied.files);
    // No SELinux here; the country is not written.
    assert_eq!(applied.warnings.len(), 1, "{:?}", applied.warnings);
    assert!(applied.warnings[0].contains("wifi.country"));
}

#[test]
fn ostree_paths() {
    let Some(fx) = root_image_from(&ostree_root_script()) else {
        return;
    };
    let dir = TempDir::new("ostree");
    let (part, applied) = flash_with(&fx, &profile(), &dir);
    let d = "/ostree/deploy/os/deploy/abc.0";
    let home = "/ostree/deploy/os/var/home/tester";
    let files = [
        (
            format!("{d}/etc/hostname"),
            "system_u:object_r:hostname_etc_t:s0",
        ),
        (
            format!("{home}/.ssh"),
            "unconfined_u:object_r:ssh_home_t:s0",
        ),
        (
            format!("{home}/.ssh/authorized_keys"),
            "unconfined_u:object_r:ssh_home_t:s0",
        ),
        (
            format!("{d}/etc/NetworkManager/system-connections/sdetch-wifi.nmconnection"),
            "system_u:object_r:NetworkManager_etc_rw_t:s0",
        ),
        (
            format!("{d}/etc/profile.d/90-sdetch-proxy.sh"),
            "system_u:object_r:bin_t:s0",
        ),
    ];
    for (path, label) in &files {
        let got = debugfs(&part, &format!("ea_get -V {path} security.selinux"));
        assert_eq!(got.trim_end_matches('\n'), *label, "{path}");
    }
    assert_eq!(debugfs(&part, &format!("cat {d}/etc/hostname")), "lab-pi\n");
    assert_eq!(
        debugfs(&part, &format!("cat {home}/.ssh/authorized_keys")),
        format!("{KEY}\n")
    );
    // Nothing went to the physical root.
    assert_eq!(debugfs(&part, "stat /etc/hostname"), "");
    assert!(
        applied
            .warnings
            .iter()
            .any(|w| w.contains("SELinux labels")),
        "{:?}",
        applied.warnings
    );
}

#[test]
fn image_untouched() {
    let Some(fx) = rootfs_image() else { return };
    let before = fs::read(&fx.path).unwrap();
    let dir = TempDir::new("untouched");
    flash_with(&fx, &profile(), &dir);
    assert_eq!(fs::read(&fx.path).unwrap(), before);
    let image_dir = fx.path.parent().unwrap();
    let left: Vec<_> = fs::read_dir(image_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".sdetch-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// `apply` on partition 2 of `fx`; the partition copy is dropped (and removed) after.
fn apply_to(fx: &Fixture, p: &Profile) -> sdetch::Result<Applied> {
    let image = Image::open(&fx.path).unwrap();
    let root = root_partition(&image, Some(2)).unwrap();
    let part = PartFile::extract(&image, &root).unwrap();
    apply(p, &part)
}

fn preset_error(r: sdetch::Result<Applied>) -> String {
    match r {
        Err(Error::Preset(msg)) => msg,
        other => panic!("expected a Preset error, got {other:?}"),
    }
}

#[test]
fn unknown_user() {
    let Some(fx) = rootfs_image() else { return };
    let p = Profile::parse(&format!(
        "[user]\nname = \"nobody2\"\n[ssh]\nauthorized_keys = [\"{KEY}\"]\n"
    ))
    .unwrap();
    let msg = preset_error(apply_to(&fx, &p));
    assert!(msg.contains("user.name"), "{msg}");
}

#[test]
fn unsupported_keys() {
    let Some(fx) = rootfs_image() else { return };
    let p =
        Profile::parse("[user]\nname = \"tester\"\npassword = \"swordfish-example\"\n").unwrap();
    let msg = preset_error(apply_to(&fx, &p));
    assert!(msg.contains("user.password"), "{msg}");
    assert!(!msg.contains("swordfish-example"));
}

#[test]
fn no_networkmanager() {
    let script: Vec<String> = plain_root_script()
        .into_iter()
        .filter(|l| !l.contains("system-connections"))
        .collect();
    let Some(fx) = root_image_from(&script) else {
        return;
    };
    let p = Profile::parse("[wifi]\nssid = \"home\"\n").unwrap();
    let msg = preset_error(apply_to(&fx, &p));
    assert!(msg.contains("system-connections"), "{msg}");
}

#[test]
fn two_deployments() {
    let mut script = ostree_root_script();
    script.push("mkdir /ostree/deploy/os/deploy/def.0".into());
    let Some(fx) = root_image_from(&script) else {
        return;
    };
    let msg = preset_error(apply_to(&fx, &profile()));
    assert!(msg.contains("deployment"), "{msg}");
}

#[test]
fn failed_command_is_caught() {
    let Some(fx) = rootfs_image() else { return };
    let image = Image::open(&fx.path).unwrap();
    let root = root_partition(&image, None).unwrap();
    let part = PartFile::extract(&image, &root).unwrap();
    let dir = TempDir::new("failed");
    let local = dir.0.join("x.txt");
    fs::write(&local, "x").unwrap();
    let r = run_script(
        part.path(),
        &[format!("write \"{}\" /missing/dir/x", local.display())],
    );
    assert!(
        matches!(
            r,
            Err(Error::Tool {
                tool: "debugfs",
                ..
            })
        ),
        "{r:?}"
    );
}
