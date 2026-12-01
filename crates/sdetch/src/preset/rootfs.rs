//! Experimental: write a profile straight into an ext4 root filesystem, for images with no
//! first-boot mechanism. It edits a copy of the partition (`PartFile`) with `debugfs`,
//! unprivileged; nothing is mounted. It writes SSH keys for an existing user, a
//! NetworkManager Wi-Fi connection, a proxy script and the hostname, and nothing else.

use crate::error::{Error, Result, io};
use crate::image::{FileSource, Image};
use crate::partfile::PartFile;
use crate::profile::{Profile, Proxy, Wifi};
use crate::tools::e2fsprogs;
use sdetch_core::ext4::used_map;
use sdetch_core::ptable::{Layout, Partition};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

const SELINUX_WARNING: &str =
    "SELinux labels come from a fixed table and have not been checked on this distribution";

/// What `apply` wrote (paths as the running system sees them) and what it could not do.
#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub files: Vec<String>,
    pub warnings: Vec<String>,
}

fn preset(msg: impl Into<String>) -> Error {
    Error::Preset(msg.into())
}

fn tool(tool: &'static str, detail: impl Into<String>) -> Error {
    Error::Tool {
        tool,
        detail: detail.into(),
    }
}

/// With `forced`, that partition, which must be ext2/3/4; otherwise the highest-offset
/// partition that holds an ext2/3/4 filesystem.
pub fn root_partition(image: &Image, forced: Option<u32>) -> Result<Partition> {
    let Layout::Table(table) = image.layout() else {
        return Err(preset("the image has no partition table"));
    };
    let is_ext = |p: &Partition| -> Result<bool> {
        let map = used_map(&FileSource(image.file()), p.range)
            .map_err(io(format!("reading partition {}", p.index)))?;
        Ok(map.is_some())
    };
    if let Some(index) = forced {
        let p = table
            .partitions
            .iter()
            .find(|p| p.index == index)
            .ok_or_else(|| preset(format!("the image has no partition {index}")))?;
        if !is_ext(p)? {
            return Err(preset(format!("partition {index} is not ext2/3/4")));
        }
        return Ok(p.clone());
    }
    let mut parts: Vec<&Partition> = table.partitions.iter().collect();
    parts.sort_by_key(|p| std::cmp::Reverse(p.range.off()));
    for p in parts {
        if is_ext(p)? {
            return Ok(p.clone());
        }
    }
    Err(preset("the image has no ext2/3/4 partition"))
}

/// A path or local file name inside a debugfs command, quoted.
fn q(path: &str) -> Result<String> {
    if path.contains(['"', '\\', '\n', '\r']) {
        return Err(preset(format!("a path debugfs cannot quote: {path:?}")));
    }
    Ok(format!("\"{path}\""))
}

/// A read: `debugfs -R "<command>" <file>`; its standard output.
fn read(debugfs: &Path, file: &Path, command: &str) -> Result<Vec<u8>> {
    let out = Command::new(debugfs)
        .arg("-R")
        .arg(command)
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(io("running debugfs"))?;
    Ok(out.stdout)
}

fn exists(debugfs: &Path, file: &Path, path: &str) -> Result<bool> {
    let out = read(debugfs, file, &format!("stat {}", q(path)?))?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .any(|l| l.starts_with("Inode:")))
}

/// One `ls -p` entry: `/<inode>/<mode>/<uid>/<gid>/<name>/<size>/`.
struct Entry {
    mode: String,
    name: String,
}

fn ls(debugfs: &Path, file: &Path, path: &str) -> Result<Vec<Entry>> {
    let out = read(debugfs, file, &format!("ls -p {}", q(path)?))?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('/').collect();
            match f.as_slice() {
                ["", _ino, mode, _uid, _gid, name, _size, ""] if *name != "." && *name != ".." => {
                    Some(Entry {
                        mode: (*mode).to_owned(),
                        name: (*name).to_owned(),
                    })
                }
                _ => None,
            }
        })
        .collect())
}

/// Where the running system's paths live in this root filesystem.
enum Fs {
    Plain,
    /// `/ostree/deploy/<stateroot>` and the one deployment under it.
    Ostree {
        base: String,
        deployment: String,
    },
}

/// `rest` of `path` below `dir`: `""` for `dir` itself, `"/x"` for `dir/x`.
fn below<'a>(path: &'a str, dir: &str) -> Option<&'a str> {
    let rest = path.strip_prefix(dir)?;
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

impl Fs {
    fn detect(debugfs: &Path, file: &Path) -> Result<Fs> {
        if exists(debugfs, file, "/etc/passwd")? {
            return Ok(Fs::Plain);
        }
        if !exists(debugfs, file, "/ostree/deploy")? {
            return Err(preset("no /etc/passwd in the root filesystem"));
        }
        let roots = ls(debugfs, file, "/ostree/deploy")?;
        let [stateroot] = roots.as_slice() else {
            return Err(preset(format!(
                "ostree: expected one stateroot in /ostree/deploy, found {}",
                roots.len()
            )));
        };
        let base = format!("/ostree/deploy/{}", stateroot.name);
        let deployments: Vec<Entry> = ls(debugfs, file, &format!("{base}/deploy"))?
            .into_iter()
            .filter(|e| e.mode.starts_with("04"))
            .collect();
        let [deployment] = deployments.as_slice() else {
            return Err(preset(format!(
                "ostree: expected one deployment in {base}/deploy, found {}",
                deployments.len()
            )));
        };
        let deployment = format!("{base}/deploy/{}", deployment.name);
        Ok(Fs::Ostree { base, deployment })
    }

    fn map(&self, path: &str) -> Result<String> {
        let Fs::Ostree { base, deployment } = self else {
            return Ok(path.to_owned());
        };
        if let Some(rest) = below(path, "/etc") {
            Ok(format!("{deployment}/etc{rest}"))
        } else if let Some(rest) = below(path, "/var") {
            Ok(format!("{base}/var{rest}"))
        } else if let Some(rest) = below(path, "/home") {
            Ok(format!("{base}/var/home{rest}"))
        } else if let Some(rest) = below(path, "/root") {
            Ok(format!("{base}/var/roothome{rest}"))
        } else {
            Err(preset(format!(
                "ostree: {path} has no place in a deployment"
            )))
        }
    }
}

/// A file or directory to create.
struct Item {
    /// As the running system sees it.
    path: String,
    /// `Some` for a file, `None` for a directory.
    content: Option<Vec<u8>>,
    mode: &'static str,
    uid: u32,
    gid: u32,
    label: &'static str,
}

/// Keys this preset cannot apply. A boolean counts as given when it is true, a list when
/// it is not empty: the profile cannot tell a default from a written value.
fn refuse_unsupported(p: &Profile) -> Result<()> {
    let mut given = Vec::new();
    if let Some(u) = &p.user {
        if u.password.is_some() {
            given.push("user.password");
        }
        if u.password_hash.is_some() {
            given.push("user.password_hash");
        }
        if !u.groups.is_empty() {
            given.push("user.groups");
        }
    }
    if p.timezone.is_some() {
        given.push("timezone");
    }
    if let Some(s) = &p.ssh {
        if s.enable {
            given.push("ssh.enable");
        }
        if s.password_authentication {
            given.push("ssh.password_authentication");
        }
    }
    match given.as_slice() {
        [] => Ok(()),
        keys => Err(preset(format!(
            "the rootfs preset cannot set {} (it creates no users, sets no passwords, groups or \
             time zone, and does not configure the SSH service)",
            keys.join(", ")
        ))),
    }
}

fn keyfile_value_ok(s: &str) -> bool {
    s.bytes()
        .all(|b| (0x20..=0x7e).contains(&b) && !matches!(b, b';' | b'#' | b'\\'))
        && !s.starts_with(' ')
        && !s.ends_with(' ')
}

/// The NetworkManager keyfile for `w`.
fn keyfile(w: &Wifi) -> Result<String> {
    if !keyfile_value_ok(&w.ssid) {
        return Err(preset(
            "wifi.ssid: the rootfs preset needs printable ASCII without ; # \\ and without \
             leading or trailing spaces",
        ));
    }
    if w.psk.as_deref().is_some_and(|p| !keyfile_value_ok(p)) {
        return Err(preset(
            "wifi.psk: the rootfs preset needs printable ASCII without ; # \\ and without \
             leading or trailing spaces",
        ));
    }
    let mut s = format!("[connection]\nid={}\ntype=wifi\n", w.ssid);
    if let Some(i) = &w.interface {
        s += &format!("interface-name={i}\n");
    }
    s += &format!(
        "autoconnect=true\n\n[wifi]\nmode=infrastructure\nssid={}\n",
        w.ssid
    );
    if w.hidden {
        s += "hidden=true\n";
    }
    if let Some(psk) = &w.psk {
        s += &format!("\n[wifi-security]\nkey-mgmt=wpa-psk\npsk={psk}\n");
    }
    s += "\n[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n";
    Ok(s)
}

/// The proxy script, as the cloud-init preset writes it; `None` when no value is set.
fn proxy_script(px: &Proxy) -> Option<String> {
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

/// uid, gid and home of `name`, from fields 3, 4 and 6 of its `/etc/passwd` line.
fn passwd_entry(passwd: &[u8], name: &str) -> Option<(u32, u32, String)> {
    String::from_utf8_lossy(passwd).lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        match f.as_slice() {
            [n, _, uid, gid, _, home, ..] if *n == name => {
                Some((uid.parse().ok()?, gid.parse().ok()?, (*home).to_owned()))
            }
            _ => None,
        }
    })
}

fn home_ok(home: &str) -> bool {
    home.starts_with('/')
        && home
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
}

/// What the profile asks for, as files and directories (before mapping).
fn plan(
    p: &Profile,
    debugfs: &Path,
    file: &Path,
    fs: &Fs,
    applied: &mut Applied,
) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    let check_dir = |dir: &str, what: &str| -> Result<()> {
        if exists(debugfs, file, &fs.map(dir)?)? {
            Ok(())
        } else {
            Err(preset(format!(
                "{what} needs {dir}, which this root filesystem does not have"
            )))
        }
    };
    if let Some(h) = &p.hostname {
        items.push(Item {
            path: "/etc/hostname".into(),
            content: Some(format!("{h}\n").into_bytes()),
            mode: "644",
            uid: 0,
            gid: 0,
            label: "system_u:object_r:hostname_etc_t:s0",
        });
    }
    let keys = p
        .ssh
        .as_ref()
        .map(|s| s.authorized_keys.as_slice())
        .unwrap_or(&[]);
    if !keys.is_empty() {
        let user = p.user.as_ref().ok_or_else(|| {
            preset("ssh.authorized_keys needs a [user] with the name of an existing user")
        })?;
        let passwd = read(
            debugfs,
            file,
            &format!("cat {}", q(&fs.map("/etc/passwd")?)?),
        )?;
        let (uid, gid, home) = passwd_entry(&passwd, &user.name).ok_or_else(|| {
            preset(format!(
                "user.name: {} has no line in /etc/passwd",
                user.name
            ))
        })?;
        if !home_ok(&home) {
            return Err(preset(format!(
                "user.name: the home directory of {} is not a plain path",
                user.name
            )));
        }
        if !exists(debugfs, file, &fs.map(&home)?)? {
            return Err(preset(format!(
                "user.name: the home directory {home} does not exist"
            )));
        }
        let ssh_dir = format!("{}/.ssh", home.trim_end_matches('/'));
        if !exists(debugfs, file, &fs.map(&ssh_dir)?)? {
            items.push(Item {
                path: ssh_dir.clone(),
                content: None,
                mode: "700",
                uid,
                gid,
                label: "unconfined_u:object_r:ssh_home_t:s0",
            });
        }
        let content: String = keys.iter().map(|k| format!("{k}\n")).collect();
        items.push(Item {
            path: format!("{ssh_dir}/authorized_keys"),
            content: Some(content.into_bytes()),
            mode: "600",
            uid,
            gid,
            label: "unconfined_u:object_r:ssh_home_t:s0",
        });
    }
    if let Some(w) = &p.wifi {
        let dir = "/etc/NetworkManager/system-connections";
        check_dir(dir, "[wifi]")?;
        items.push(Item {
            path: format!("{dir}/sdetch-wifi.nmconnection"),
            content: Some(keyfile(w)?.into_bytes()),
            mode: "600",
            uid: 0,
            gid: 0,
            label: "system_u:object_r:NetworkManager_etc_rw_t:s0",
        });
        if w.country.is_some() {
            applied
                .warnings
                .push("wifi.country is not written by the rootfs preset".into());
        }
    }
    if let Some(script) = p.proxy.as_ref().and_then(proxy_script) {
        check_dir("/etc/profile.d", "[proxy]")?;
        items.push(Item {
            path: "/etc/profile.d/90-sdetch-proxy.sh".into(),
            content: Some(script.into_bytes()),
            mode: "644",
            uid: 0,
            gid: 0,
            label: "system_u:object_r:bin_t:s0",
        });
    }
    Ok(items)
}

/// Staged local files, removed when dropped.
struct Staged(Vec<PathBuf>);

impl Drop for Staged {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

static STAGE_N: AtomicU32 = AtomicU32::new(0);

fn temp_name(prefix: &str) -> PathBuf {
    let n = STAGE_N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()))
}

/// Run debugfs commands that change the filesystem in `file`, one per line. debugfs exits 0
/// even when a command fails, so any standard-error line other than its version banner is
/// a failure.
pub fn run_script(file: &Path, lines: &[String]) -> Result<()> {
    let debugfs = e2fsprogs("debugfs")?;
    let script = Staged(vec![temp_name("sdetch-script")]);
    let path = &script.0[0];
    fs::write(
        path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .map_err(io("writing the debugfs script"))?;
    let out = Command::new(&debugfs)
        .arg("-w")
        .arg("-f")
        .arg(path)
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(io("running debugfs"))?;
    let errors: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("debugfs 1."))
        .map(str::to_owned)
        .collect();
    if !out.status.success() || !errors.is_empty() {
        return Err(tool("debugfs", errors.join("; ")));
    }
    Ok(())
}

/// Write the profile into the root filesystem copy `root`.
pub fn apply(p: &Profile, root: &PartFile) -> Result<Applied> {
    refuse_unsupported(p)?;
    let debugfs = e2fsprogs("debugfs")?;
    let e2fsck = e2fsprogs("e2fsck")?;
    let file = root.path();
    let fs = Fs::detect(&debugfs, file)?;

    let selinux_config = read(
        &debugfs,
        file,
        &format!("cat {}", q(&fs.map("/etc/selinux/config")?)?),
    )?;
    let selinux = String::from_utf8_lossy(&selinux_config)
        .lines()
        .any(|l| matches!(l.trim(), "SELINUX=enforcing" | "SELINUX=permissive"));

    let mut applied = Applied::default();
    let items = plan(p, &debugfs, file, &fs, &mut applied)?;
    if items.is_empty() {
        return Ok(applied);
    }
    if selinux {
        applied.warnings.push(SELINUX_WARNING.into());
    }

    // Directories first, then files.
    let mut staged = Staged(Vec::new());
    let mut lines = Vec::new();
    for item in items.iter().filter(|i| i.content.is_none()) {
        let path = q(&fs.map(&item.path)?)?;
        lines.push(format!("mkdir {path}"));
        lines.push(format!("sif {path} mode 040{}", item.mode));
        lines.push(format!("sif {path} uid {}", item.uid));
        lines.push(format!("sif {path} gid {}", item.gid));
        if selinux {
            lines.push(format!("ea_set {path} security.selinux {}", q(item.label)?));
        }
    }
    for item in &items {
        let Some(content) = &item.content else {
            continue;
        };
        let mapped = fs.map(&item.path)?;
        let local = temp_name("sdetch-stage");
        staged.0.push(local.clone());
        fs::write(&local, content).map_err(io("staging a file for debugfs"))?;
        let path = q(&mapped)?;
        if exists(&debugfs, file, &mapped)? {
            lines.push(format!("rm {path}"));
        }
        lines.push(format!("write {} {path}", q(&local.to_string_lossy())?));
        lines.push(format!("sif {path} mode 0100{}", item.mode));
        lines.push(format!("sif {path} uid {}", item.uid));
        lines.push(format!("sif {path} gid {}", item.gid));
        if selinux {
            lines.push(format!("ea_set {path} security.selinux {}", q(item.label)?));
        }
        applied.files.push(item.path.clone());
    }
    run_script(file, &lines)?;
    drop(staged);

    // The filesystem is consistent and holds what was written.
    let check = Command::new(&e2fsck)
        .arg("-fn")
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .map_err(io("running e2fsck"))?;
    if !check.status.success() {
        return Err(tool(
            "e2fsck",
            format!(
                "the edited root filesystem does not check out ({})",
                check.status
            ),
        ));
    }
    for item in &items {
        let Some(content) = &item.content else {
            continue;
        };
        let back = read(&debugfs, file, &format!("cat {}", q(&fs.map(&item.path)?)?))?;
        if &back != content {
            return Err(tool(
                "debugfs",
                format!("{} does not read back as written", item.path),
            ));
        }
    }
    Ok(applied)
}
