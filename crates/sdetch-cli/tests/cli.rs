#[path = "../../sdetch/tests/common/mod.rs"]
mod common;

use common::tools::require_e2fsprogs;
use common::{TempDir, fat_image, plain_image, rootfs_image};
use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn sdetch(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sdetch"))
        .args(args)
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn info_shows_both_partition_sizes() {
    let fx = plain_image();
    let out = sdetch(&["info", fx.path.to_str().unwrap()]);
    assert!(out.status.success(), "{out:?}");
    let stdout = text(&out.stdout);
    assert!(stdout.contains("size 1048576 bytes"), "{stdout}");
    assert!(stdout.contains("size 3145728 bytes"), "{stdout}");
}

#[test]
fn flash_into_a_file() {
    let fx = plain_image();
    let dir = TempDir::new("cli-flash");
    let target = dir.path().join("target.bin");
    let size = fx.bytes.len() as u64 + (1 << 20);
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size.to_string(),
        "--yes",
    ]);
    assert!(out.status.success(), "{out:?}");
    let disk = std::fs::read(&target).unwrap();
    assert_eq!(disk.len() as u64, size);
    assert_eq!(&disk[..fx.bytes.len()], &fx.bytes[..]);
}

#[test]
fn flash_refuses_a_device() {
    let fx = plain_image();
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        "/dev/null",
        "--yes",
    ]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn flash_to_a_disk_needs_a_disk_with_yes() {
    let fx = plain_image();
    let out = sdetch(&["flash", fx.path.to_str().unwrap(), "--yes"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(text(&out.stderr).contains("--yes needs --disk"));
}

#[test]
fn short_y_skips_the_prompt_like_yes() {
    let fx = plain_image();
    let dir = TempDir::new("cli-flash-y");
    let target = dir.path().join("target.bin");
    let size = fx.bytes.len() as u64 + (1 << 20);
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size.to_string(),
        "-y",
    ]);
    assert!(out.status.success(), "{out:?}");
    let disk = std::fs::read(&target).unwrap();
    assert_eq!(&disk[..fx.bytes.len()], &fx.bytes[..]);
}

#[test]
fn short_y_does_not_pick_a_disk() {
    let fx = plain_image();
    let out = sdetch(&["flash", fx.path.to_str().unwrap(), "-y"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(text(&out.stderr).contains("--yes needs --disk"));
}

fn flash_plain_with(flag: Option<&str>) -> String {
    let fx = plain_image();
    let dir = TempDir::new("cli-skip-verify");
    let target = dir.path().join("target.bin");
    let size = (fx.bytes.len() as u64 + (1 << 20)).to_string();
    let mut args = vec![
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size,
        "-y",
    ];
    args.extend(flag);
    let out = sdetch(&args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        &std::fs::read(&target).unwrap()[..fx.bytes.len()],
        &fx.bytes[..]
    );
    text(&out.stdout)
}

#[test]
fn skip_verify_says_not_verified() {
    for flag in ["--skip-verify", "--no-verify"] {
        let stdout = flash_plain_with(Some(flag));
        assert!(
            stdout.contains("not verified (--skip-verify)"),
            "{flag}: {stdout}"
        );
        assert!(stdout.contains("verify: skipped"), "{flag}: {stdout}");
    }
}

#[test]
fn without_the_flag_it_says_verified() {
    let stdout = flash_plain_with(None);
    assert!(stdout.contains("verified"), "{stdout}");
    assert!(!stdout.contains("not verified"), "{stdout}");
}

fn flash_args<'a>(image: &'a str, target: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut v = vec![
        "flash",
        image,
        "--target-file",
        target,
        "--target-size",
        "20971520",
        "--yes",
    ];
    v.extend_from_slice(extra);
    v
}

#[test]
fn put_a_file_on_the_boot_partition() {
    let fx = fat_image();
    let dir = TempDir::new("cli-put");
    let local = dir.path().join("a.txt");
    std::fs::write(&local, b"from the cli\n").unwrap();
    let target = dir.path().join("target.bin");
    let put = format!("{}=x/a.txt", local.display());
    let out = sdetch(&flash_args(
        fx.path.to_str().unwrap(),
        target.to_str().unwrap(),
        &["--put", &put],
    ));
    assert!(out.status.success(), "{out:?}");
    let stdout = text(&out.stdout);
    assert!(stdout.contains("x/a.txt (13 bytes)"), "{stdout}");
    assert!(!stdout.contains("from the cli"));
    let disk = std::fs::read(&target).unwrap();
    let (off, len) = fx.parts[0];
    let part = disk[off as usize..(off + len) as usize].to_vec();
    let fs = fatfs::FileSystem::new(std::io::Cursor::new(part), fatfs::FsOptions::new()).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut fs.root_dir().open_file("x/a.txt").unwrap(), &mut s)
        .unwrap();
    assert_eq!(s, "from the cli\n");
}

#[test]
fn put_outside_the_boot_partition_is_refused() {
    let fx = fat_image();
    let dir = TempDir::new("cli-put-bad");
    let local = dir.path().join("a.txt");
    std::fs::write(&local, b"x").unwrap();
    let target = dir.path().join("target.bin");
    let put = format!("{}=../a.txt", local.display());
    let out = sdetch(&flash_args(
        fx.path.to_str().unwrap(),
        target.to_str().unwrap(),
        &["--put", &put],
    ));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!target.exists() || std::fs::read(&target).unwrap().iter().all(|b| *b == 0));
}

#[test]
fn preset_needs_a_profile() {
    let fx = fat_image();
    let dir = TempDir::new("cli-preset");
    let target = dir.path().join("target.bin");
    let out = sdetch(&flash_args(
        fx.path.to_str().unwrap(),
        target.to_str().unwrap(),
        &["--preset", "cloud-init"],
    ));
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn profile_writes_cloud_init_files() {
    let fx = fat_image();
    let dir = TempDir::new("cli-profile");
    let profile = dir.path().join("p.toml");
    std::fs::write(
        &profile,
        "hostname = \"lab-pi\"\n[wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\n",
    )
    .unwrap();
    let target = dir.path().join("target.bin");
    let out = sdetch(&flash_args(
        fx.path.to_str().unwrap(),
        target.to_str().unwrap(),
        &["--profile", profile.to_str().unwrap()],
    ));
    assert!(out.status.success(), "{out:?}");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("user-data") && stdout.contains("network-config"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("example-passphrase") && !text(&out.stderr).contains("example-passphrase")
    );
    let disk = std::fs::read(&target).unwrap();
    let (off, len) = fx.parts[0];
    let part = disk[off as usize..(off + len) as usize].to_vec();
    let fs = fatfs::FileSystem::new(std::io::Cursor::new(part), fatfs::FsOptions::new()).unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut fs.root_dir().open_file("cmdline.txt").unwrap(), &mut s)
        .unwrap();
    assert!(s.contains("ds=nocloud;i=sdetch-"), "{s}");
}

/// `/etc/hostname` of partition 2 (`len` bytes) of the target, read with debugfs.
fn hostname_in_target(target: &std::path::Path, part_off: u64, len: u64) -> String {
    let [debugfs] = require_e2fsprogs(["debugfs"]).unwrap();
    let disk = std::fs::read(target).unwrap();
    let dir = TempDir::new("cli-root");
    let part = dir.path().join("part.ext4");
    std::fs::write(&part, &disk[part_off as usize..(part_off + len) as usize]).unwrap();
    let out = Command::new(debugfs)
        .args(["-R", "cat /etc/hostname"])
        .arg(&part)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn hostname_profile(dir: &TempDir) -> std::path::PathBuf {
    let profile = dir.path().join("host.toml");
    std::fs::write(&profile, "hostname = \"cli-pi\"\n").unwrap();
    profile
}

#[test]
fn rootfs_preset_writes_the_hostname() {
    let Some(fx) = rootfs_image() else { return };
    let dir = TempDir::new("cli-rootfs");
    let profile = hostname_profile(&dir);
    let target = dir.path().join("target.bin");
    let size = (fx.bytes.len() as u64 + (1 << 20)).to_string();
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size,
        "--yes",
        "--preset",
        "rootfs",
        "--profile",
        profile.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let stdout = text(&out.stdout);
    assert!(
        stdout.contains("the rootfs preset is experimental"),
        "{stdout}"
    );
    assert!(stdout.contains("/etc/hostname"), "{stdout}");
    let (off, len) = fx.parts[1];
    assert_eq!(hostname_in_target(&target, off, len), "cli-pi\n");
}

#[test]
fn grow_with_the_rootfs_preset() {
    let Some(fx) = rootfs_image() else { return };
    let dir = TempDir::new("cli-grow");
    let profile = hostname_profile(&dir);
    let target = dir.path().join("target.bin");
    let size = fx.bytes.len() as u64 + (64 << 20);
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size.to_string(),
        "--yes",
        "--preset",
        "rootfs",
        "--profile",
        profile.to_str().unwrap(),
        "--grow",
    ]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        text(&out.stdout).contains("last partition grown from"),
        "{}",
        text(&out.stdout)
    );
    let disk = std::fs::read(&target).unwrap();
    let sectors = u32::from_le_bytes(disk[446 + 16 + 12..446 + 16 + 16].try_into().unwrap()) as u64;
    let (off, len) = fx.parts[1];
    assert!(sectors * 512 > len + (60 << 20), "{sectors}");
    assert_eq!(hostname_in_target(&target, off, sectors * 512), "cli-pi\n");
}

#[test]
fn root_part_needs_the_rootfs_preset() {
    let fx = plain_image();
    let dir = TempDir::new("cli-root-part");
    let target = dir.path().join("target.bin");
    let size = (fx.bytes.len() as u64 + (1 << 20)).to_string();
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--target-file",
        target.to_str().unwrap(),
        "--target-size",
        &size,
        "--yes",
        "--root-part",
        "2",
    ]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[cfg(feature = "rpiboot")]
#[test]
fn rpiboot_with_a_target_file_is_refused() {
    let fx = plain_image();
    let dir = TempDir::new("cli-rpiboot");
    let target = dir.path().join("x");
    let out = sdetch(&[
        "flash",
        fx.path.to_str().unwrap(),
        "--rpiboot",
        "--target-file",
        target.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!target.exists());
}

/// The write end of a pipe whose read end is already closed.
// `std::io::pipe` needs Rust 1.87; only the tests use it, the crate itself still builds on 1.85.
#[allow(clippy::incompatible_msrv)]
fn closed_pipe() -> Stdio {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    Stdio::from(writer)
}

#[test]
fn info_into_a_closed_pipe() {
    let fx = plain_image();
    let out = Command::new(env!("CARGO_BIN_EXE_sdetch"))
        .args(["info", fx.path.to_str().unwrap()])
        .stdout(closed_pipe())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(!text(&out.stderr).contains("panicked"), "{out:?}");
}

#[test]
fn flash_into_a_closed_pipe() {
    let fx = plain_image();
    let dir = TempDir::new("cli-closed-pipe");
    let target = dir.path().join("target.bin");
    let size = (fx.bytes.len() as u64 + (1 << 20)).to_string();
    let status = Command::new(env!("CARGO_BIN_EXE_sdetch"))
        .args([
            "flash",
            fx.path.to_str().unwrap(),
            "--target-file",
            target.to_str().unwrap(),
            "--target-size",
            &size,
            "-y",
        ])
        .stdout(closed_pipe())
        .stderr(closed_pipe())
        .status()
        .unwrap();
    assert!(status.success(), "{status:?}");
    assert_eq!(
        &std::fs::read(&target).unwrap()[..fx.bytes.len()],
        &fx.bytes[..]
    );
}

fn interrupt(pid: u32) {
    let ok = Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok, "kill -INT {pid}");
}

/// Wait for the child to exit, at most `limit`.
fn wait_for(child: &mut std::process::Child, limit: Duration) -> std::process::ExitStatus {
    let start = Instant::now();
    loop {
        if let Some(st) = child.try_wait().unwrap() {
            return st;
        }
        if start.elapsed() > limit {
            child.kill().ok();
            panic!("still running after {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ctrl_c_at_the_prompt() {
    let fx = plain_image();
    let dir = TempDir::new("cli-ctrl-c-prompt");
    let target = dir.path().join("target.bin");
    let size = (fx.bytes.len() as u64 + (1 << 20)).to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sdetch"))
        .args([
            "flash",
            fx.path.to_str().unwrap(),
            "--target-file",
            target.to_str().unwrap(),
            "--target-size",
            &size,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep standard input open and unwritten: the prompt waits on it.
    let _stdin = child.stdin.take();
    let mut stdout = child.stdout.take().unwrap();
    let mut seen = Vec::new();
    let mut buf = [0u8; 256];
    let start = Instant::now();
    while !String::from_utf8_lossy(&seen).contains("Write it?") {
        assert!(start.elapsed() < Duration::from_secs(30), "no prompt");
        let n = stdout.read(&mut buf).unwrap();
        assert!(n > 0, "standard output closed before the prompt");
        seen.extend_from_slice(&buf[..n]);
    }
    interrupt(child.id());
    let status = wait_for(&mut child, Duration::from_secs(5));
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(status.code(), Some(130), "{err}");
    assert!(err.contains("nothing was written"), "{err}");
    let disk = std::fs::read(&target).unwrap();
    assert!(disk[..512].iter().all(|b| *b == 0));
}

#[test]
fn ctrl_c_while_writing() {
    let dir = TempDir::new("cli-ctrl-c-write");
    // An MBR with no partitions and a 1 GiB hole: written in full, slowly enough to stop.
    let image = dir.path().join("big.img");
    let mut mbr = vec![0u8; 512];
    mbr[510] = 0x55;
    mbr[511] = 0xAA;
    std::fs::write(&image, &mbr).unwrap();
    let size: u64 = 1 << 30;
    std::fs::OpenOptions::new()
        .write(true)
        .open(&image)
        .unwrap()
        .set_len(size)
        .unwrap();
    let target = dir.path().join("target.bin");
    let target_size = (size + (1 << 20)).to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sdetch"))
        .args([
            "flash",
            image.to_str().unwrap(),
            "--target-file",
            target.to_str().unwrap(),
            "--target-size",
            &target_size,
            "-y",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    loop {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the write never started"
        );
        let started = std::fs::read(&target)
            .ok()
            .is_some_and(|d| d.get(510) == Some(&0x55));
        if started {
            break;
        }
        assert!(
            child.try_wait().unwrap().is_none(),
            "ended before the signal"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    interrupt(child.id());
    let status = wait_for(&mut child, Duration::from_secs(60));
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(status.code(), Some(130), "{err}");
    assert!(err.contains("partly written"), "{err}");
}
