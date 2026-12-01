//! Whether `flash` asks before it writes. Model: `pick`, `gate` and `flashDecision` in
//! `proofs/Sdetch/Model.lean`.

/// How `flash` gets its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Named,
    Prompt,
    Refuse,
}

/// What `flash` does with a target once the disk policy has judged it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Refuse,
    Ask,
    Write,
}

/// `yes` is the `-y` flag; `named` says the command line fixed the target. `-y` never picks
/// a target by itself.
pub const fn pick(yes: bool, named: bool) -> Pick {
    if named {
        Pick::Named
    } else if yes {
        Pick::Refuse
    } else {
        Pick::Prompt
    }
}

/// `policy_ok` says the disk policy accepted the target.
pub const fn gate(policy_ok: bool, yes: bool) -> Gate {
    if !policy_ok {
        Gate::Refuse
    } else if yes {
        Gate::Write
    } else {
        Gate::Ask
    }
}

/// `pick`, then `gate`: the two steps in the order `flash` runs them.
pub const fn decision(policy_ok: bool, yes: bool, named: bool) -> Gate {
    match pick(yes, named) {
        Pick::Refuse => Gate::Refuse,
        Pick::Named | Pick::Prompt => gate(policy_ok, yes),
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[kani::proof]
    fn check_pick() {
        let (yes, named): (bool, bool) = kani::any();
        let p = pick(yes, named);
        assert_eq!(p == Pick::Named, named);
        assert_eq!(p == Pick::Refuse, yes && !named);
        kani::cover!(p == Pick::Prompt);
    }

    #[kani::proof]
    fn check_gate() {
        let (policy_ok, yes): (bool, bool) = kani::any();
        let g = gate(policy_ok, yes);
        assert_eq!(g == Gate::Write, policy_ok && yes);
        assert!(policy_ok || g == Gate::Refuse);
        kani::cover!(g == Gate::Ask);
    }

    #[kani::proof]
    fn check_decision() {
        let (policy_ok, yes, named): (bool, bool, bool) = kani::any();
        let g = decision(policy_ok, yes, named);
        assert_eq!(g == Gate::Write, policy_ok && yes && named);
        assert!(policy_ok || g == Gate::Refuse);
        assert_eq!(g == Gate::Ask, policy_ok && !yes);
        kani::cover!(g == Gate::Write);
        kani::cover!(g == Gate::Ask);
        kani::cover!(g == Gate::Refuse);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_of_the_model() {
        assert_eq!(decision(true, true, true), Gate::Write);
        assert_eq!(decision(true, true, false), Gate::Refuse);
        assert_eq!(decision(true, false, true), Gate::Ask);
        assert_eq!(decision(true, false, false), Gate::Ask);
        assert_eq!(decision(false, true, true), Gate::Refuse);
        assert_eq!(decision(false, false, false), Gate::Refuse);
    }
}
