//! SAFE handoff consistency, Kleppmann fencing tokens, `EvoUndo` three-domain
//! recovery planning, and an embedded zero-token provenance ledger.
//!
//! Every mutating record appended to [`ProvenanceLedger`] is checked against a
//! monotonic [`FenceGuard`], so a stale writer that wakes up after a timeout or
//! agent session switch cannot overwrite newer work. When a checkpoint rollback
//! is recorded, edits and verification records written after the target
//! checkpoint are pruned from [`ProvenanceLedger::active_evidence`].

use std::fmt;

use serde::{Deserialize, Serialize};

/// Monotonic fencing token guarding mutations across timeouts and handoffs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FencingToken(u64);

impl FencingToken {
    /// Constructs a fencing token from its numeric value.
    #[must_use]
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the underlying monotonic value.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for FencingToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fence:{}", self.0)
    }
}

/// Errors produced by fencing checks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FenceError {
    /// A writer presented an older token than one already accepted.
    #[error("stale fencing token {presented}: already observed {highest_seen}")]
    StaleToken {
        /// The token presented by the caller.
        presented: FencingToken,
        /// The highest token previously accepted by the guard.
        highest_seen: FencingToken,
    },
    /// Monotonic token counter reached `u64::MAX`.
    #[error("fencing token counter exhausted")]
    Exhausted,
}

/// Issues and enforces strictly monotonic [`FencingToken`]s.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FenceGuard {
    highest_issued: u64,
    highest_accepted: Option<FencingToken>,
}

impl FenceGuard {
    /// Creates a new guard starting before token 1.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            highest_issued: 0,
            highest_accepted: None,
        }
    }

    /// Issues the next strictly larger fencing token.
    ///
    /// # Errors
    ///
    /// Returns [`FenceError::Exhausted`] if the counter reaches `u64::MAX`.
    pub fn issue_next(&mut self) -> Result<FencingToken, FenceError> {
        let next = self
            .highest_issued
            .checked_add(1)
            .ok_or(FenceError::Exhausted)?;
        self.highest_issued = next;
        Ok(FencingToken(next))
    }

    /// Accepts `token` if and only if it is at least as new as the highest
    /// token previously accepted.
    ///
    /// # Errors
    ///
    /// Returns [`FenceError::StaleToken`] when `token` is strictly older than
    /// the highest accepted token.
    pub fn accept(&mut self, token: FencingToken) -> Result<(), FenceError> {
        if let Some(highest) = self.highest_accepted
            && token < highest
        {
            return Err(FenceError::StaleToken {
                presented: token,
                highest_seen: highest,
            });
        }
        self.highest_accepted = Some(token);
        if token.0 > self.highest_issued {
            self.highest_issued = token.0;
        }
        Ok(())
    }

    /// Returns the highest accepted fencing token, if any.
    #[must_use]
    pub const fn highest_accepted(&self) -> Option<FencingToken> {
        self.highest_accepted
    }
}

/// Six explicit SAFE evaluation and effect outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeOutcome {
    /// Verified positive result.
    Positive,
    /// Verified negative result (failed assertion or rejected check).
    Negative,
    /// Prerequisite or precondition could not be established.
    NotEstablished,
    /// Underlying source or working tree changed since observation.
    Stale,
    /// Execution timed out or acknowledgement was lost; effect state is unknown.
    Unknown,
    /// Stopped and escalated to a human operator.
    Escalated,
}

/// Freshness of a [`SourcedRead`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freshness {
    /// Observed within its declared TTL.
    Fresh,
    /// Exceeded its TTL and must be re-read before acting.
    Stale,
}

/// A read value bound to its source, observation timestamp, and validity TTL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourcedRead<T> {
    /// Identifier of the source (for example, a git ref, host endpoint, or file).
    pub source: String,
    /// Observed value.
    pub value: T,
    /// Observation time in milliseconds since UNIX epoch.
    pub observed_at_ms: u64,
    /// Maximum age in milliseconds before the read becomes stale.
    pub ttl_ms: u64,
}

impl<T> SourcedRead<T> {
    /// Creates a new sourced read bound to its observation timestamp and TTL.
    #[must_use]
    pub fn new(source: impl Into<String>, value: T, observed_at_ms: u64, ttl_ms: u64) -> Self {
        Self {
            source: source.into(),
            value,
            observed_at_ms,
            ttl_ms,
        }
    }

    /// Evaluates whether this read is still fresh at `now_ms`.
    #[must_use]
    pub const fn freshness(&self, now_ms: u64) -> Freshness {
        if now_ms < self.observed_at_ms {
            return Freshness::Stale;
        }
        let age = now_ms.saturating_sub(self.observed_at_ms);
        if age <= self.ttl_ms {
            Freshness::Fresh
        } else {
            Freshness::Stale
        }
    }
}

/// Orthogonal recovery domains separating reversible local state from external
/// side effects (`EvoUndo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectDomain {
    /// Local git files and checkpoints; reversible via checkpoint restore.
    Repository,
    /// Local agent processes, agent sessions, and transient locks.
    Runtime,
    /// External systems (git push, PR comments, webhooks); never rolled back by timeout.
    External,
}

/// Explicit phases of the `EvoUndo` recovery cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryPhase {
    /// Record pre-mutation state and checkpoint.
    Witness,
    /// Perform the fenced mutation.
    Mutate,
    /// Restore, compensate, or escalate on failure.
    Recover,
    /// Confirm post-recovery invariants before resuming.
    Verify,
}

/// Concrete recovery action chosen for a domain and outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RecoveryAction {
    /// Safe to retry idempotently within the caller's retry budget.
    Retry,
    /// Restore working-tree files to a captured checkpoint commit.
    RestoreCheckpoint {
        /// The checkpoint commit SHA to restore.
        commit: String,
    },
    /// Run a named compensating operation for a verified failed external step.
    Compensate {
        /// Human-readable name of the compensating action.
        operation: String,
    },
    /// Stop automation and escalate so duplicate or destructive side effects cannot occur.
    StopAndEscalate {
        /// Why automated recovery cannot proceed safely.
        reason: String,
    },
}

/// Plans deterministic recovery for `domain` and `outcome`.
///
/// Returns `None` when `outcome` is [`SafeOutcome::Positive`] (nothing to
/// recover). External timeouts (`SafeOutcome::Unknown` / `SafeOutcome::Stale`)
/// never trigger blind retries or rollbacks, preventing lost-ACK duplicate
/// effects.
#[must_use]
pub fn plan_recovery(
    domain: EffectDomain,
    outcome: SafeOutcome,
    checkpoint_commit: Option<&str>,
    compensation: Option<&str>,
) -> Option<RecoveryAction> {
    if matches!(outcome, SafeOutcome::Positive) {
        return None;
    }
    let action = match domain {
        EffectDomain::Repository => match checkpoint_commit {
            Some(commit) if !commit.trim().is_empty() => RecoveryAction::RestoreCheckpoint {
                commit: commit.to_owned(),
            },
            _ => RecoveryAction::StopAndEscalate {
                reason: "repository mutation failed without a captured checkpoint".to_owned(),
            },
        },
        EffectDomain::Runtime => match outcome {
            SafeOutcome::Negative | SafeOutcome::Stale | SafeOutcome::Unknown => {
                RecoveryAction::Retry
            }
            SafeOutcome::NotEstablished | SafeOutcome::Escalated | SafeOutcome::Positive => {
                RecoveryAction::StopAndEscalate {
                    reason: "runtime precondition not established or already escalated".to_owned(),
                }
            }
        },
        EffectDomain::External => match outcome {
            SafeOutcome::Negative => match compensation {
                Some(op) if !op.trim().is_empty() => RecoveryAction::Compensate {
                    operation: op.to_owned(),
                },
                _ => RecoveryAction::StopAndEscalate {
                    reason: "external effect failed with no declared compensation".to_owned(),
                },
            },
            SafeOutcome::Unknown | SafeOutcome::Stale => RecoveryAction::StopAndEscalate {
                reason: "timeout or lost acknowledgement on external effect; refusing blind retry"
                    .to_owned(),
            },
            SafeOutcome::NotEstablished | SafeOutcome::Escalated | SafeOutcome::Positive => {
                RecoveryAction::StopAndEscalate {
                    reason: "external effect requires human confirmation".to_owned(),
                }
            }
        },
    };
    Some(action)
}

/// Kind of event recorded in a [`ProvenanceLedger`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProvenanceKind {
    /// Initial user or task queue request entering the chat.
    Request {
        /// Short identifier for the request or issue.
        reference: String,
    },
    /// File mutation observed in the worktree.
    Edit {
        /// Repo-relative path modified.
        path: String,
    },
    /// Checkpoint commit captured before or after a turn.
    CheckpointCaptured {
        /// Checkpoint commit SHA.
        commit: String,
    },
    /// Deterministic verification run result.
    Verification {
        /// Verification command executed.
        command: String,
        /// Explicit SAFE outcome.
        outcome: SafeOutcome,
    },
    /// External side effect (push, PR creation, comment).
    ExternalEffect {
        /// Description of the external effect.
        description: String,
        /// Explicit SAFE outcome.
        outcome: SafeOutcome,
    },
    /// Checkpoint restore that invalidates subsequent edits and verifications.
    Rollback {
        /// Target checkpoint commit restored.
        to_commit: String,
    },
}

/// One append-only record inside [`ProvenanceLedger`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceRecord {
    /// Monotonic 1-based sequence number inside the ledger.
    pub seq: u64,
    /// Fencing token held by the writer that recorded this entry.
    pub token: FencingToken,
    /// Timestamp in milliseconds since UNIX epoch.
    pub recorded_at_ms: u64,
    /// Domain of the recorded event.
    pub domain: EffectDomain,
    /// Structured event payload.
    pub kind: ProvenanceKind,
    /// Whether a subsequent rollback superseded this record.
    pub rolled_back: bool,
}

/// Errors returned by [`ProvenanceLedger`] operations.
#[derive(Debug, thiserror::Error)]
pub enum ProvenanceError {
    /// Fencing rejected a stale writer.
    #[error(transparent)]
    Fence(#[from] FenceError),
    /// Rollback referenced a checkpoint commit not recorded in the ledger.
    #[error("unknown checkpoint commit `{commit}` for rollback")]
    UnknownCheckpoint {
        /// The commit SHA requested for rollback.
        commit: String,
    },
    /// Failed to serialize a provenance record as JSON.
    #[error("failed to serialize provenance record: {0}")]
    Serialize(#[from] serde_json::Error),
    /// Failed to parse a JSONL line when loading a ledger.
    #[error("failed to parse provenance JSONL line {line}: {source}")]
    ParseLine {
        /// 1-based line number in the JSONL input.
        line: usize,
        /// Underlying JSON parse error.
        #[source]
        source: serde_json::Error,
    },
}

/// Embedded zero-token provenance graph tracking fenced requests, edits,
/// checkpoints, verifications, external effects, and rollback pruning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProvenanceLedger {
    guard: FenceGuard,
    records: Vec<ProvenanceRecord>,
}

impl ProvenanceLedger {
    /// Creates an empty provenance ledger.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            guard: FenceGuard::new(),
            records: Vec::new(),
        }
    }

    /// Issues the next fencing token for a new writer or turn.
    ///
    /// # Errors
    ///
    /// Returns [`ProvenanceError::Fence`] if the token counter overflows.
    pub fn issue_token(&mut self) -> Result<FencingToken, ProvenanceError> {
        Ok(self.guard.issue_next()?)
    }

    /// Appends a fenced provenance record.
    ///
    /// When `kind` is [`ProvenanceKind::Rollback`], every prior [`ProvenanceKind::Edit`]
    /// and [`ProvenanceKind::Verification`] recorded after the target checkpoint
    /// is marked `rolled_back = true` so it no longer counts as active evidence.
    ///
    /// # Errors
    ///
    /// Returns [`ProvenanceError::Fence`] if `token` is stale, or
    /// [`ProvenanceError::UnknownCheckpoint`] if a rollback names an unrecorded commit.
    pub fn append(
        &mut self,
        token: FencingToken,
        recorded_at_ms: u64,
        domain: EffectDomain,
        kind: ProvenanceKind,
    ) -> Result<u64, ProvenanceError> {
        self.guard.accept(token)?;

        if let ProvenanceKind::Rollback { to_commit } = &kind {
            let checkpoint_seq = self
                .records
                .iter()
                .rev()
                .find_map(|rec| match &rec.kind {
                    ProvenanceKind::CheckpointCaptured { commit } if commit == to_commit => {
                        Some(rec.seq)
                    }
                    _ => None,
                })
                .ok_or_else(|| ProvenanceError::UnknownCheckpoint {
                    commit: to_commit.clone(),
                })?;

            for rec in &mut self.records {
                if rec.seq > checkpoint_seq
                    && matches!(
                        rec.kind,
                        ProvenanceKind::Edit { .. } | ProvenanceKind::Verification { .. }
                    )
                {
                    rec.rolled_back = true;
                }
            }
        }

        let seq = self.records.last().map_or(1, |r| r.seq.saturating_add(1));
        self.records.push(ProvenanceRecord {
            seq,
            token,
            recorded_at_ms,
            domain,
            kind,
            rolled_back: false,
        });
        Ok(seq)
    }

    /// Returns all records in append order, including rolled-back history.
    #[must_use]
    pub fn records(&self) -> &[ProvenanceRecord] {
        &self.records
    }

    /// Returns only active (non-rolled-back) provenance evidence for handoffs
    /// and verification checks.
    #[must_use]
    pub fn active_evidence(&self) -> Vec<&ProvenanceRecord> {
        self.records.iter().filter(|rec| !rec.rolled_back).collect()
    }

    /// Serializes the ledger into deterministic JSONL.
    ///
    /// # Errors
    ///
    /// Returns [`ProvenanceError::Serialize`] if JSON encoding fails.
    pub fn to_jsonl(&self) -> Result<String, ProvenanceError> {
        let mut out = String::new();
        for rec in &self.records {
            let line = serde_json::to_string(rec)?;
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }

    /// Reconstructs a ledger and its [`FenceGuard`] state from JSONL.
    ///
    /// # Errors
    ///
    /// Returns [`ProvenanceError::ParseLine`] if any non-empty line is malformed,
    /// or [`ProvenanceError::Fence`] if the persisted log contains out-of-order
    /// fencing tokens.
    pub fn from_jsonl(input: &str) -> Result<Self, ProvenanceError> {
        let mut ledger = Self::new();
        for (idx, raw) in input.lines().enumerate() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let record: ProvenanceRecord =
                serde_json::from_str(trimmed).map_err(|source| ProvenanceError::ParseLine {
                    line: idx + 1,
                    source,
                })?;
            ledger.guard.accept(record.token)?;
            ledger.records.push(record);
        }
        Ok(ledger)
    }
}
