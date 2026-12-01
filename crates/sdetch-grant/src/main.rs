//! sdetch-grant diskN
//!
//! Runs as root through one sudoers rule (see `helper/install.sh`). Hands `/dev/rdiskN` to
//! the user who ran sudo, but only when the disk passes the same `policy::check` the CLI
//! uses, within the limits of a root-owned configuration file. macOS recreates the node
//! owned by root when the disk is unplugged, so the grant ends with that disk.
//!
//! It depends on `sdetch-core` only: the few `diskutil` keys it needs are read here, not
//! through the engine crate, so the code that runs as root stays small.

#![forbid(unsafe_code)]

use sdetch_core::policy::{self, ConfItem, DiskFacts, Policy, RawFacts};
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, chown};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

/// Under `/etc`, which is root-owned on every Mac: `/usr/local/etc` is user-writable where
/// Homebrew created it, and a user who can delete the file removes its limits.
const CONF: &str = "/etc/sdetch-grant.conf";
const DISKUTIL: &str = "/usr/sbin/diskutil";
const TEST_PLIST_DIR: &str = "SDETCH_GRANT_TEST_PLIST_DIR";
const TEST_CONF: &str = "SDETCH_GRANT_TEST_CONF";
/// A configuration file is a few lines; anything longer is not one.
const CONF_MAX: u64 = 64 << 10;

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    match grant() {
        Ok(msg) => {
            eprintln!("sdetch-grant: {msg}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("sdetch-grant: {why}");
            ExitCode::from(1)
        }
    }
}

/// The two test variables, read only when the effective user id is not 0.
struct Test {
    plist_dir: Option<PathBuf>,
    conf: Option<PathBuf>,
}

fn test_mode(root: bool) -> Option<Test> {
    // As root (through sudo, or if this binary were ever made setuid) the variables are
    // ignored: they would let the caller choose the facts and the limits.
    if root {
        return None;
    }
    let plist_dir = env::var_os(TEST_PLIST_DIR).map(PathBuf::from);
    let conf = env::var_os(TEST_CONF).map(PathBuf::from);
    (plist_dir.is_some() || conf.is_some()).then_some(Test { plist_dir, conf })
}

fn grant() -> Result<String> {
    let root = rustix::process::geteuid().is_root();
    let test = test_mode(root);

    // 1. Root.
    if test.is_none() && !root {
        return Err("must run as root (through sudo)".into());
    }

    // 2. One whole-disk name.
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let [arg] = args.as_slice() else {
        return Err("usage: sdetch-grant diskN".into());
    };
    if !policy::valid_disk_name(arg.as_bytes()) {
        return Err(format!("not a whole-disk name: {arg:?}"));
    }
    // `valid_disk_name` accepts ASCII only.
    let disk = arg.to_str().ok_or("not a whole-disk name")?.to_owned();

    // 3. The user to hand the disk to.
    let uid = sudo_uid()?;

    // 4. The limits.
    let conf = test.as_ref().and_then(|t| t.conf.as_deref());
    let (policy, prefix) = config(conf)?;

    // 5. What macOS says about the disk.
    let plist_dir = test.as_ref().and_then(|t| t.plist_dir.as_deref());
    let seen = disk_facts(plist_dir, &disk)?;

    // 6. The policy.
    policy::check(&seen.facts, &policy).map_err(|r| format!("{disk} is refused: {r:?}"))?;

    // 7. The name prefix.
    if let Some(p) = &prefix {
        if !seen.registry_name.as_bytes().starts_with(p) {
            return Err(format!(
                "{disk} is refused: its name does not start with the configured prefix"
            ));
        }
    }

    let node = format!("/dev/r{disk}");
    if test.is_some() {
        return Ok(format!("would hand {node} to uid {uid}"));
    }

    // 8. A character device, not something put in its place.
    let meta = fs::symlink_metadata(&node).map_err(|e| format!("{node}: {e}"))?;
    if !meta.file_type().is_char_device() {
        return Err(format!("{node} is not a character device"));
    }

    // 9. Hand it over.
    chown(&node, Some(uid), None).map_err(|e| format!("chown {node}: {e}"))?;

    // 10. The disk must still be the one that was checked.
    if disk_facts(plist_dir, &disk).ok().as_ref() != Some(&seen) {
        return Err(match chown(&node, Some(0), None) {
            Ok(()) => "the disk changed; its node is owned by root again".into(),
            Err(e) => format!("the disk changed, and giving {node} back to root failed: {e}"),
        });
    }

    // 11.
    Ok(format!("{node} handed to uid {uid}"))
}

/// `SUDO_UID`: one to ten ASCII digits, not 0.
fn sudo_uid() -> Result<u32> {
    let no = || "no non-root SUDO_UID to hand the disk to".to_string();
    let raw = env::var_os("SUDO_UID").ok_or_else(no)?;
    let bytes = raw.as_bytes();
    if !(1..=10).contains(&bytes.len()) || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(no());
    }
    let uid: u32 = raw.to_str().and_then(|s| s.parse().ok()).ok_or_else(no)?;
    if uid == 0 {
        return Err(no());
    }
    Ok(uid)
}

/// The policy and name prefix of the configuration file. A missing file gives the
/// defaults. `test_path` is read without the ownership check.
fn config(test_path: Option<&Path>) -> Result<(Policy, Option<Vec<u8>>)> {
    let path = test_path.unwrap_or(Path::new(CONF));
    let shown = path.display();
    if test_path.is_none() {
        // Nobody but root may add, remove or replace the file.
        let parent = path.parent().unwrap_or(Path::new("/"));
        safe_dir_chain(parent, 0)?;
    }
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Policy::DEFAULT, None)),
        Err(e) => return Err(format!("{shown}: {e}")),
        Ok(m) if !m.file_type().is_file() => {
            return Err(format!("{shown} is not a regular file"));
        }
        Ok(_) => {}
    }
    let file = File::open(path).map_err(|e| format!("{shown}: {e}"))?;
    // Checked on the open file, so a swap after the check above changes nothing.
    let meta = file.metadata().map_err(|e| format!("{shown}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a regular file"));
    }
    if test_path.is_none() {
        if meta.uid() != 0 {
            return Err(format!("{shown} is not owned by root"));
        }
        if meta.mode() & 0o022 != 0 {
            return Err(format!("{shown} is writable by group or others"));
        }
    }
    let mut text = Vec::new();
    file.take(CONF_MAX + 1)
        .read_to_end(&mut text)
        .map_err(|e| format!("{shown}: {e}"))?;
    if text.len() as u64 > CONF_MAX {
        return Err(format!("{shown} is too long"));
    }
    parse_config(&text).map_err(|e| format!("{shown}: {e}"))
}

/// Every directory from the canonical form of `dir` up to `/` is owned by `owner` and not
/// writable by group or others.
fn safe_dir_chain(dir: &Path, owner: u32) -> Result<()> {
    let mut d = fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    loop {
        let m = fs::symlink_metadata(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        if m.mode() & 0o022 != 0 {
            return Err(format!("{} is writable by group or others", d.display()));
        }
        if m.uid() != owner {
            return Err(format!("{} is not owned by uid {owner}", d.display()));
        }
        if !d.pop() {
            return Ok(());
        }
    }
}

fn parse_config(text: &[u8]) -> Result<(Policy, Option<Vec<u8>>)> {
    let mut policy = Policy::DEFAULT;
    let (mut min, mut max, mut prefix) = (None, None, None);
    for (n, line) in text.split(|b| *b == b'\n').enumerate() {
        let n = n + 1;
        let twice = |key: &str| format!("line {n}: {key} given twice");
        match policy::parse_conf_line(line) {
            None => return Err(format!("line {n} is not valid")),
            Some(ConfItem::Blank) => {}
            Some(ConfItem::MinSize(v)) => {
                if min.replace(v).is_some() {
                    return Err(twice("min_size"));
                }
            }
            Some(ConfItem::MaxSize(v)) => {
                if max.replace(v).is_some() {
                    return Err(twice("max_size"));
                }
            }
            Some(ConfItem::NamePrefix(p)) => {
                if prefix.replace(p.to_vec()).is_some() {
                    return Err(twice("name_prefix"));
                }
            }
        }
    }
    if let Some(v) = min {
        policy.min_size = v;
    }
    if let Some(v) = max {
        policy.max_size = v;
    }
    Ok((policy, prefix))
}

/// What step 5 reads, compared again in step 10.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    facts: DiskFacts,
    registry_name: String,
}

/// `diskutil info -plist <what>` with an empty environment, or `<name>.plist` from the test
/// directory.
fn plist_of(plist_dir: Option<&Path>, what: &str, name: &str) -> Result<plist::Value> {
    let bytes = match plist_dir {
        Some(dir) => {
            let path = dir.join(format!("{name}.plist"));
            fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
        }
        None => {
            let out = Command::new(DISKUTIL)
                .args(["info", "-plist", what])
                .env_clear()
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("running diskutil: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "diskutil info {what}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            out.stdout
        }
    };
    plist::from_bytes(&bytes).map_err(|e| format!("diskutil info {what}: {e}"))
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

/// The disks that hold the running system: `ParentWholeDisk` and the whole disks of the
/// `APFSPhysicalStores` of `diskutil info -plist /`.
fn system_disks(root_info: &plist::Value) -> Vec<String> {
    let Some(d) = root_info.as_dictionary() else {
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
        if let Some(s) = store
            .as_dictionary()
            .and_then(|s| s.get("APFSPhysicalStore"))
            .and_then(|s| s.as_string())
        {
            out.push(strip_slice(s).to_owned());
        }
    }
    out
}

fn disk_facts(plist_dir: Option<&Path>, disk: &str) -> Result<Seen> {
    let system = system_disks(&plist_of(plist_dir, "/", "root")?);
    let info = plist_of(plist_dir, disk, disk)?;
    let d = info
        .as_dictionary()
        .ok_or_else(|| format!("diskutil info {disk}: not a dictionary"))?;
    let b = |k: &str| d.get(k).and_then(|v| v.as_boolean());
    let n = |k: &str| d.get(k).and_then(|v| v.as_unsigned_integer());
    let s = |k: &str| d.get(k).and_then(|v| v.as_string());
    // The facts must be about the disk that was asked for.
    if s("DeviceIdentifier") != Some(disk) {
        return Err(format!("diskutil info {disk}: about another disk"));
    }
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
    Ok(Seen {
        facts: policy::facts(&raw, system.iter().any(|s| s == disk)),
        registry_name: s("IORegistryEntryName").unwrap_or("").to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::safe_dir_chain;
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::PathBuf;

    /// `<temp>/sdetch-grant-chain-<pid>-<name>/a/b`, each directory 0755; removed when dropped.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let root = std::env::temp_dir()
                .join(format!("sdetch-grant-chain-{}-{name}", std::process::id()));
            let leaf = root.join("a/b");
            fs::create_dir_all(&leaf).unwrap();
            for d in [&root, &root.join("a"), &leaf] {
                fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
            }
            Tree(root)
        }

        fn leaf(&self) -> PathBuf {
            self.0.join("a/b")
        }

        fn chmod(&self, rel: &str, mode: u32) {
            fs::set_permissions(self.0.join(rel), fs::Permissions::from_mode(mode)).unwrap();
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn my_uid() -> u32 {
        fs::metadata(std::env::temp_dir()).unwrap().uid()
    }

    #[test]
    fn group_or_other_writable_directory_is_refused() {
        for (name, mode) in [("group", 0o775), ("other", 0o757)] {
            let tree = Tree::new(name);
            tree.chmod("a", mode);
            let err = safe_dir_chain(&tree.leaf(), my_uid()).unwrap_err();
            assert!(err.contains("writable by group or others"), "{err}");
            assert!(
                err.contains("/a "),
                "the refusal names the directory: {err}"
            );
        }
    }

    #[test]
    fn a_clean_chain_owned_by_the_user_is_refused_for_ownership() {
        let tree = Tree::new("clean");
        let err = safe_dir_chain(&tree.leaf(), 0).unwrap_err();
        assert!(err.contains("is not owned by uid 0"), "{err}");
        assert!(err.contains("a/b"), "the leaf is checked first: {err}");
    }

    #[test]
    fn the_chain_is_checked_through_symlinks() {
        let tree = Tree::new("link");
        tree.chmod("a", 0o775);
        let link = tree.0.join("link");
        std::os::unix::fs::symlink(tree.0.join("a/b"), &link).unwrap();
        let err = safe_dir_chain(&link, my_uid()).unwrap_err();
        assert!(err.contains("writable by group or others"), "{err}");
    }

    #[test]
    fn the_real_etc_chain_passes_on_this_machine() {
        // Read-only: /etc and its ancestors are root-owned and not group- or other-writable.
        if std::path::Path::new("/etc").exists() {
            safe_dir_chain(std::path::Path::new("/etc"), 0).unwrap();
        }
    }
}
