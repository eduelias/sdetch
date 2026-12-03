# Specs

The implementation was done from these specs, one phase at a time, by AI coding agents. All
phases are done; the specs stay as the record of the contract each part was built to, and
new work starts with a new spec. Read [00-ground-rules.md](00-ground-rules.md) first.

Several specs carry a `PORT:` line and describe their contract as "the port source, with
these changes". The project grew out of an earlier private tool by the same author, and
those phases were written as changes relative to it. That tool is not public: for those
phases the code in this repository is the reference.

The "Suggested model" column records which class of model each phase was given.

| Phase | Spec | Needs | Evidence | Suggested model | Status |
|---|---|---|---|---|---|
| P00 | [Scaffold](P00-scaffold.md) | none | tested | Sonnet | done |
| P01 | [Ranges](P01-ranges.md) | P00 | proved, checked | Opus | done |
| P02 | [Partition tables](P02-partition-tables.md) | P01 | checked | Sonnet | done |
| P03 | [ext4 used blocks](P03-ext4.md) | P01, P02 | proved, checked, tested | Opus | done |
| P04 | [Plan and plan check](P04-plan.md) | P01, P02 | proved, checked | Opus | done |
| P05 | [Lean oracle](P05-oracle.md) | P03, P04 | tested | Sonnet | done |
| P06 | [Disk policy and boot paths](P06-policy.md) | P00 | checked | Sonnet | done |
| P07 | [Engine and file targets](P07-engine.md) | P03, P04 | tested | Sonnet | done |
| P08 | [macOS disks](P08-macos.md) | P06, P07 | tested, human | Sonnet | done |
| P09 | [Grant helper](P09-grant-helper.md) | P08 | checked, tested, human | Opus | done |
| P10 | [Boot files and cloud-init](P10-boot-files.md) | P06, P07 | tested, human | Sonnet | done |
| P11 | [Root filesystem preset](P11-rootfs.md) | P10 | tested, human | Opus | done |
| P12 | [Grow](P12-grow.md) | P11 | tested | Sonnet | done |
| P13 | [Raspberry Pi USB boot](P13-rpiboot.md) | P08 | tested, human | Sonnet | done |
| P14 | [Compressed images](P14-compressed.md) | P07 | tested | Sonnet | done |
| P15 | [Raspberry Pi first-run preset](P15-rpi-firstrun.md) | P10 | tested, human | Sonnet | done |
| P16 | [`-y` and the confirmation decision](P16-confirm.md) | P05, P08 | proved, checked, tested | Fable | done |
| P17 | [`--skip-verify` and the reported outcome](P17-skip-verify.md) | P05, P07 | proved, checked, tested | Fable | done |
| P18 | [Closed output and Ctrl-C in the CLI](P18-cli-output-and-interrupt.md) | P07, P16 | tested | Opus | done |

The Lean statements are in [`proofs/Sdetch/Statements.lean`](../../proofs/Sdetch/Statements.lean).
Which phase proves which:

| Phase | Statements |
|---|---|
| P01 | `coversAll_sound`, `disjointFrom_sound`, `normalize_covers`, `normalize_canonical`, `normalize_within`, `subtract_exact`, `subtract_canonical`, `chunks_exact`, `chunks_canonical`, `chunks_bounded` |
| P03 | `bitRuns_exact`, `bitRuns_canonical` |
| P04 | `planCheck_sound` |
| P16 | `flashDecision_write_iff`, `flashDecision_policy_wins`, `flashDecision_ask_iff` |
| P17 | `outcome_verified_iff`, `outcome_written_iff`, `outcome_write_failure_wins` |

`isCanonical_iff` is already proved.
