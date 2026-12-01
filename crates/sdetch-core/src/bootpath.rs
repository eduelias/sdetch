//! Paths that may be created on a boot partition: relative, plain ASCII, no tricks.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootPath(String);

#[derive(Debug, PartialEq, Eq)]
pub enum PathError {
    Empty,
    TooLong,
    BadComponent,
    BadCharacter,
}

impl BootPath {
    /// Removes one leading `/`, then accepts what [`check_bytes`] accepts.
    pub fn parse(s: &str) -> Result<BootPath, PathError> {
        let s = s.strip_prefix('/').unwrap_or(s);
        check_bytes(s.as_bytes())?;
        Ok(BootPath(s.to_owned()))
    }

    /// No leading slash, `/` separated.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

fn bad_component(c: &[u8]) -> bool {
    c.is_empty() || c == b"." || c == b".." || matches!(c.last(), Some(b' ' | b'.'))
}

pub fn check_bytes(s: &[u8]) -> Result<(), PathError> {
    if s.is_empty() {
        return Err(PathError::Empty);
    }
    if s.len() > 255 {
        return Err(PathError::TooLong);
    }
    if s.iter()
        .any(|b| !(0x20..=0x7E).contains(b) || b"\\:*?\"<>|".contains(b))
    {
        return Err(PathError::BadCharacter);
    }
    if s.split(|b| *b == b'/').any(bad_component) {
        return Err(PathError::BadComponent);
    }
    Ok(())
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

    #[test]
    fn accepts() {
        assert_eq!(
            BootPath::parse("config.txt").unwrap().as_str(),
            "config.txt"
        );
        assert_eq!(BootPath::parse("/user-data").unwrap().as_str(), "user-data");
        let p = BootPath::parse("overlays/x.dtbo").unwrap();
        assert_eq!(p.components().collect::<Vec<_>>(), ["overlays", "x.dtbo"]);
    }

    #[test]
    fn rejects() {
        assert_eq!(BootPath::parse(""), Err(PathError::Empty));
        assert_eq!(BootPath::parse("/"), Err(PathError::Empty));
        assert_eq!(BootPath::parse("a//b"), Err(PathError::BadComponent));
        assert_eq!(BootPath::parse("../x"), Err(PathError::BadComponent));
        assert_eq!(BootPath::parse("a/.."), Err(PathError::BadComponent));
        assert_eq!(BootPath::parse("x."), Err(PathError::BadComponent));
        assert_eq!(BootPath::parse("a\\b"), Err(PathError::BadCharacter));
        assert_eq!(BootPath::parse("a:b"), Err(PathError::BadCharacter));
        assert_eq!(BootPath::parse("é"), Err(PathError::BadCharacter));
        assert_eq!(BootPath::parse(&"a".repeat(256)), Err(PathError::TooLong));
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
    #[kani::unwind(12)]
    fn check_bootpath() {
        let bytes: [u8; 8] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 8);
        let s = &bytes[..len];
        let ok = check_bytes(s).is_ok();
        if ok {
            assert!(!s.contains(&b'\\'));
            assert!(s.iter().all(|b| *b >= 0x20));
            assert!(s.split(|b| *b == b'/').all(|c| c != b".."));
        }
        kani::cover!(ok && s.contains(&b'/'));
    }
}
