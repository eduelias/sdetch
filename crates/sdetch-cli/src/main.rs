#[macro_use]
mod ui;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use indicatif::{ProgressBar, ProgressStyle};
use sdetch::bootfs::{BootFs, Op};
use sdetch::core::bootpath::BootPath;
use sdetch::core::confirm::{Gate, Pick, gate, pick};
use sdetch::core::plan::{Seg, TAIL_WIPE};
use sdetch::core::policy::{Bus, Policy, Refusal, check};
use sdetch::core::ptable::{Layout, Scheme, TypeId};
use sdetch::engine::{Job, Note, Prepared, Report, prepare, run};
use sdetch::event::{Event, Phase};
use sdetch::grow;
use sdetch::image::Image;
use sdetch::partfile::PartFile;
use sdetch::platform::{Disk, current, set_uncached};
use sdetch::preset::{self, Preset, cloud_init, rootfs, rpi_firstrun};
use sdetch::profile::Profile;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "sdetch", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum PresetArg {
    Auto,
    CloudInit,
    /// Experimental: write into the ext4 root filesystem.
    Rootfs,
    /// A firstrun.sh for Raspberry Pi OS images that predate cloud-init.
    RpiFirstrun,
}

#[derive(Subcommand)]
enum Command {
    /// Show what flashing an image would write.
    Info {
        image: PathBuf,
        /// Write every byte of the image.
        #[arg(long)]
        full: bool,
    },
    /// Boot a Compute Module in USB boot mode so its eMMC appears as a disk. Writes nothing.
    #[cfg(feature = "rpiboot")]
    Rpiboot {
        /// The disk to use, when it is already exposed.
        #[arg(long)]
        disk: Option<String>,
    },
    /// List the disks, and which of them may be written.
    List {
        /// Every whole physical disk, with the reason for a refusal.
        #[arg(long)]
        all: bool,
    },
    /// Flash an image.
    Flash {
        image: PathBuf,
        /// The disk to write, like disk4.
        #[arg(long)]
        disk: Option<String>,
        /// Boot a Compute Module in USB boot mode first and write its eMMC.
        #[cfg(feature = "rpiboot")]
        #[arg(long)]
        rpiboot: bool,
        /// Allow a disk above the default size limit.
        #[arg(long)]
        allow_large: bool,
        /// Flash into this regular file instead of a disk.
        #[arg(long, hide = true)]
        target_file: Option<PathBuf>,
        /// Size to give the target file.
        #[arg(long, hide = true, default_value_t = 16_000_000_000)]
        target_size: u64,
        /// Do not ask for confirmation. Needs a named target; it never picks a disk.
        #[arg(short = 'y', long)]
        yes: bool,
        /// Skip the read-back check: a bad write will not be noticed.
        #[arg(long, alias = "no-verify")]
        skip_verify: bool,
        /// Put a local file on the boot partition: LOCAL=DEST. May repeat.
        #[arg(long, value_name = "LOCAL=DEST")]
        put: Vec<String>,
        /// A profile (Wi-Fi, proxy, SSH keys, user, hostname) to turn into boot files.
        #[arg(long, value_name = "FILE")]
        profile: Option<PathBuf>,
        /// How to apply the profile; default: detect it from the image.
        #[arg(long, value_enum)]
        preset: Option<PresetArg>,
        /// Grow the last partition and its ext4 filesystem to fill the target.
        #[arg(long)]
        grow: bool,
        /// With --preset rootfs: the root partition's index, when the guess is wrong.
        #[arg(long, value_name = "N")]
        root_part: Option<u32>,
        /// Write every byte of the image.
        #[arg(long)]
        full: bool,
    },
}

/// Set just before the engine starts writing, so a stop can say whether the target changed.
static WRITE_STARTED: AtomicBool = AtomicBool::new(false);

fn main() -> ExitCode {
    match real_main() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e)
            if matches!(
                e.downcast_ref::<sdetch::Error>(),
                Some(sdetch::Error::Cancelled)
            ) =>
        {
            if WRITE_STARTED.load(Ordering::Relaxed) {
                errln!("stopped: the target is partly written");
            } else {
                errln!("stopped: nothing was written");
            }
            ExitCode::from(130)
        }
        Err(e) => {
            errln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn real_main() -> Result<()> {
    match Cli::parse().command {
        Command::Info { image, full } => info(&image, full),
        #[cfg(feature = "rpiboot")]
        Command::Rpiboot { disk } => rpiboot_command(disk.as_deref()),
        Command::List { all } => list(all),
        Command::Flash {
            image,
            disk,
            #[cfg(feature = "rpiboot")]
            rpiboot,
            allow_large,
            target_file,
            target_size,
            yes,
            skip_verify,
            put,
            profile,
            preset,
            grow,
            root_part,
            full,
        } => {
            let custom = Custom {
                put,
                profile,
                preset,
                root_part,
                grow,
            };
            #[cfg(not(feature = "rpiboot"))]
            let rpiboot = false;
            if rpiboot && target_file.is_some() {
                bail!("--rpiboot writes a board's eMMC and cannot be combined with --target-file");
            }
            match target_file {
                Some(target) => flash_file(
                    &image,
                    &target,
                    target_size,
                    yes,
                    !skip_verify,
                    full,
                    &custom,
                ),
                None => flash_disk(
                    &image,
                    disk,
                    rpiboot,
                    allow_large,
                    yes,
                    !skip_verify,
                    full,
                    &custom,
                ),
            }
        }
    }
}

fn job(image: &Path, full: bool, verify: bool, tail_wipe: bool) -> Result<Job> {
    Ok(Job {
        image: Image::open_with(image, &progress(), cancel_flag()?.as_ref())?,
        overlays: Vec::new(),
        logical_size: None,
        full,
        verify,
        tail_wipe,
    })
}

fn info(image: &Path, full: bool) -> Result<()> {
    let job = job(image, full, false, false)?;
    let prep = prepare(&job, job.image.size())?;
    print_plan(&job.image, &prep, &[]);
    Ok(())
}

fn type_text(t: &TypeId) -> String {
    match t {
        TypeId::Mbr(b) => format!("0x{b:02x}"),
        TypeId::Gpt(g) => g.iter().map(|b| format!("{b:02x}")).collect(),
    }
}

fn note_text(n: &Note) -> String {
    match n {
        Note::Full(r) => format!("written in full: {r:?}"),
        Note::Mismatched(n) => format!("{n} block group(s) did not check out, written in full"),
        Note::Replaced => "replaced".to_string(),
    }
}

fn print_plan(image: &Image, prep: &Prepared, custom: &[String]) {
    let name = image.path().file_name().map_or_else(
        || image.path().display().to_string(),
        |n| n.to_string_lossy().into(),
    );
    ui::step(format!(
        "{name}, {} bytes ({})",
        image.size(),
        ui::bytes(image.size())
    ));
    match image.layout() {
        Layout::Table(t) => outln!(
            "  layout: {}, {} partition(s)",
            match t.scheme {
                Scheme::Mbr => "MBR",
                Scheme::Gpt => "GPT",
            },
            t.partitions.len()
        ),
        Layout::Opaque(why) => outln!("  layout: opaque ({why:?}), written in full"),
    }
    for p in &prep.parts {
        let kind = match p.ext_block_size {
            Some(bs) => format!("ext2/3/4, {} KiB blocks", bs / 1024),
            None => "other".to_string(),
        };
        let note = p
            .note
            .as_ref()
            .map(|n| format!("  {}", note_text(n)))
            .unwrap_or_default();
        outln!(
            "  {}: type {}, {kind}, size {} bytes, written {} bytes{note}",
            p.partition.index,
            type_text(&p.partition.type_id),
            p.partition.range.len(),
            p.written,
        );
    }
    for line in custom {
        outln!("  {line}");
    }
    let total = prep.plan.bytes();
    let segs: &[Seg] = prep.plan.segs();
    outln!(
        "  total: {total} bytes ({}), {:.1}% of the image, {} segment(s)",
        ui::bytes(total),
        total as f64 * 100.0 / image.size() as f64,
        segs.len()
    );
}

/// Refuse anything that is not a regular file; create it when missing and extend it.
fn prepare_target(path: &Path, size: u64) -> Result<std::fs::File> {
    if path.starts_with("/dev") {
        bail!(
            "{} is a device path: this build only writes regular files",
            path.display()
        );
    }
    if let Ok(meta) = fs::metadata(path) {
        if !meta.is_file() {
            bail!("{} is not a regular file", path.display());
        }
        if fs::canonicalize(path).is_ok_and(|p| p.starts_with("/dev")) {
            bail!("{} points into /dev", path.display());
        }
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    // Checked on the open file, so a swap after the checks above changes nothing.
    let meta = file.metadata()?;
    if !meta.is_file() {
        bail!("{} is not a regular file", path.display());
    }
    if meta.size() < size {
        file.set_len(size)
            .with_context(|| format!("extending {}", path.display()))?;
    }
    Ok(file)
}

fn bar(total: u64, what: &str) -> ProgressBar {
    let pb = ProgressBar::new(total);
    pb.set_style(
        ProgressStyle::with_template(&format!(
            "  {what:<9} [{{bar:40}}] {{bytes}}/{{total_bytes}}  {{bytes_per_sec}}  eta {{eta}}"
        ))
        .expect("a valid template")
        .progress_chars("=> "),
    );
    pb.enable_steady_tick(Duration::from_millis(500));
    pb
}

fn flash_file(
    image: &Path,
    target: &Path,
    size: u64,
    yes: bool,
    verify: bool,
    full: bool,
    custom: &Custom,
) -> Result<()> {
    let file = prepare_target(target, size)?;
    let disk_size = file.metadata()?.len();
    let mut job = job(image, full, verify, true)?;
    let custom_lines = customize(&mut job, custom, disk_size)?;
    let prep = prepare(&job, disk_size)?;
    print_plan(&job.image, &prep, &custom_lines);
    if !verify {
        outln!("  verify: skipped (--skip-verify): a bad write will not be noticed");
    }
    // A regular file has no disk policy to pass.
    if !go_ahead(gate(true, yes))? {
        return Ok(());
    }
    set_uncached(&file);
    let report = run_with_progress(&job, &prep, &file)?;
    print_done(&report);
    Ok(())
}

/// `Write` goes on, `Ask` asks. `Refuse` is an error before this point.
fn go_ahead(g: Gate) -> Result<bool> {
    let yes = g == Gate::Write
        || (g == Gate::Ask
            && ui::confirm(
                "Everything on the target will be replaced. Write it?",
                false,
                cancel_flag()?.as_ref(),
            )
            .map_err(|_| sdetch::Error::Cancelled)?);
    if !yes {
        outln!("  nothing written");
    }
    Ok(yes)
}

/// The flag Ctrl-C sets; the handler is installed on first use.
fn cancel_flag() -> Result<Arc<AtomicBool>> {
    static FLAG: std::sync::OnceLock<Arc<AtomicBool>> = std::sync::OnceLock::new();
    if let Some(f) = FLAG.get() {
        return Ok(Arc::clone(f));
    }
    let flag = Arc::new(AtomicBool::new(false));
    let handler_flag = Arc::clone(&flag);
    ctrlc::set_handler(move || handler_flag.store(true, Ordering::Relaxed))
        .context("installing the Ctrl-C handler")?;
    Ok(Arc::clone(FLAG.get_or_init(|| flag)))
}

/// Draws one progress bar per phase from the engine's events.
fn progress() -> impl Fn(Event) + Sync {
    let current: Mutex<Option<ProgressBar>> = Mutex::new(None);
    move |e: Event| {
        let mut cur = current.lock().expect("the progress bar lock");
        match e {
            Event::Started { phase, total } => {
                let what = match phase {
                    Phase::Unpack => "unpacking",
                    Phase::Write => "writing",
                    Phase::Verify => "verifying",
                };
                *cur = Some(bar(total, what));
            }
            Event::Advanced { done, .. } => {
                if let Some(pb) = cur.as_ref() {
                    pb.set_position(done);
                }
            }
            Event::Finished {
                phase,
                bytes,
                elapsed,
            } => {
                if let Some(pb) = cur.take() {
                    pb.finish_and_clear();
                }
                let verb = match phase {
                    Phase::Unpack => "unpacked",
                    Phase::Write => "wrote",
                    Phase::Verify => "verified",
                };
                ui::ok(format!(
                    "{verb} {} in {} ({:.1} MB/s)",
                    ui::bytes(bytes),
                    ui::duration(elapsed),
                    bytes as f64 / elapsed.as_secs_f64().max(0.001) / 1e6
                ));
            }
        }
    }
}

fn run_with_progress(job: &Job, prep: &Prepared, file: &std::fs::File) -> Result<Report> {
    let cancel = cancel_flag()?;
    WRITE_STARTED.store(true, Ordering::Relaxed);
    Ok(run(job, prep, file, &progress(), cancel.as_ref())?)
}

fn print_done(report: &Report) {
    let elapsed = report.write_time + report.verify_time.unwrap_or_default();
    outln!(
        "  done: {} bytes written (tail wipe {} bytes), {}, {}",
        report.written,
        TAIL_WIPE,
        if report.verified {
            "verified"
        } else {
            "not verified (--skip-verify)"
        },
        ui::duration(elapsed)
    );
}

fn refusal_text(r: Refusal) -> &'static str {
    match r {
        Refusal::NotWhole => "not a whole disk",
        Refusal::System => "holds the running system",
        Refusal::Virtual => "a virtual disk",
        Refusal::ReadOnly => "read-only",
        Refusal::Internal => "an internal disk",
        Refusal::Bus => "neither USB nor SD",
        Refusal::BlockSize => "sectors are not 512 bytes",
        Refusal::TooSmall => "empty or smaller than the minimum",
        Refusal::TooLarge => "larger than the limit (see --allow-large)",
    }
}

fn bus_text(b: Bus) -> &'static str {
    match b {
        Bus::Usb => "USB",
        Bus::Sd => "SD",
        Bus::Other => "other",
    }
}

fn describe(d: &Disk) -> String {
    format!(
        "{}  {}  {}  {}",
        d.id,
        ui::bytes(d.facts.size),
        d.name,
        bus_text(d.facts.bus)
    )
}

fn list(all: bool) -> Result<()> {
    let disks = current().disks()?;
    let mut shown = 0;
    for d in &disks {
        match check(&d.facts, &Policy::DEFAULT) {
            Ok(()) => outln!("  {}", describe(d)),
            Err(r) if all => outln!("  {}  refused: {}", describe(d), refusal_text(r)),
            Err(_) => continue,
        }
        shown += 1;
    }
    if shown == 0 {
        outln!("no writable disk found");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn flash_disk(
    image: &Path,
    disk: Option<String>,
    rpiboot: bool,
    allow_large: bool,
    yes: bool,
    verify: bool,
    full: bool,
    custom: &Custom,
) -> Result<()> {
    let platform = current();
    let policy = if allow_large {
        Policy {
            max_size: u64::MAX,
            ..Policy::DEFAULT
        }
    } else {
        Policy::DEFAULT
    };
    // 1. Which disk.
    #[cfg(feature = "rpiboot")]
    let board = if rpiboot {
        Some(find_board(platform.as_ref(), disk.as_deref())?)
    } else {
        None
    };
    #[cfg(not(feature = "rpiboot"))]
    let board: Option<Disk> = None;
    let chosen = if let Some(d) = board {
        d
    } else {
        match disk {
            Some(id) => platform.disk(&id)?,
            None => {
                if pick(yes, false) == Pick::Refuse {
                    bail!("--yes needs --disk: it will not pick a disk for you");
                }
                let accepted: Vec<Disk> = platform
                    .disks()?
                    .into_iter()
                    .filter(|d| check(&d.facts, &policy).is_ok())
                    .collect();
                if accepted.is_empty() {
                    bail!("no writable disk found");
                }
                let lines: Vec<String> = accepted.iter().map(describe).collect();
                let picked = ui::choose(
                    "Write to which disk?",
                    &lines,
                    None,
                    cancel_flag()?.as_ref(),
                )
                .map_err(|_| sdetch::Error::Cancelled)?;
                match picked {
                    Some(i) => accepted[i].clone(),
                    None => bail!("no disk chosen"),
                }
            }
        }
    };
    // 2. The policy.
    let verdict = check(&chosen.facts, &policy);
    let g = gate(verdict.is_ok(), yes);
    if let Err(reason) = verdict {
        return Err(sdetch::Error::Refused {
            disk: chosen.id.clone(),
            reason,
        }
        .into());
    }
    // 3. The plan.
    let mut job = job(image, full, verify, true)?;
    let custom_lines = customize(&mut job, custom, chosen.facts.size)?;
    let prep = prepare(&job, chosen.facts.size)?;
    print_plan(&job.image, &prep, &custom_lines);
    if !verify {
        outln!("  verify: skipped (--skip-verify): a bad write will not be noticed");
    }
    outln!("  target: {}", describe(&chosen));
    // 4. Confirmation.
    if !go_ahead(g)? {
        return Ok(());
    }
    // 5. The disk must still be the one that was shown.
    let again = platform.disk(&chosen.id)?;
    if again.facts != chosen.facts || again.name != chosen.name {
        bail!("the disk changed");
    }
    // 6. Write it.
    platform.unmount(&chosen)?;
    outln!(
        "  macOS asks for Touch ID or your password to open {}.",
        chosen.raw_node()
    );
    let file = platform.open_rw(&chosen)?;
    set_uncached(&file);
    let report = run_with_progress(&job, &prep, &file)?;
    drop(file);
    platform.eject(&chosen)?;
    ui::ok(format!("ejected {}", chosen.node()));
    // 7. The result.
    print_done(&report);
    if rpiboot {
        outln!("  set the board back to eMMC boot and power-cycle it");
    }
    Ok(())
}

/// The customizing options of `flash`.
struct Custom {
    put: Vec<String>,
    profile: Option<PathBuf>,
    preset: Option<PresetArg>,
    root_part: Option<u32>,
    grow: bool,
}

/// Turn `--profile` and `--put` into overlays: the boot partition for files and the
/// cloud-init preset, the root partition for the rootfs preset. Returns the lines the plan
/// shows: paths and sizes, warnings; never a file's contents.
fn customize(job: &mut Job, c: &Custom, disk_size: u64) -> Result<Vec<String>> {
    if c.profile.is_none() && c.preset.is_some() {
        bail!("--preset needs --profile");
    }
    let rootfs_preset = matches!(c.preset, Some(PresetArg::Rootfs));
    if c.root_part.is_some() && !rootfs_preset {
        bail!("--root-part needs --preset rootfs");
    }
    let mut puts = Vec::new();
    for spec in &c.put {
        let (local, dest) = spec
            .rsplit_once('=')
            .with_context(|| format!("--put {spec:?}: expected LOCAL=DEST"))?;
        let path = BootPath::parse(dest)
            .map_err(|e| anyhow::anyhow!("--put destination {dest:?}: {e:?}"))?;
        let data = fs::read(local).with_context(|| format!("reading {local}"))?;
        puts.push((path, data));
    }
    let profile = match &c.profile {
        Some(file) => {
            let text =
                fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
            Some(Profile::parse(&text)?)
        }
        None => None,
    };
    let mut lines = Vec::new();

    // The root filesystem copy edited by the rootfs preset, and its partition index.
    let mut root_copy: Option<PartFile> = None;
    if let (true, Some(profile)) = (rootfs_preset, &profile) {
        lines.push("the rootfs preset is experimental".to_string());
        let root = rootfs::root_partition(&job.image, c.root_part)?;
        let part = PartFile::extract(&job.image, &root)?;
        let applied = rootfs::apply(profile, &part)?;
        for f in &applied.files {
            lines.push(format!("root filesystem (partition {}): {f}", root.index));
        }
        for w in &applied.warnings {
            lines.push(format!("warning: {w}"));
        }
        root_copy = Some(part);
    }
    if c.grow {
        let last = grow::last_partition(&job.image)?;
        let mut part = match root_copy.take() {
            Some(p) if p.partition().index == last.index => p,
            other => {
                if let Some(p) = other {
                    job.overlays.push(p.into_overlay()?);
                }
                PartFile::extract(&job.image, &last)?
            }
        };
        let edited = rootfs_preset && part.partition().index == last.index && profile.is_some();
        match grow::grow(&job.image, &mut part, disk_size)? {
            Some(g) => {
                job.overlays.push(g.head);
                job.overlays.push(part.into_overlay()?);
                job.logical_size = Some(g.logical_size);
                lines.push(format!(
                    "last partition grown from {} to {}",
                    ui::bytes(g.old_len),
                    ui::bytes(g.new_len)
                ));
            }
            None => {
                lines.push("the last partition already fills the target".to_string());
                if edited {
                    job.overlays.push(part.into_overlay()?);
                }
            }
        }
    } else if let Some(part) = root_copy.take() {
        job.overlays.push(part.into_overlay()?);
    }

    let cloud_init_profile = profile.as_ref().filter(|_| !rootfs_preset);
    if cloud_init_profile.is_none() && puts.is_empty() {
        return Ok(lines);
    }
    let mut boot = BootFs::open(&job.image)?;
    let mut ops: Vec<Op> = Vec::new();
    if let Some(profile) = cloud_init_profile {
        let preset = match c.preset.unwrap_or(PresetArg::Auto) {
            PresetArg::CloudInit => Preset::CloudInit,
            PresetArg::Rootfs => Preset::Rootfs,
            PresetArg::RpiFirstrun => Preset::RpiFirstrun,
            PresetArg::Auto => preset::detect(&mut boot)?.context(
                "this image has no cloud-init files on its boot partition; name a preset with --preset",
            )?,
        };
        if preset == Preset::CloudInit {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let has_cmdline = boot
                .exists(&BootPath::parse("cmdline.txt").map_err(|e| anyhow::anyhow!("{e:?}"))?)?;
            ops.extend(cloud_init::ops(
                profile,
                &format!("sdetch-{secs}"),
                has_cmdline,
            )?);
        } else if preset == Preset::RpiFirstrun {
            let has_cmdline = boot
                .exists(&BootPath::parse("cmdline.txt").map_err(|e| anyhow::anyhow!("{e:?}"))?)?;
            ops.extend(rpi_firstrun::ops(profile, has_cmdline)?);
        }
    }
    for (path, data) in puts {
        ops.push(Op::Put { path, data });
    }
    // The last Put of each path is what lands on the partition.
    let mut shown: Vec<(String, usize)> = Vec::new();
    for op in ops.iter().rev() {
        if let Op::Put { path, data } = op {
            if !shown.iter().any(|(p, _)| p == path.as_str()) {
                shown.push((path.as_str().to_owned(), data.len()));
            }
        }
    }
    shown.reverse();
    boot.apply(&ops)?;
    job.overlays.push(boot.into_overlay());
    lines.extend(
        shown
            .into_iter()
            .map(|(path, size)| format!("boot partition: {path} ({size} bytes)")),
    );
    Ok(lines)
}

/// Name the Raspberry Pi mass-storage firmware gives the disk.
#[cfg(feature = "rpiboot")]
const BOARD_NAME: &str = "RPi-MSD";

/// Find the board's eMMC: `--disk`, one already exposed, or boot one that waits in USB boot
/// mode.
#[cfg(feature = "rpiboot")]
fn find_board(platform: &dyn sdetch::platform::Platform, disk: Option<&str>) -> Result<Disk> {
    let log = |m: &str| outln!("  [board] {m}");
    let chosen = if let Some(id) = disk {
        platform.disk(id)?
    } else {
        let existing: Vec<Disk> = platform
            .disks()?
            .into_iter()
            .filter(|d| d.name.starts_with(BOARD_NAME))
            .collect();
        match existing.as_slice() {
            [one] => {
                log(&format!(
                    "eMMC already in mass-storage mode: {}",
                    describe(one)
                ));
                one.clone()
            }
            [] => boot_and_wait(platform, &log)?,
            several => bail!(
                "several Raspberry Pi eMMCs are attached ({}); pass --disk",
                several
                    .iter()
                    .map(|d| d.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    };
    check(&chosen.facts, &Policy::DEFAULT).map_err(|reason| sdetch::Error::Refused {
        disk: chosen.id.clone(),
        reason,
    })?;
    if !chosen.name.starts_with(BOARD_NAME) {
        bail!(
            "{} is not a Raspberry Pi in USB mass-storage mode (it reports {:?})",
            chosen.id,
            chosen.name
        );
    }
    log(&format!("eMMC ready: {}", describe(&chosen)));
    Ok(chosen)
}

/// Boot the board into mass-storage mode and wait for the disk that appears.
#[cfg(feature = "rpiboot")]
fn boot_and_wait(platform: &dyn sdetch::platform::Platform, log: &dyn Fn(&str)) -> Result<Disk> {
    let before: Vec<String> = platform.disks()?.into_iter().map(|d| d.id).collect();
    sdetch::rpiboot::boot_to_mass_storage(None, log)?;
    log("mass-storage firmware started, waiting for the eMMC to appear");
    let start = std::time::Instant::now();
    loop {
        let new: Vec<Disk> = platform
            .disks()?
            .into_iter()
            .filter(|d| !before.contains(&d.id))
            .collect();
        match new.as_slice() {
            [] => {}
            [one] => {
                // Give the system a moment to finish probing the partitions.
                std::thread::sleep(Duration::from_secs(2));
                return Ok(platform.disk(&one.id)?);
            }
            several => bail!(
                "several new disks appeared ({}); unplug the others or pass --disk",
                several
                    .iter()
                    .map(|d| d.id.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
        if start.elapsed() > Duration::from_secs(90) {
            bail!("no new disk appeared within 90 s after the USB boot");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(feature = "rpiboot")]
fn rpiboot_command(disk: Option<&str>) -> Result<()> {
    let platform = current();
    let d = find_board(platform.as_ref(), disk)?;
    outln!("  {}", describe(&d));
    outln!("  nothing was written");
    Ok(())
}
