//! Which disk may be written, and how the grant helper's configuration lines read.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    Usb,
    Sd,
    Other,
}

/// What the operating system reported. `None` = the key was missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct RawFacts<'a> {
    pub internal: Option<bool>,
    pub whole: Option<bool>,
    pub removable: Option<bool>,
    pub writable: Option<bool>,
    pub virtual_disk: Option<bool>,
    pub bus: Option<&'a str>,
    pub size: Option<u64>,
    pub block_size: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskFacts {
    pub internal: bool,
    pub whole: bool,
    pub removable: bool,
    pub writable: bool,
    pub virtual_disk: bool,
    pub system: bool,
    pub bus: Bus,
    pub size: u64,
    pub block_size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub min_size: u64,
    pub max_size: u64,
}

impl Policy {
    pub const DEFAULT: Policy = Policy {
        min_size: 0,
        max_size: 256_000_000_000,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NotWhole,
    System,
    Virtual,
    ReadOnly,
    Internal,
    Bus,
    BlockSize,
    TooSmall,
    TooLarge,
}

/// A missing key takes the value that makes `check` refuse.
pub fn facts(raw: &RawFacts, system: bool) -> DiskFacts {
    DiskFacts {
        internal: raw.internal.unwrap_or(true),
        whole: raw.whole.unwrap_or(false),
        removable: raw.removable.unwrap_or(false),
        writable: raw.writable.unwrap_or(false),
        virtual_disk: raw.virtual_disk.unwrap_or(true),
        system,
        bus: match raw.bus {
            Some("USB") => Bus::Usb,
            Some("Secure Digital") => Bus::Sd,
            _ => Bus::Other,
        },
        size: raw.size.unwrap_or(0),
        block_size: raw.block_size.unwrap_or(0),
    }
}

/// The first refusal, in the order of the enum. The one internal disk accepted is the
/// removable Secure Digital disk of a laptop's built-in card reader.
pub fn check(d: &DiskFacts, p: &Policy) -> Result<(), Refusal> {
    if !d.whole {
        Err(Refusal::NotWhole)
    } else if d.system {
        Err(Refusal::System)
    } else if d.virtual_disk {
        Err(Refusal::Virtual)
    } else if !d.writable {
        Err(Refusal::ReadOnly)
    } else if d.internal && !(d.bus == Bus::Sd && d.removable) {
        Err(Refusal::Internal)
    } else if d.bus == Bus::Other {
        Err(Refusal::Bus)
    } else if d.block_size != 512 {
        Err(Refusal::BlockSize)
    } else if d.size < p.min_size || d.size == 0 {
        Err(Refusal::TooSmall)
    } else if d.size > p.max_size {
        Err(Refusal::TooLarge)
    } else {
        Ok(())
    }
}

/// `disk` followed by one to three ASCII digits.
pub fn valid_disk_name(name: &[u8]) -> bool {
    name.strip_prefix(b"disk")
        .is_some_and(|d| (1..=3).contains(&d.len()) && d.iter().all(u8::is_ascii_digit))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfItem<'a> {
    Blank,
    MinSize(u64),
    MaxSize(u64),
    NamePrefix(&'a [u8]),
}

/// One to twenty ASCII digits that fit a `u64`.
fn number(s: &[u8]) -> Option<u64> {
    if !(1..=20).contains(&s.len()) {
        return None;
    }
    s.iter().try_fold(0u64, |acc, b| {
        if !b.is_ascii_digit() {
            return None;
        }
        acc.checked_mul(10)?
            .checked_add(u64::from(b.wrapping_sub(b'0')))
    })
}

fn prefix_byte(b: &u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_' | b'.')
}

/// One line of the grant helper's configuration, without its newline.
pub fn parse_conf_line(line: &[u8]) -> Option<ConfItem<'_>> {
    if line.iter().all(|b| *b == b' ') || line.first() == Some(&b'#') {
        return Some(ConfItem::Blank);
    }
    if let Some(n) = line.strip_prefix(b"min_size=") {
        return number(n).map(ConfItem::MinSize);
    }
    if let Some(n) = line.strip_prefix(b"max_size=") {
        return number(n).map(ConfItem::MaxSize);
    }
    if let Some(s) = line.strip_prefix(b"name_prefix=") {
        return ((1..=64).contains(&s.len()) && s.iter().all(prefix_byte))
            .then_some(ConfItem::NamePrefix(s));
    }
    None
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn good() -> DiskFacts {
        DiskFacts {
            internal: false,
            whole: true,
            removable: true,
            writable: true,
            virtual_disk: false,
            system: false,
            bus: Bus::Usb,
            size: 32_000_000_000,
            block_size: 512,
        }
    }

    fn refused(f: impl FnOnce(&mut DiskFacts)) -> Result<(), Refusal> {
        let mut d = good();
        f(&mut d);
        check(&d, &Policy::DEFAULT)
    }

    #[test]
    fn accepted_disk() {
        assert_eq!(check(&good(), &Policy::DEFAULT), Ok(()));
    }

    #[test]
    fn each_refusal() {
        assert_eq!(refused(|d| d.whole = false), Err(Refusal::NotWhole));
        assert_eq!(refused(|d| d.system = true), Err(Refusal::System));
        assert_eq!(refused(|d| d.virtual_disk = true), Err(Refusal::Virtual));
        assert_eq!(refused(|d| d.writable = false), Err(Refusal::ReadOnly));
        assert_eq!(refused(|d| d.internal = true), Err(Refusal::Internal));
        assert_eq!(refused(|d| d.bus = Bus::Other), Err(Refusal::Bus));
        assert_eq!(refused(|d| d.block_size = 4096), Err(Refusal::BlockSize));
        assert_eq!(refused(|d| d.size = 0), Err(Refusal::TooSmall));
        assert_eq!(
            refused(|d| d.size = 256_000_000_001),
            Err(Refusal::TooLarge)
        );
        let p = Policy {
            min_size: 1 << 30,
            max_size: u64::MAX,
        };
        let small = DiskFacts {
            size: 1000,
            ..good()
        };
        assert_eq!(check(&small, &p), Err(Refusal::TooSmall));
    }

    #[test]
    fn builtin_card_reader_is_accepted() {
        assert_eq!(
            refused(|d| {
                d.internal = true;
                d.bus = Bus::Sd;
                d.removable = true;
            }),
            Ok(())
        );
        assert_eq!(
            refused(|d| {
                d.internal = true;
                d.bus = Bus::Sd;
                d.removable = false;
            }),
            Err(Refusal::Internal)
        );
    }

    #[test]
    fn facts_bus_names() {
        let raw = |bus| RawFacts {
            bus: Some(bus),
            ..RawFacts::default()
        };
        assert_eq!(facts(&raw("USB"), false).bus, Bus::Usb);
        assert_eq!(facts(&raw("Secure Digital"), false).bus, Bus::Sd);
        assert_eq!(facts(&raw("SATA"), false).bus, Bus::Other);
    }

    #[test]
    fn disk_names() {
        assert!(valid_disk_name(b"disk4"));
        assert!(valid_disk_name(b"disk123"));
        assert!(!valid_disk_name(b"disk"));
        assert!(!valid_disk_name(b"disk1234"));
        assert!(!valid_disk_name(b"disk4s1"));
        assert!(!valid_disk_name(b"rdisk4"));
    }

    #[test]
    fn conf_lines() {
        assert_eq!(
            parse_conf_line(b"max_size=64000000000"),
            Some(ConfItem::MaxSize(64_000_000_000))
        );
        assert_eq!(
            parse_conf_line(b"name_prefix=RPi-MSD"),
            Some(ConfItem::NamePrefix(b"RPi-MSD"))
        );
        assert_eq!(parse_conf_line(b"min_size=5"), Some(ConfItem::MinSize(5)));
        assert_eq!(parse_conf_line(b"# note"), Some(ConfItem::Blank));
        assert_eq!(parse_conf_line(b""), Some(ConfItem::Blank));
        assert_eq!(parse_conf_line(b"   "), Some(ConfItem::Blank));
        assert_eq!(parse_conf_line(b"max_size = 5"), None);
        assert_eq!(parse_conf_line(b"max_size="), None);
        assert_eq!(parse_conf_line(b"unknown=1"), None);
        assert_eq!(parse_conf_line(b"name_prefix=a/b"), None);
        assert_eq!(parse_conf_line(b"max_size=18446744073709551616"), None);
    }
}

#[cfg(kani)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn check_policy_exact() {
        let bus = match kani::any::<u8>() % 3 {
            0 => Bus::Usb,
            1 => Bus::Sd,
            _ => Bus::Other,
        };
        let d = DiskFacts {
            internal: kani::any(),
            whole: kani::any(),
            removable: kani::any(),
            writable: kani::any(),
            virtual_disk: kani::any(),
            system: kani::any(),
            bus,
            size: kani::any(),
            block_size: kani::any(),
        };
        let p = Policy {
            min_size: kani::any(),
            max_size: kani::any(),
        };
        let want = d.whole
            && !d.system
            && !d.virtual_disk
            && d.writable
            && (!d.internal || (d.bus == Bus::Sd && d.removable))
            && d.bus != Bus::Other
            && d.block_size == 512
            && d.size > 0
            && p.min_size <= d.size
            && d.size <= p.max_size;
        let ok = check(&d, &p).is_ok();
        assert_eq!(ok, want);
        kani::cover!(ok && d.internal);
    }

    #[kani::proof]
    fn check_facts_fail_safe() {
        let p = Policy {
            min_size: kani::any(),
            max_size: kani::any(),
        };
        let raw = RawFacts::default();
        assert!(check(&facts(&raw, false), &p).is_err());
        kani::cover!(true);
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn check_valid_disk_name() {
        let bytes: [u8; 8] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 8);
        let name = &bytes[..len];
        let ok = valid_disk_name(name);
        if ok {
            assert!((5..=7).contains(&len));
            assert!(&name[..4] == b"disk");
            assert!(name[4..].iter().all(|b| b.is_ascii_digit()));
        }
        kani::cover!(ok && len == 7);
    }

    #[kani::proof]
    #[kani::unwind(26)]
    fn check_conf_line() {
        let bytes: [u8; 24] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 24);
        let item = parse_conf_line(&bytes[..len]);
        if let Some(ConfItem::NamePrefix(s)) = &item {
            assert!(1 <= s.len() && s.len() <= 64);
        }
        kani::cover!(matches!(item, Some(ConfItem::MaxSize(_))));
    }
}
