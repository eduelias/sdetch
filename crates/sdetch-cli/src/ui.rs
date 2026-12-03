//! Terminal prompts and status lines. `choose` is for the disk picker of a later phase.
#![allow(dead_code)]

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

/// Write to standard output and flush, ignoring every error: a closed pipe must never
/// stop the program, least of all a flash halfway.
pub fn out(args: std::fmt::Arguments) {
    let mut o = std::io::stdout().lock();
    let _ = o.write_fmt(args);
    let _ = o.flush();
}

/// The same for standard error.
pub fn err(args: std::fmt::Arguments) {
    let mut e = std::io::stderr().lock();
    let _ = e.write_fmt(args);
    let _ = e.flush();
}

macro_rules! out {
    ($($t:tt)*) => { $crate::ui::out(format_args!($($t)*)) };
}

macro_rules! outln {
    () => { $crate::ui::out(format_args!("\n")) };
    ($($t:tt)*) => { $crate::ui::out(format_args!("{}\n", format_args!($($t)*))) };
}

macro_rules! errln {
    ($($t:tt)*) => { $crate::ui::err(format_args!("{}\n", format_args!($($t)*))) };
}

/// Ctrl-C at a prompt.
#[derive(Debug)]
pub struct Interrupted;

pub fn ok(msg: impl AsRef<str>) {
    outln!("  \u{2713} {}", msg.as_ref());
}

pub fn warn(msg: impl AsRef<str>) {
    outln!("  ! {}", msg.as_ref());
}

pub fn fail(msg: impl AsRef<str>) {
    outln!("  \u{2717} {}", msg.as_ref());
}

pub fn step(msg: impl AsRef<str>) {
    outln!("\n==> {}", msg.as_ref());
}

/// One line from standard input, or `None` when `cancel` is set (Ctrl-C) or the input is
/// closed. The line is read on its own thread so that Ctrl-C does not wait for Enter.
pub fn ask(prompt: &str, cancel: &AtomicBool) -> Option<String> {
    out!("{prompt}");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let line = match std::io::stdin().lock().read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim().to_string()),
        };
        let _ = tx.send(line);
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            outln!();
            return None;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => return line,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// Yes/no question; empty answer takes `default`.
/// A closed input answers `default`; Ctrl-C is `Interrupted`.
pub fn confirm(prompt: &str, default: bool, cancel: &AtomicBool) -> Result<bool, Interrupted> {
    let hint = if default { "[Y/n]" } else { "[y/N]" };
    let Some(a) = ask(&format!("{prompt} {hint} "), cancel) else {
        return if cancel.load(Ordering::Relaxed) {
            Err(Interrupted)
        } else {
            Ok(default)
        };
    };
    let a = a.to_lowercase();
    Ok(if a.is_empty() {
        default
    } else {
        a == "y" || a == "yes"
    })
}

/// Pick one of `items` by number; `None` when the user enters nothing.
pub fn choose(
    prompt: &str,
    items: &[String],
    default: Option<usize>,
    cancel: &AtomicBool,
) -> Result<Option<usize>, Interrupted> {
    for (i, it) in items.iter().enumerate() {
        outln!("  {}) {}", i + 1, it);
    }
    loop {
        let d = default.map(|d| format!(" [{}]", d + 1)).unwrap_or_default();
        let Some(a) = ask(&format!("{prompt}{d}: "), cancel) else {
            return if cancel.load(Ordering::Relaxed) {
                Err(Interrupted)
            } else {
                Ok(default)
            };
        };
        if a.is_empty() {
            return Ok(default);
        }
        if let Ok(n) = a.parse::<usize>() {
            if n >= 1 && n <= items.len() {
                return Ok(Some(n - 1));
            }
        }
        outln!("  enter a number from 1 to {}", items.len());
    }
}

pub fn bytes(n: u64) -> String {
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.2} GB", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.1} MB", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.1} kB", n / 1e3)
    } else {
        format!("{n} B")
    }
}

pub fn duration(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}h{:02}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}
