//! `firstrun.sh` for Raspberry Pi OS images that predate cloud-init (Bullseye and Bookworm),
//! the way Raspberry Pi Imager does it: a script on the boot partition that systemd runs
//! once, calling the tools those images ship. It has none of Imager's fallbacks for images
//! without those tools.
//!
//! Profile values reach a root shell on the target, so every one goes through `sh_quote`.

use crate::bootfs::Op;
use crate::error::{Error, Result};
use crate::profile::Profile;
use sdetch_core::bootpath::BootPath;

const CUSTOM: &str = "/usr/lib/raspberrypi-sys-mods/imager_custom";
const CMDLINE_TEXT: &str = " systemd.run=/boot/firstrun.sh systemd.run_success_action=reboot systemd.unit=kernel-command-line.target";

/// The string in single quotes, each `'` inside written as `'\''`.
pub fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn no(msg: &str) -> Error {
    Error::Preset(msg.to_owned())
}

fn path(name: &str) -> Result<BootPath> {
    BootPath::parse(name).map_err(|e| Error::Preset(format!("{name}: {e:?}")))
}

fn check(p: &Profile, has_cmdline: bool) -> Result<()> {
    if !has_cmdline {
        return Err(no("no cmdline.txt on the boot partition"));
    }
    if let Some(u) = &p.user {
        if u.password.is_none() && u.password_hash.is_none() {
            return Err(no(
                "user: the rpi-firstrun preset needs password or password_hash",
            ));
        }
        if !u.groups.is_empty() {
            return Err(no("user.groups: the rpi-firstrun preset cannot set groups"));
        }
    }
    if let Some(w) = &p.wifi {
        if w.psk.is_none() {
            return Err(no("wifi.psk: the rpi-firstrun preset needs a psk"));
        }
        if w.country.is_none() {
            return Err(no("wifi.country: the rpi-firstrun preset needs a country"));
        }
    }
    let keys = p
        .ssh
        .as_ref()
        .is_some_and(|s| !s.authorized_keys.is_empty());
    if keys {
        let ssh = p.ssh.as_ref();
        if ssh.is_some_and(|s| s.password_authentication) {
            return Err(no(
                "ssh.password_authentication: keys and password login cannot be combined by this preset",
            ));
        }
        if !ssh.is_some_and(|s| s.enable) {
            return Err(no("ssh.enable: keys need ssh.enable = true"));
        }
        if p.user.is_none() {
            return Err(no("keys need a user"));
        }
    }
    Ok(())
}

/// The proxy script, as the cloud-init preset writes it; `None` when no value is set.
fn proxy_lines(p: &Profile) -> Option<String> {
    let px = p.proxy.as_ref()?;
    let mut content = String::new();
    for (name, v) in [
        ("http_proxy", &px.http),
        ("https_proxy", &px.https),
        ("no_proxy", &px.no_proxy),
    ] {
        if let Some(v) = v {
            for n in [name.to_owned(), name.to_uppercase()] {
                content += &format!("export {n}='{v}'\n");
            }
        }
    }
    (!content.is_empty()).then_some(content)
}

fn script(p: &Profile) -> Result<String> {
    let mut s = String::from("#!/bin/sh\nset +e\n");
    if let Some(h) = &p.hostname {
        s += &format!("{CUSTOM} set_hostname {}\n", sh_quote(h));
    }
    if let Some(u) = &p.user {
        let hash = p
            .password_hash()?
            .ok_or_else(|| no("user: the rpi-firstrun preset needs password or password_hash"))?;
        s += &format!(
            "/usr/lib/userconf-pi/userconf {} {}\n",
            sh_quote(&u.name),
            sh_quote(&hash)
        );
    }
    if let Some(ssh) = p.ssh.as_ref().filter(|s| s.enable) {
        s += &format!("{CUSTOM} enable_ssh");
        if !ssh.authorized_keys.is_empty() {
            s += " -k";
            for k in &ssh.authorized_keys {
                s += &format!(" {}", sh_quote(k));
            }
        }
        s += "\n";
    }
    if let Some(w) = &p.wifi {
        let psk = w.psk.as_deref().unwrap_or("");
        let country = w.country.as_deref().unwrap_or("");
        s += &format!("{CUSTOM} set_wlan");
        if w.hidden {
            s += " -h";
        }
        // A 64-digit hex psk is the already-derived key: Imager's `-p` says "plain text".
        if !(psk.len() == 64 && psk.bytes().all(|b| b.is_ascii_hexdigit())) {
            s += " -p";
        }
        s += &format!(
            " {} {} {}\n",
            sh_quote(&w.ssid),
            sh_quote(psk),
            sh_quote(country)
        );
    }
    if let Some(t) = &p.timezone {
        s += &format!("{CUSTOM} set_timezone {}\n", sh_quote(t));
    }
    if let Some(lines) = proxy_lines(p) {
        s += &format!(
            "cat >/etc/profile.d/90-sdetch-proxy.sh <<'SDETCH_EOF'\n{lines}SDETCH_EOF\n\
             chmod 644 /etc/profile.d/90-sdetch-proxy.sh\n"
        );
    }
    s += "rm -f /boot/firstrun.sh\nsed -i 's| systemd.run.*||g' /boot/cmdline.txt\nexit 0\n";
    Ok(s)
}

/// `firstrun.sh` and the `cmdline.txt` edit that makes systemd run it once.
pub fn ops(p: &Profile, has_cmdline: bool) -> Result<Vec<Op>> {
    check(p, has_cmdline)?;
    Ok(vec![
        Op::Put {
            path: path("firstrun.sh")?,
            data: script(p)?.into_bytes(),
        },
        Op::AppendToFirstLine {
            path: path("cmdline.txt")?,
            text: CMDLINE_TEXT.to_owned(),
            unless: "systemd.run=".to_owned(),
        },
    ])
}
