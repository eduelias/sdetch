//! Terminal prompts and status lines. `choose` is for the disk picker of a later phase.
#![allow(dead_code)]

use std::io::{BufRead, Write};

pub fn ok(msg: impl AsRef<str>) {
    println!("  \u{2713} {}", msg.as_ref());
}

pub fn warn(msg: impl AsRef<str>) {
    println!("  ! {}", msg.as_ref());
}

pub fn fail(msg: impl AsRef<str>) {
    println!("  \u{2717} {}", msg.as_ref());
}

pub fn step(msg: impl AsRef<str>) {
    println!("\n==> {}", msg.as_ref());
}

pub fn ask(prompt: &str) -> String {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut s = String::new();
    let _ = std::io::stdin().lock().read_line(&mut s);
    s.trim().to_string()
}

/// Yes/no question; empty answer takes `default`.
pub fn confirm(prompt: &str, default: bool) -> bool {
    let hint = if default { "[Y/n]" } else { "[y/N]" };
    let a = ask(&format!("{prompt} {hint} ")).to_lowercase();
    if a.is_empty() {
        default
    } else {
        a == "y" || a == "yes"
    }
}

/// Pick one of `items` by number; `None` when the user enters nothing.
pub fn choose(prompt: &str, items: &[String], default: Option<usize>) -> Option<usize> {
    for (i, it) in items.iter().enumerate() {
        println!("  {}) {}", i + 1, it);
    }
    loop {
        let d = default.map(|d| format!(" [{}]", d + 1)).unwrap_or_default();
        let a = ask(&format!("{prompt}{d}: "));
        if a.is_empty() {
            return default;
        }
        if let Ok(n) = a.parse::<usize>() {
            if n >= 1 && n <= items.len() {
                return Some(n - 1);
            }
        }
        println!("  enter a number from 1 to {}", items.len());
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
