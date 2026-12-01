//! Disks as macOS describes them (`diskutil`), and opening one for writing: through the
//! optional grant helper (one sudoers rule, no prompt), else through `authopen` (Touch ID
//! or password). The parsing functions are pure and run on every system.

use super::{Disk, Platform};
use crate::error::{Error, Result, io};
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
use sdetch_core::policy::{RawFacts, facts, valid_disk_name};
use std::fs::{File, OpenOptions};
use std::io::IoSliceMut;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

const DISKUTIL: &str = "/usr/sbin/diskutil";
const AUTHOPEN: &str = "/usr/libexec/authopen";
const SUDO: &str = "/usr/bin/sudo";
/// Root-owned helper, allowed through one sudoers rule.
const GRANT_HELPER: &str = "/usr/local/libexec/sdetch-grant";

pub struct Macos;

fn dict(v: &plist::Value) -> Option<&plist::Dictionary> {
    v.as_dictionary()
}

fn string_list(v: Option<&plist::Value>) -> impl Iterator<Item = &str> {
    v.and_then(|a| a.as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_string())
}

/// `disk0s2` gives `disk0`; a name without a slice suffix stays as it is.
fn strip_slice(id: &str) -> &str {
    match id.rfind('s') {
        Some(i)
            if id
                .get(i + 1..)
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())) =>
        {
            id.get(..i).unwrap_or(id)
        }
        _ => id,
    }
}

/// The disks that hold the running system, from `diskutil info -plist /`.
pub fn system_disks(root_info: &plist::Value) -> Vec<String> {
    let Some(d) = dict(root_info) else {
        return Vec::new();
    };
    let mut out: Vec<String> = d
        .get("ParentWholeDisk")
        .and_then(|v| v.as_string())
        .map(str::to_owned)
        .into_iter()
        .collect();
    for store in d
        .get("APFSPhysicalStores")
        .and_then(|a| a.as_array())
        .into_iter()
        .flatten()
    {
        if let Some(s) = dict(store)
            .and_then(|s| s.get("APFSPhysicalStore"))
            .and_then(|s| s.as_string())
        {
            out.push(strip_slice(s).to_owned());
        }
    }
    out
}

/// A disk from `diskutil info -plist <id>`; `None` without a `DeviceIdentifier`.
pub fn disk_from_plist(info: &plist::Value, system: &[String]) -> Option<Disk> {
    let d = dict(info)?;
    let id = d.get("DeviceIdentifier")?.as_string()?.to_owned();
    let b = |k: &str| d.get(k).and_then(|v| v.as_boolean());
    let n = |k: &str| d.get(k).and_then(|v| v.as_unsigned_integer());
    let s = |k: &str| d.get(k).and_then(|v| v.as_string());
    let raw = RawFacts {
        internal: b("Internal"),
        whole: b("WholeDisk"),
        removable: b("RemovableMedia"),
        writable: b("WritableMedia"),
        virtual_disk: s("VirtualOrPhysical").map(|v| v == "Virtual"),
        bus: s("BusProtocol"),
        size: n("TotalSize").or_else(|| n("Size")),
        block_size: n("DeviceBlockSize"),
    };
    let registry = s("IORegistryEntryName").unwrap_or("");
    let registry = registry.strip_suffix(" Media").unwrap_or(registry);
    let name = if registry.is_empty() {
        s("MediaName").unwrap_or("")
    } else {
        registry
    };
    Some(Disk {
        facts: facts(&raw, system.contains(&id)),
        name: name.to_owned(),
        id,
    })
}

/// The whole disks of `diskutil list -plist physical`.
pub fn whole_disks(list: &plist::Value) -> Vec<String> {
    string_list(dict(list).and_then(|d| d.get("WholeDisks")))
        .map(str::to_owned)
        .collect()
}

fn run(path: &str, args: &[&str]) -> Result<Vec<u8>> {
    let what = format!(
        "{} {}",
        Path::new(path)
            .file_name()
            .map_or("", |n| n.to_str().unwrap_or("")),
        args.join(" ")
    );
    let out = Command::new(path)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(io(format!("running {what}")))?;
    if !out.status.success() {
        return Err(Error::Command {
            what,
            detail: String::from_utf8_lossy(&out.stderr).trim().to_owned(),
        });
    }
    Ok(out.stdout)
}

fn diskutil_plist(args: &[&str]) -> Result<plist::Value> {
    plist::from_bytes(&run(DISKUTIL, args)?).map_err(|e| Error::Command {
        what: "parsing diskutil output".into(),
        detail: e.to_string(),
    })
}

fn system() -> Result<Vec<String>> {
    Ok(system_disks(&diskutil_plist(&["info", "-plist", "/"])?))
}

/// `disk4`, `/dev/disk4`, `/dev/rdisk4` and `4` all name the same disk.
fn normalize(id: &str) -> String {
    let id = id.strip_prefix("/dev/").unwrap_or(id);
    let id = match id.strip_prefix('r') {
        Some(rest) if rest.starts_with("disk") => rest,
        _ => id,
    };
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        format!("disk{id}")
    } else {
        id.to_owned()
    }
}

fn disk_number(id: &str) -> u64 {
    let digits: String = id
        .strip_prefix("disk")
        .unwrap_or("")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or(u64::MAX)
}

impl Platform for Macos {
    fn disks(&self) -> Result<Vec<Disk>> {
        let system = system()?;
        let ids = whole_disks(&diskutil_plist(&["list", "-plist", "physical"])?);
        let mut disks = Vec::new();
        for id in ids {
            let info = diskutil_plist(&["info", "-plist", &id])?;
            disks.extend(disk_from_plist(&info, &system));
        }
        disks.sort_by_key(|d| disk_number(&d.id));
        Ok(disks)
    }

    fn disk(&self, id: &str) -> Result<Disk> {
        let id = normalize(id);
        if !valid_disk_name(id.as_bytes()) {
            return Err(Error::Command {
                what: "disk name".into(),
                detail: format!("{id:?} is not a disk name like disk4"),
            });
        }
        let info = diskutil_plist(&["info", "-plist", &id])?;
        disk_from_plist(&info, &system()?).ok_or_else(|| Error::Command {
            what: "diskutil info".into(),
            detail: format!("no information about {id}"),
        })
    }

    fn unmount(&self, d: &Disk) -> Result<()> {
        run(DISKUTIL, &["unmountDisk", &d.node()]).map(drop)
    }

    fn eject(&self, d: &Disk) -> Result<()> {
        run(DISKUTIL, &["eject", &d.node()]).map(drop)
    }

    fn open_rw(&self, d: &Disk) -> Result<File> {
        if Path::new(GRANT_HELPER).exists() {
            // A failing helper is not an error: fall back to authopen.
            let granted = Command::new(SUDO)
                .args(["-n", GRANT_HELPER, &d.id])
                .stdin(Stdio::null())
                .output()
                .is_ok_and(|o| o.status.success());
            if granted {
                return OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(d.raw_node())
                    .map_err(io(format!("opening {}", d.raw_node())));
            }
        }
        open_authorized(&d.raw_node())
    }
}

/// Open `path` read-write through `authopen`, which asks macOS for the right to open it
/// (Touch ID or password) and hands the open descriptor back over a socket.
fn open_authorized(path: &str) -> Result<File> {
    let (ours, theirs) = UnixStream::pair().map_err(io("creating a socket pair"))?;
    let flags = rustix::fs::OFlags::RDWR.bits().to_string();
    // The `Command` is a temporary, so our copy of `theirs` closes after the spawn and a
    // failing authopen ends the read below.
    let mut child = Command::new(AUTHOPEN)
        .args(["-stdoutpipe", "-o", &flags, path])
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        .spawn()
        .map_err(io("starting authopen"))?;
    let fd = recv_fd(&ours);
    let status = child.wait().map_err(io("waiting for authopen"))?;
    match fd {
        Ok(fd) if status.success() => Ok(File::from(fd)),
        Ok(_) => Err(Error::NotAuthorized(format!("authopen failed ({status})"))),
        Err(_) => Err(Error::NotAuthorized(format!(
            "not authorized to write {path} (authopen {status})"
        ))),
    }
}

fn recv_fd(sock: &UnixStream) -> Result<OwnedFd> {
    let mut data = [0u8; 64];
    let mut iov = [IoSliceMut::new(&mut data)];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    recvmsg(sock, &mut iov, &mut control, RecvFlags::empty())
        .map_err(|e| io("receiving from authopen")(e.into()))?;
    for msg in control.drain() {
        if let RecvAncillaryMessage::ScmRights(mut fds) = msg {
            if let Some(fd) = fds.next() {
                return Ok(fd);
            }
        }
    }
    Err(Error::NotAuthorized(
        "authopen sent no file descriptor".into(),
    ))
}
