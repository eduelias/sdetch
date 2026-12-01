mod common;

use common::{CMDLINE, TempDir, fat_image, fat_image_with, plain_image};
use sdetch::Error;
use sdetch::bootfs::{BootFs, Op};
use sdetch::engine::{Job, prepare, run};
use sdetch::image::Image;
use sdetch::preset::{Preset, cloud_init, detect};
use sdetch::profile::Profile;
use sdetch_core::bootpath::BootPath;
use serde_json::{Value, json};
use sha_crypt::{PasswordVerifier, ShaCrypt};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read};
use std::sync::atomic::AtomicBool;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/profile");

fn fixture(name: &str) -> Profile {
    Profile::parse(&fs::read_to_string(format!("{FIXTURES}/{name}.toml")).unwrap()).unwrap()
}

fn bp(s: &str) -> BootPath {
    BootPath::parse(s).unwrap()
}

fn put(path: &str, data: &[u8]) -> Op {
    Op::Put {
        path: bp(path),
        data: data.to_vec(),
    }
}

/// The data of the `Put` of `name` in `ops`.
fn file(ops: &[Op], name: &str) -> Option<String> {
    ops.iter().find_map(|o| match o {
        Op::Put { path, data } if path.as_str() == name => {
            Some(String::from_utf8(data.clone()).unwrap())
        }
        _ => None,
    })
}

fn user_data(ops: &[Op]) -> Value {
    let text = file(ops, "user-data").unwrap();
    let rest = text
        .strip_prefix("#cloud-config\n")
        .expect("the #cloud-config line");
    serde_json::from_str(rest).unwrap()
}

fn read_in_partition(bytes: Vec<u8>, name: &str) -> String {
    let fs = fatfs::FileSystem::new(Cursor::new(bytes), fatfs::FsOptions::new()).unwrap();
    let mut s = String::new();
    fs.root_dir()
        .open_file(name)
        .unwrap()
        .read_to_string(&mut s)
        .unwrap();
    s
}

#[test]
fn put_roundtrip() {
    let fx = fat_image();
    let dir = TempDir::new("put");
    let mut boot = BootFs::open(&Image::open(&fx.path).unwrap()).unwrap();
    boot.apply(&[put("hello.txt", b"hi there\n"), put("a/b/c.txt", b"nested")])
        .unwrap();
    let overlay = boot.into_overlay();
    let job = Job {
        image: Image::open(&fx.path).unwrap(),
        overlays: vec![overlay],
        logical_size: None,
        full: false,
        verify: true,
        tail_wipe: false,
    };
    let target = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(dir.path().join("t.bin"))
        .unwrap();
    target.set_len(fx.bytes.len() as u64).unwrap();
    let prep = prepare(&job, fx.bytes.len() as u64).unwrap();
    run(&job, &prep, &target, &|_| {}, &AtomicBool::new(false)).unwrap();
    let disk = fs::read(dir.path().join("t.bin")).unwrap();
    let (off, len) = fx.parts[0];
    let part = disk[off as usize..(off + len) as usize].to_vec();
    assert_eq!(read_in_partition(part.clone(), "hello.txt"), "hi there\n");
    assert_eq!(read_in_partition(part, "a/b/c.txt"), "nested");
}

#[test]
fn append_once() {
    let fx = fat_image();
    let mut boot = BootFs::open(&Image::open(&fx.path).unwrap()).unwrap();
    let ops = cloud_init::ops(&fixture("minimal"), "sdetch-1", true).unwrap();
    boot.apply(&ops).unwrap();
    boot.apply(&ops).unwrap();
    let cmdline = String::from_utf8(boot.read(&bp("cmdline.txt")).unwrap().unwrap()).unwrap();
    assert_eq!(cmdline.matches("ds=nocloud").count(), 1, "{cmdline}");
    assert!(cmdline.starts_with(CMDLINE.trim_end()));
    assert!(cmdline.ends_with("ds=nocloud;i=sdetch-1\n"), "{cmdline}");
}

#[test]
fn append_keeps_a_carriage_return() {
    let fx = fat_image();
    let mut boot = BootFs::open(&Image::open(&fx.path).unwrap()).unwrap();
    boot.apply(&[put("c.txt", b"one two\r\nsecond\r\n")])
        .unwrap();
    boot.apply(&[Op::AppendToFirstLine {
        path: bp("c.txt"),
        text: " three".into(),
        unless: "three".into(),
    }])
    .unwrap();
    assert_eq!(
        boot.read(&bp("c.txt")).unwrap().unwrap(),
        b"one two three\r\nsecond\r\n"
    );
    let missing = boot.apply(&[Op::AppendToFirstLine {
        path: bp("nope.txt"),
        text: "x".into(),
        unless: "y".into(),
    }]);
    assert!(matches!(missing, Err(Error::Fat(_))));
}

#[test]
fn image_untouched() {
    let fx = fat_image();
    let before = fs::read(&fx.path).unwrap();
    let mut boot = BootFs::open(&Image::open(&fx.path).unwrap()).unwrap();
    boot.apply(&[put("x.txt", b"x")]).unwrap();
    drop(boot.into_overlay());
    assert_eq!(fs::read(&fx.path).unwrap(), before);
}

#[test]
fn no_boot_partition() {
    let fx = plain_image();
    let r = BootFs::open(&Image::open(&fx.path).unwrap());
    assert!(matches!(r, Err(Error::NoBootPartition)));
}

#[test]
fn detect_cloud_init() {
    let with = fat_image();
    let mut boot = BootFs::open(&Image::open(&with.path).unwrap()).unwrap();
    assert_eq!(detect(&mut boot).unwrap(), Some(Preset::CloudInit));
    let without = fat_image_with(false);
    let mut boot = BootFs::open(&Image::open(&without.path).unwrap()).unwrap();
    assert_eq!(detect(&mut boot).unwrap(), None);
}

#[test]
fn user_data_full() {
    let ops = cloud_init::ops(&fixture("full"), "sdetch-1", true).unwrap();
    let key =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExampleXX me@laptop";
    let proxy = "http://proxy.lan:3128";
    let content = format!(
        "export http_proxy='{proxy}'\nexport HTTP_PROXY='{proxy}'\nexport https_proxy='{proxy}'\n\
         export HTTPS_PROXY='{proxy}'\nexport no_proxy='localhost,127.0.0.1'\nexport NO_PROXY='localhost,127.0.0.1'\n"
    );
    assert_eq!(
        user_data(&ops),
        json!({
            "hostname": "lab-pi",
            "manage_etc_hosts": true,
            "timezone": "Europe/Amsterdam",
            "user": {
                "name": "alex",
                "shell": "/bin/bash",
                "lock_passwd": false,
                "passwd": "$6$exampleSalt$exampleHashValueNotReal",
                "ssh_authorized_keys": [key],
                "sudo": "ALL=(ALL) NOPASSWD:ALL",
                "groups": "sudo,video",
            },
            "ssh_pwauth": false,
            "runcmd": [["sh", "-c", "systemctl enable --now ssh || systemctl enable --now sshd"]],
            "write_files": [{
                "path": "/etc/profile.d/90-sdetch-proxy.sh",
                "permissions": "0644",
                "content": content,
            }],
            "apt": {"http_proxy": proxy, "https_proxy": proxy},
        })
    );
    assert_eq!(file(&ops, "meta-data").unwrap(), "instance-id: sdetch-1\n");
    assert!(matches!(ops.last(), Some(Op::AppendToFirstLine { .. })));
}

#[test]
fn user_data_minimal() {
    let ops = cloud_init::ops(&fixture("minimal"), "sdetch-1", false).unwrap();
    assert_eq!(
        user_data(&ops),
        json!({"hostname": "lab-pi", "manage_etc_hosts": true})
    );
    assert!(file(&ops, "network-config").is_none());
    assert_eq!(ops.len(), 2);
}

fn network(toml: &str) -> Value {
    let ops = cloud_init::ops(&Profile::parse(toml).unwrap(), "sdetch-1", false).unwrap();
    serde_json::from_str(&file(&ops, "network-config").unwrap()).unwrap()
}

#[test]
fn network_config() {
    assert_eq!(
        network(
            "[wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\nhidden = true\ncountry = \"NL\"\n"
        ),
        json!({"network": {"version": 2, "wifis": {"wlan0": {
            "dhcp4": true, "optional": true, "regulatory-domain": "NL",
            "access-points": {"home": {"password": "example-passphrase", "hidden": true}}}}}})
    );
    assert_eq!(
        network("[wifi]\nssid = \"cafe\"\ninterface = \"wlan1\"\n"),
        json!({"network": {"version": 2, "wifis": {"wlan1": {
            "dhcp4": true, "optional": true,
            "access-points": {"cafe": {"auth": {"key-management": "none"}}}}}}})
    );
}

#[test]
fn password_is_hashed() {
    let secret = "swordfish-example";
    let p = Profile::parse(&format!("[user]\nname = \"pi\"\npassword = \"{secret}\"\n")).unwrap();
    let ops = cloud_init::ops(&p, "sdetch-1", false).unwrap();
    let text = file(&ops, "user-data").unwrap();
    assert!(!text.contains(secret));
    let data = user_data(&ops);
    let passwd = data["user"]["passwd"].as_str().unwrap();
    assert!(passwd.starts_with("$6$"));
    assert_eq!(data["user"]["lock_passwd"], json!(false));
    ShaCrypt::default()
        .verify_password(secret.as_bytes(), passwd)
        .unwrap();
    // The two forms of the same password hash differently (random salt) but both verify.
    assert_ne!(p.password_hash().unwrap().unwrap(), passwd);
}

#[test]
fn validation() {
    let rejected = [
        "hostname = \"-bad\"",
        "hostname = \"Upper\"",
        "timezone = \"Europe/Ams terdam\"",
        "[user]\nname = \"Root\"",
        "[user]\nname = \"pi\"\npassword = \"a\"\npassword_hash = \"$6$b\"",
        "[user]\nname = \"pi\"\npassword_hash = \"not-a-hash\"",
        "[user]\nname = \"pi\"\ngroups = [\"Bad\"]",
        "[ssh]\nauthorized_keys = [\"rsa AAAA\"]",
        "[ssh]\nauthorized_keys = [\"ssh-ed25519 A\\nB\"]",
        "[wifi]\nssid = \"\"",
        "[wifi]\nssid = \"x\"\npsk = \"short\"",
        "[wifi]\nssid = \"x\"\ncountry = \"nl\"",
        "[wifi]\nssid = \"x\"\ninterface = \"wlan 0\"",
        "[proxy]\nhttp = \"ftp://proxy\"",
        "[proxy]\nno_proxy = \"a b\"",
        "[proxy]\nhttps = \"http://p/$HOME\"",
        "unknown_key = 1",
        "[wifi]\npsk = \"x\"",
    ];
    for toml in rejected {
        let r = Profile::parse(toml);
        assert!(matches!(r, Err(Error::Profile(_))), "accepted: {toml}");
    }
    // A bad value is never echoed in the message.
    let e =
        Profile::parse("[wifi]\nssid = \"x\"\npsk = \"hunter2hunter2-secret\"\ncountry = \"nl\"")
            .unwrap_err();
    assert!(!e.to_string().contains("hunter2"), "{e}");
    let e = Profile::parse("[user]\nname = 12345").unwrap_err();
    assert!(!e.to_string().contains("12345"), "{e}");
    // 64 hex digits are a valid psk.
    Profile::parse(&format!(
        "[wifi]\nssid = \"x\"\npsk = \"{}\"",
        "ab".repeat(32)
    ))
    .unwrap();
}

#[test]
fn debug_redacts() {
    let p = Profile::parse(
        "[user]\nname = \"pi\"\npassword = \"swordfish-example\"\n[wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\n",
    )
    .unwrap();
    let text = format!("{p:?}");
    assert!(
        !text.contains("swordfish-example") && !text.contains("example-passphrase"),
        "{text}"
    );
    assert!(text.contains("***"));
    let h =
        Profile::parse("[user]\nname = \"pi\"\npassword_hash = \"$6$abc$secretsecret\"\n").unwrap();
    assert!(!format!("{h:?}").contains("secretsecret"));
}

#[test]
fn yaml_reads_it() {
    let ok = std::process::Command::new("python3")
        .args(["-I", "-c", "import yaml"])
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        println!("skipped: python3 with PyYAML not found");
        return;
    }
    let dir = TempDir::new("yaml");
    let ops = cloud_init::ops(&fixture("full"), "sdetch-1", false).unwrap();
    for name in ["user-data", "network-config"] {
        let text = file(&ops, name).unwrap();
        let path = dir.path().join(name);
        fs::write(&path, &text).unwrap();
        let out = std::process::Command::new("python3")
            .args([
                "-I",
                "-c",
                "import sys, json, yaml; print(json.dumps(yaml.safe_load(open(sys.argv[1]))))",
                path.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let yaml: Value = serde_json::from_slice(&out.stdout).unwrap();
        let json: Value =
            serde_json::from_str(text.strip_prefix("#cloud-config\n").unwrap_or(&text)).unwrap();
        assert_eq!(yaml, json, "{name}");
    }
}
