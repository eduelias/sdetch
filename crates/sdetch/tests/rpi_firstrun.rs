mod common;

use common::{CMDLINE, TempDir, fat_image};
use proptest::prelude::*;
use sdetch::Error;
use sdetch::bootfs::{BootFs, Op};
use sdetch::image::Image;
use sdetch::preset::rpi_firstrun::{ops, sh_quote};
use sdetch::profile::Profile;
use std::fs;
use std::process::Command;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/profile");
const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExampleExampleExampleExampleExampleXX me@laptop";

/// `full.toml` without the groups this preset cannot set.
fn full() -> Profile {
    let mut p =
        Profile::parse(&fs::read_to_string(format!("{FIXTURES}/full.toml")).unwrap()).unwrap();
    p.user.as_mut().unwrap().groups.clear();
    p
}

fn script_of(ops: &[Op]) -> String {
    match &ops[0] {
        Op::Put { path, data } => {
            assert_eq!(path.as_str(), "firstrun.sh");
            String::from_utf8(data.clone()).unwrap()
        }
        _ => panic!("the first op is the script"),
    }
}

fn parse(toml: &str) -> Profile {
    Profile::parse(toml).unwrap()
}

fn preset_error(r: sdetch::Result<Vec<Op>>) -> String {
    match r {
        Err(Error::Preset(m)) => m,
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("accepted"),
    }
}

#[test]
fn script_full() {
    let ops = ops(&full(), true).unwrap();
    assert_eq!(ops.len(), 2);
    let c = "/usr/lib/raspberrypi-sys-mods/imager_custom";
    let proxy = "http://proxy.lan:3128";
    let expected = format!(
        "#!/bin/sh\nset +e\n\
         {c} set_hostname 'lab-pi'\n\
         /usr/lib/userconf-pi/userconf 'alex' '$6$exampleSalt$exampleHashValueNotReal'\n\
         {c} enable_ssh -k '{KEY}'\n\
         {c} set_wlan -h -p 'home' 'example-passphrase' 'NL'\n\
         {c} set_timezone 'Europe/Amsterdam'\n\
         cat >/etc/profile.d/90-sdetch-proxy.sh <<'SDETCH_EOF'\n\
         export http_proxy='{proxy}'\nexport HTTP_PROXY='{proxy}'\n\
         export https_proxy='{proxy}'\nexport HTTPS_PROXY='{proxy}'\n\
         export no_proxy='localhost,127.0.0.1'\nexport NO_PROXY='localhost,127.0.0.1'\n\
         SDETCH_EOF\n\
         chmod 644 /etc/profile.d/90-sdetch-proxy.sh\n\
         rm -f /boot/firstrun.sh\n\
         sed -i 's| systemd.run.*||g' /boot/cmdline.txt\n\
         exit 0\n"
    );
    assert_eq!(script_of(&ops), expected);
    match &ops[1] {
        Op::AppendToFirstLine { path, text, unless } => {
            assert_eq!(path.as_str(), "cmdline.txt");
            assert_eq!(
                text,
                " systemd.run=/boot/firstrun.sh systemd.run_success_action=reboot systemd.unit=kernel-command-line.target"
            );
            assert_eq!(unless, "systemd.run=");
        }
        _ => panic!("the second op edits cmdline.txt"),
    }
}

#[test]
fn script_minimal() {
    let ops = ops(&parse("hostname = \"lab-pi\"\n"), true).unwrap();
    assert_eq!(
        script_of(&ops),
        "#!/bin/sh\nset +e\n\
         /usr/lib/raspberrypi-sys-mods/imager_custom set_hostname 'lab-pi'\n\
         rm -f /boot/firstrun.sh\n\
         sed -i 's| systemd.run.*||g' /boot/cmdline.txt\n\
         exit 0\n"
    );
}

#[test]
fn wifi_flags() {
    let hex = "ab".repeat(32);
    let open = |toml: &str| script_of(&ops(&parse(toml), true).unwrap());
    let s = open(&format!(
        "[wifi]\nssid = \"home\"\npsk = \"{hex}\"\ncountry = \"NL\"\n"
    ));
    assert!(
        s.contains(&format!("set_wlan 'home' '{hex}' 'NL'\n")),
        "{s}"
    );
    let s = open("[wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\ncountry = \"NL\"\n");
    assert!(
        s.contains("set_wlan -p 'home' 'example-passphrase' 'NL'\n"),
        "{s}"
    );
}

#[test]
fn cmdline_once() {
    let fx = fat_image();
    let mut boot = BootFs::open(&Image::open(&fx.path).unwrap()).unwrap();
    let ops = ops(&parse("hostname = \"lab-pi\"\n"), true).unwrap();
    boot.apply(&ops).unwrap();
    boot.apply(&ops).unwrap();
    let cmdline = String::from_utf8(
        boot.read(&sdetch_core::bootpath::BootPath::parse("cmdline.txt").unwrap())
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(cmdline.matches("systemd.run=").count(), 1, "{cmdline}");
    assert!(cmdline.starts_with(CMDLINE.trim_end()));
    assert!(
        cmdline.ends_with("systemd.unit=kernel-command-line.target\n"),
        "{cmdline}"
    );
}

#[test]
fn preconditions() {
    let host = "hostname = \"lab-pi\"\n";
    // No cmdline.txt.
    assert!(preset_error(ops(&parse(host), false)).contains("cmdline.txt"));
    // [user] without a password.
    assert!(preset_error(ops(&parse("[user]\nname = \"pi\"\n"), true)).contains("password"));
    // [wifi] without psk, and without country.
    assert!(
        preset_error(ops(
            &parse("[wifi]\nssid = \"home\"\ncountry = \"NL\"\n"),
            true
        ))
        .contains("wifi.psk")
    );
    assert!(
        preset_error(ops(
            &parse("[wifi]\nssid = \"home\"\npsk = \"example-passphrase\"\n"),
            true
        ))
        .contains("wifi.country")
    );
    // Keys with password authentication.
    let keys = format!("authorized_keys = [\"{KEY}\"]\n");
    let user = "[user]\nname = \"pi\"\npassword = \"swordfish-example\"\n";
    assert!(
        preset_error(ops(
            &parse(&format!(
                "{user}[ssh]\nenable = true\npassword_authentication = true\n{keys}"
            )),
            true
        ))
        .contains("password_authentication")
    );
    // Keys without ssh.enable, and without a user.
    assert!(
        preset_error(ops(&parse(&format!("{user}[ssh]\n{keys}")), true)).contains("ssh.enable")
    );
    assert!(
        preset_error(ops(&parse(&format!("[ssh]\nenable = true\n{keys}")), true))
            .contains("keys need a user")
    );
    // Groups.
    assert!(
        preset_error(ops(
            &parse("[user]\nname = \"pi\"\npassword = \"x1234567\"\ngroups = [\"sudo\"]\n"),
            true
        ))
        .contains("user.groups")
    );
}

/// What `sh` prints for `printf %s <quoted>`.
fn through_sh(s: &str) -> Vec<u8> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("printf %s {}", sh_quote(s)))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

#[test]
fn sh_quote_fixed_cases() {
    for s in [
        "",
        "'",
        "''",
        "'\"'",
        "$HOME",
        "`id`",
        "$(id)",
        "\\",
        "\\'",
        "a b  c",
        "a\nb",
        "\n",
        "tab\there",
        "'; echo pwned; '",
        "\"; rm -rf /; \"",
        "${IFS}",
        "-n",
        "*",
        "~",
        "a'b'c",
        "\\\\'\\\\",
    ] {
        assert_eq!(through_sh(s), s.as_bytes(), "{s:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn sh_quote_roundtrip(chars in prop::collection::vec(
        prop_oneof![
            (0x20u8..0x7f).prop_map(char::from),
            Just('\''), Just('"'), Just('$'), Just('`'), Just('\\'), Just(' '), Just('\n'),
        ],
        0..24,
    )) {
        let s: String = chars.into_iter().collect();
        prop_assert_eq!(through_sh(&s), s.as_bytes());
    }
}

#[test]
fn script_parses() {
    let dir = TempDir::new("firstrun-parse");
    let path = dir.path().join("firstrun.sh");
    fs::write(&path, script_of(&ops(&full(), true).unwrap())).unwrap();
    let out = Command::new("sh").arg("-n").arg(&path).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    // A hostile value stays one quoted word.
    let nasty = parse(
        "hostname = \"lab-pi\"\n[wifi]\nssid = \"a'b c\"\npsk = \"pass'word 123\"\ncountry = \"NL\"\n",
    );
    fs::write(&path, script_of(&ops(&nasty, true).unwrap())).unwrap();
    let out = Command::new("sh").arg("-n").arg(&path).output().unwrap();
    assert!(out.status.success(), "{out:?}");
}
