use leiser_service::{
    EffectDomain, FenceError, FenceGuard, FencingToken, Freshness, ProvenanceError, ProvenanceKind,
    ProvenanceLedger, RecoveryAction, SafeOutcome, SourcedRead, plan_recovery,
};

#[test]
fn fence_guard_rejects_stale_writers_monotonically() -> Result<(), FenceError> {
    let mut guard = FenceGuard::new();
    let t1 = guard.issue_next()?;
    let t2 = guard.issue_next()?;
    assert!(t2 > t1);

    guard.accept(t1)?;
    guard.accept(t2)?;

    let stale = guard.accept(t1);
    assert_eq!(
        stale,
        Err(FenceError::StaleToken {
            presented: t1,
            highest_seen: t2,
        })
    );
    Ok(())
}

#[test]
fn sourced_read_enforces_ttl_and_rejects_clock_skew() {
    let read = SourcedRead::new("refs/heads/development", "abc123", 1_000, 500);
    assert_eq!(read.freshness(1_000), Freshness::Fresh);
    assert_eq!(read.freshness(1_500), Freshness::Fresh);
    assert_eq!(read.freshness(1_501), Freshness::Stale);
    assert_eq!(read.freshness(999), Freshness::Stale);
}

#[test]
fn recovery_planner_never_blindly_retries_unknown_external_effects() {
    assert_eq!(
        plan_recovery(EffectDomain::External, SafeOutcome::Positive, None, None),
        None
    );
    assert_eq!(
        plan_recovery(
            EffectDomain::External,
            SafeOutcome::Unknown,
            Some("c1"),
            None
        ),
        Some(RecoveryAction::StopAndEscalate {
            reason: "timeout or lost acknowledgement on external effect; refusing blind retry"
                .to_owned(),
        })
    );
    assert_eq!(
        plan_recovery(
            EffectDomain::External,
            SafeOutcome::Negative,
            None,
            Some("close-draft-pr")
        ),
        Some(RecoveryAction::Compensate {
            operation: "close-draft-pr".to_owned(),
        })
    );
    assert_eq!(
        plan_recovery(
            EffectDomain::Repository,
            SafeOutcome::Negative,
            Some("deadbeef"),
            None
        ),
        Some(RecoveryAction::RestoreCheckpoint {
            commit: "deadbeef".to_owned(),
        })
    );
    assert_eq!(
        plan_recovery(EffectDomain::Runtime, SafeOutcome::Unknown, None, None),
        Some(RecoveryAction::Retry)
    );
}

#[test]
fn provenance_ledger_prunes_rolled_back_edits_and_roundtrips_jsonl() -> Result<(), ProvenanceError>
{
    let mut ledger = ProvenanceLedger::new();
    let t1 = ledger.issue_token()?;
    let t2 = ledger.issue_token()?;

    ledger.append(
        t1,
        100,
        EffectDomain::Repository,
        ProvenanceKind::Request {
            reference: "issue#42".to_owned(),
        },
    )?;
    ledger.append(
        t1,
        200,
        EffectDomain::Repository,
        ProvenanceKind::CheckpointCaptured {
            commit: "ckpt-1".to_owned(),
        },
    )?;
    ledger.append(
        t1,
        300,
        EffectDomain::Repository,
        ProvenanceKind::Edit {
            path: "src/broken.rs".to_owned(),
        },
    )?;
    ledger.append(
        t1,
        400,
        EffectDomain::Runtime,
        ProvenanceKind::Verification {
            command: "cargo test".to_owned(),
            outcome: SafeOutcome::Negative,
        },
    )?;

    // Stale token after newer writer takes over is rejected.
    ledger.append(
        t2,
        500,
        EffectDomain::Repository,
        ProvenanceKind::Rollback {
            to_commit: "ckpt-1".to_owned(),
        },
    )?;
    let stale_append = ledger.append(
        t1,
        600,
        EffectDomain::Repository,
        ProvenanceKind::Edit {
            path: "src/stale.rs".to_owned(),
        },
    );
    assert!(matches!(
        stale_append,
        Err(ProvenanceError::Fence(FenceError::StaleToken {
            presented,
            highest_seen,
        })) if presented == FencingToken::new(1) && highest_seen == FencingToken::new(2)
    ));

    // Active evidence excludes the rolled-back edit and failed verification.
    let active = ledger.active_evidence();
    assert_eq!(active.len(), 3);
    assert!(active.iter().all(|rec| !matches!(
        rec.kind,
        ProvenanceKind::Edit { .. } | ProvenanceKind::Verification { .. }
    )));

    // JSONL round-trip preserves records and fencing watermark.
    let jsonl = ledger.to_jsonl()?;
    let restored = ProvenanceLedger::from_jsonl(&jsonl)?;
    assert_eq!(restored, ledger);
    assert!(matches!(restored.active_evidence().len(), 3));

    // Tampered out-of-order JSONL is rejected at the boundary.
    let reversed = jsonl.lines().rev().collect::<Vec<_>>().join("\n");
    assert!(matches!(
        ProvenanceLedger::from_jsonl(&reversed),
        Err(ProvenanceError::Fence(FenceError::StaleToken { .. }))
    ));
    Ok(())
}
