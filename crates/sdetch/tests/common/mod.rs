//! Fixture images, built in a temporary directory. Shared with the CLI tests.
#![allow(dead_code)]

pub mod tools;

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use tools::require_e2fsprogs;

/// A directory under the system temp directory, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sdetch-{}-{n}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `len` bytes from a linear congruential generator.
pub fn lcg_bytes(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) as u8
        })
        .collect()
}

pub struct Fixture {
    _dir: TempDir,
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    /// Byte range of each partition, in table order.
    pub parts: Vec<(u64, u64)>,
}

/// `(type, start sector, sectors)` entries into a 512-byte MBR.
fn mbr(entries: &[(u8, u32, u32)]) -> Vec<u8> {
    let mut s = vec![0u8; 512];
    for (i, (t, start, count)) in entries.iter().enumerate() {
        let base = 446 + i * 16;
        s[base + 4] = *t;
        s[base + 8..base + 12].copy_from_slice(&start.to_le_bytes());
        s[base + 12..base + 16].copy_from_slice(&count.to_le_bytes());
    }
    s[510] = 0x55;
    s[511] = 0xAA;
    s
}

fn finish(dir: TempDir, name: &str, bytes: Vec<u8>, parts: Vec<(u64, u64)>) -> Fixture {
    let path = dir.path().join(name);
    fs::write(&path, &bytes).unwrap();
    Fixture {
        _dir: dir,
        path,
        bytes,
        parts,
    }
}

/// MBR, two partitions of type 0xDA (1 MiB and 3 MiB) of pseudo-random bytes, the first at
/// sector 2048. Needs no tool.
pub fn plain_image() -> Fixture {
    let (p1, p2) = (2048u32, 4096u32);
    let mut img = mbr(&[(0xDA, p1, 2048), (0xDA, p2, 6144)]);
    img.resize((p2 as usize + 6144) * 512, 0);
    let rest = lcg_bytes(42, img.len() - 512);
    img[512..].copy_from_slice(&rest);
    img[..512].copy_from_slice(&mbr(&[(0xDA, p1, 2048), (0xDA, p2, 6144)]));
    let parts = vec![(p1 as u64 * 512, 1 << 20), (p2 as u64 * 512, 3 << 20)];
    finish(TempDir::new("plain"), "plain.img", img, parts)
}

/// The files that remain in the ext4 partition of `linux_image`: name and contents.
pub fn ext_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("one.bin", lcg_bytes(1, 1)),
        ("big.bin", lcg_bytes(3, 5 << 20)),
    ]
}

/// MBR, partition 1 type 0x0C (16 MiB, FAT holding `hello.txt`), partition 2 type 0x83
/// (48 MiB, ext4 with the files of `ext_files`). `None` when e2fsprogs is missing.
pub fn linux_image() -> Option<Fixture> {
    let [mke2fs, debugfs] = require_e2fsprogs(["mke2fs", "debugfs"])?;
    let dir = TempDir::new("linux");

    // FAT partition, built in memory.
    let mut fat = Cursor::new(vec![0u8; 16 << 20]);
    fatfs::format_volume(&mut fat, fatfs::FormatVolumeOptions::new()).unwrap();
    {
        let fs = fatfs::FileSystem::new(&mut fat, fatfs::FsOptions::new()).unwrap();
        let mut f = fs.root_dir().create_file("hello.txt").unwrap();
        f.write_all(b"hello from the fat partition\n").unwrap();
        f.flush().unwrap();
    }

    // ext4 partition: format a file, write three files, delete the second.
    let ext_path = dir.path().join("ext.img");
    fs::File::create(&ext_path)
        .unwrap()
        .set_len(48 << 20)
        .unwrap();
    let ext_str = ext_path.to_str().unwrap();
    let ok = |out: std::process::Output| assert!(out.status.success(), "{out:?}");
    ok(Command::new(mke2fs)
        .args(["-q", "-F", "-t", "ext4", "-b", "4096", ext_str])
        .output()
        .unwrap());
    let mut script = String::new();
    for (name, seed, len) in [
        ("one.bin", 1, 1),
        ("gone.bin", 2, 70_000),
        ("big.bin", 3, 5 << 20),
    ] {
        let src = dir.path().join(name);
        fs::write(&src, lcg_bytes(seed, len)).unwrap();
        script += &format!("write {} {name}\n", src.display());
    }
    script += "rm gone.bin\n";
    let script_path = dir.path().join("debugfs.cmd");
    fs::write(&script_path, script).unwrap();
    ok(Command::new(debugfs)
        .args(["-w", "-f", script_path.to_str().unwrap(), ext_str])
        .output()
        .unwrap());

    let (s1, n1, s2, n2) = (2048u32, 32768u32, 2048 + 32768, 98304u32);
    let mut img = mbr(&[(0x0C, s1, n1), (0x83, s2, n2)]);
    img.resize(s1 as usize * 512, 0);
    img.extend_from_slice(fat.get_ref());
    img.extend_from_slice(&fs::read(&ext_path).unwrap());
    let parts = vec![
        (s1 as u64 * 512, n1 as u64 * 512),
        (s2 as u64 * 512, n2 as u64 * 512),
    ];
    Some(finish(dir, "linux.img", img, parts))
}

/// `fat_image_with(true)`.
pub fn fat_image() -> Fixture {
    fat_image_with(true)
}

pub const CMDLINE: &str = "console=tty1 root=PARTUUID=x rootwait\n";

/// MBR and one 16 MiB FAT partition (type 0x0C, sector 2048) holding `cmdline.txt` and,
/// when `user_data`, an empty `user-data`.
pub fn fat_image_with(user_data: bool) -> Fixture {
    let mut fat = Cursor::new(vec![0u8; 16 << 20]);
    fatfs::format_volume(&mut fat, fatfs::FormatVolumeOptions::new()).unwrap();
    {
        let fs = fatfs::FileSystem::new(&mut fat, fatfs::FsOptions::new()).unwrap();
        let mut f = fs.root_dir().create_file("cmdline.txt").unwrap();
        f.write_all(CMDLINE.as_bytes()).unwrap();
        if user_data {
            fs.root_dir().create_file("user-data").unwrap();
        }
    }
    let mut img = mbr(&[(0x0C, 2048, 32768)]);
    img.resize(2048 * 512, 0);
    img.extend_from_slice(fat.get_ref());
    finish(
        TempDir::new("fat"),
        "fat.img",
        img,
        vec![(2048 * 512, 16 << 20)],
    )
}

pub const PASSWD: &str =
    "root:x:0:0:root:/root:/bin/sh\ntester:x:1000:1000::/home/tester:/bin/sh\n";

/// The debugfs script of `rootfs_image()`. `@name` stands for a local file the builder
/// writes: `@passwd`, `@hostname`, `@selinux` (`SELINUX=enforcing`), `@empty`.
pub fn plain_root_script() -> Vec<String> {
    [
        "mkdir /etc",
        "write @passwd /etc/passwd",
        "write @hostname /etc/hostname",
        "mkdir /etc/NetworkManager",
        "mkdir /etc/NetworkManager/system-connections",
        "mkdir /etc/profile.d",
        "mkdir /home",
        "mkdir /home/tester",
        "sif /home/tester uid 1000",
        "sif /home/tester gid 1000",
    ]
    .map(String::from)
    .to_vec()
}

/// The debugfs script of `ostree_image()`.
pub fn ostree_root_script() -> Vec<String> {
    let d = "/ostree/deploy/os/deploy/abc.0";
    let v = "/ostree/deploy/os/var";
    [
        "mkdir /ostree".to_string(),
        "mkdir /ostree/deploy".into(),
        "mkdir /ostree/deploy/os".into(),
        "mkdir /ostree/deploy/os/deploy".into(),
        format!("mkdir {d}"),
        "write @empty /ostree/deploy/os/deploy/abc.0.origin".into(),
        format!("mkdir {d}/etc"),
        format!("write @passwd {d}/etc/passwd"),
        format!("write @hostname {d}/etc/hostname"),
        format!("mkdir {d}/etc/NetworkManager"),
        format!("mkdir {d}/etc/NetworkManager/system-connections"),
        format!("mkdir {d}/etc/profile.d"),
        format!("mkdir {d}/etc/selinux"),
        format!("write @selinux {d}/etc/selinux/config"),
        format!("mkdir {v}"),
        format!("mkdir {v}/home"),
        format!("mkdir {v}/home/tester"),
        format!("sif {v}/home/tester uid 1000"),
        format!("sif {v}/home/tester gid 1000"),
    ]
    .to_vec()
}

/// MBR; partition 1 FAT (8 MiB), partition 2 ext4 (32 MiB) built with `mke2fs` and the
/// debugfs `script`. `None` when e2fsprogs is missing.
pub fn root_image_from(script: &[String]) -> Option<Fixture> {
    let [mke2fs, debugfs] = require_e2fsprogs(["mke2fs", "debugfs"])?;
    let dir = TempDir::new("root");
    let local = |name: &str, text: &str| {
        let p = dir.path().join(name);
        fs::write(&p, text).unwrap();
        p.display().to_string()
    };
    let files = [
        ("@passwd", local("passwd", PASSWD)),
        ("@hostname", local("hostname", "old-name\n")),
        (
            "@selinux",
            local("selinux", "SELINUX=enforcing\nSELINUXTYPE=targeted\n"),
        ),
        ("@empty", local("empty", "")),
    ];
    let text: String = script
        .iter()
        .map(|line| {
            let mut l = line.clone();
            for (k, v) in &files {
                l = l.replace(k, v);
            }
            l + "\n"
        })
        .collect();
    let script_path = dir.path().join("root.cmd");
    fs::write(&script_path, text).unwrap();

    let ext_path = dir.path().join("root.ext4");
    fs::File::create(&ext_path)
        .unwrap()
        .set_len(32 << 20)
        .unwrap();
    let ext = ext_path.to_str().unwrap();
    let ok = |out: std::process::Output| assert!(out.status.success(), "{out:?}");
    ok(Command::new(mke2fs)
        .args(["-q", "-F", "-t", "ext4", "-b", "4096", ext])
        .output()
        .unwrap());
    let out = Command::new(debugfs)
        .args(["-w", "-f", script_path.to_str().unwrap(), ext])
        .output()
        .unwrap();
    let errors: Vec<_> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| !l.starts_with("debugfs 1."))
        .map(str::to_owned)
        .collect();
    assert!(errors.is_empty(), "fixture script failed: {errors:?}");

    let mut fat = Cursor::new(vec![0u8; 8 << 20]);
    fatfs::format_volume(&mut fat, fatfs::FormatVolumeOptions::new()).unwrap();
    let (s1, n1, s2, n2) = (2048u32, 16384u32, 2048 + 16384, 65536u32);
    let mut img = mbr(&[(0x0C, s1, n1), (0x83, s2, n2)]);
    img.resize(s1 as usize * 512, 0);
    img.extend_from_slice(fat.get_ref());
    img.extend_from_slice(&fs::read(&ext_path).unwrap());
    fs::remove_file(&ext_path).unwrap();
    let parts = vec![
        (s1 as u64 * 512, n1 as u64 * 512),
        (s2 as u64 * 512, n2 as u64 * 512),
    ];
    Some(finish(dir, "root.img", img, parts))
}

pub fn rootfs_image() -> Option<Fixture> {
    root_image_from(&plain_root_script())
}

pub fn ostree_image() -> Option<Fixture> {
    root_image_from(&ostree_root_script())
}
