//! What a flash reports when it ends. Model: `outcome` in `proofs/Sdetch/Model.lean`.

/// The result of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Failed,
    Written,
    Verified,
}

/// `skip_verify` is the `--skip-verify` flag; `write_ok` says every write succeeded;
/// `readback_ok` says every chunk read back equal to what was written.
pub const fn outcome(skip_verify: bool, write_ok: bool, readback_ok: bool) -> Outcome {
    if !write_ok {
        Outcome::Failed
    } else if skip_verify {
        Outcome::Written
    } else if readback_ok {
        Outcome::Verified
    } else {
        Outcome::Failed
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn check_outcome() {
        let (skip_verify, write_ok, readback_ok): (bool, bool, bool) = kani::any();
        let o = outcome(skip_verify, write_ok, readback_ok);
        assert_eq!(
            o == Outcome::Verified,
            !skip_verify && write_ok && readback_ok
        );
        assert_eq!(o == Outcome::Written, skip_verify && write_ok);
        assert!(write_ok || o == Outcome::Failed);
        kani::cover!(o == Outcome::Verified);
        kani::cover!(o == Outcome::Written);
        kani::cover!(o == Outcome::Failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_of_the_model() {
        assert_eq!(outcome(false, true, true), Outcome::Verified);
        assert_eq!(outcome(false, true, false), Outcome::Failed);
        assert_eq!(outcome(true, true, true), Outcome::Written);
        assert_eq!(outcome(true, true, false), Outcome::Written);
        assert_eq!(outcome(true, false, true), Outcome::Failed);
        assert_eq!(outcome(false, false, true), Outcome::Failed);
    }
}
