//! Per-chat provenance persistence and checkpoint/effect recording.
//!
//! Each chat's provenance ledger lives in its own JSONL file under
//! `<data-dir>/provenance/<chat>.jsonl` so older services ignore it without
//! bumping `state.json`'s schema version.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;

use crate::checkpoint;
use crate::store::{StorageError, Store};
use crate::{
    AgentEvent, ChatId, CheckpointMoment, EffectDomain, ProvenanceError, ProvenanceKind,
    ProvenanceLedger, ProvenanceRecord, SafeOutcome, TurnCheckpoints,
};

use super::{State, title, unix_now};

const PROVENANCE_DIR: &str = "provenance";

/// Reads a chat's provenance ledger; a chat without the file has an empty one.
pub(super) fn load_ledger(store: &Store, chat: u64) -> Result<ProvenanceLedger, StorageError> {
    let path = provenance_path(store, chat);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ProvenanceLedger::new());
        }
        Err(source) => return Err(StorageError::Io { path, source }),
    };
    ProvenanceLedger::from_jsonl(&text).map_err(|error| match error {
        ProvenanceError::ParseLine { source, .. } | ProvenanceError::Serialize(source) => {
            StorageError::Corrupt { path, source }
        }
        other => StorageError::Io {
            path,
            source: io::Error::new(io::ErrorKind::InvalidData, other),
        },
    })
}

/// Appends a single record line to a chat's provenance ledger, matching
/// [`Store::append`] without rewriting the file or forcing a full disk flush
/// on every turn event.
fn append_record(store: &Store, chat: u64, record: &ProvenanceRecord) -> Result<(), StorageError> {
    let dir = store.dir().join(PROVENANCE_DIR);
    fs::create_dir_all(&dir).map_err(|source| StorageError::Io {
        path: dir.clone(),
        source,
    })?;
    let path = dir.join(format!("{chat}.jsonl"));
    let io_error = |source| StorageError::Io {
        path: path.clone(),
        source,
    };
    let mut line = serde_json::to_vec(record).map_err(|source| io_error(source.into()))?;
    line.push(b'\n');
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(io_error)?;
    file.write_all(&line).map_err(io_error)
}

/// Replaces a chat's provenance ledger atomically (used after rollback pruning).
pub(super) fn save_ledger(
    store: &Store,
    chat: u64,
    ledger: &ProvenanceLedger,
) -> Result<(), StorageError> {
    let dir = store.dir().join(PROVENANCE_DIR);
    fs::create_dir_all(&dir).map_err(|source| StorageError::Io {
        path: dir.clone(),
        source,
    })?;
    let path = dir.join(format!("{chat}.jsonl"));
    let jsonl = ledger.to_jsonl().map_err(|error| StorageError::Io {
        path: path.clone(),
        source: io::Error::new(io::ErrorKind::InvalidData, error),
    })?;
    crate::store::replace(&path, jsonl.as_bytes())
}

fn provenance_path(store: &Store, chat: u64) -> PathBuf {
    store
        .dir()
        .join(PROVENANCE_DIR)
        .join(format!("{chat}.jsonl"))
}

/// The provenance ledger of every chat that has one.
pub(super) fn stored<'a>(
    store: &Store,
    chats: impl Iterator<Item = &'a ChatId>,
) -> Result<BTreeMap<ChatId, ProvenanceLedger>, StorageError> {
    chats
        .map(|chat| Ok((*chat, load_ledger(store, chat.0)?)))
        .collect()
}

impl State {
    /// Captures the checkpoint before the turn that `text` starts and records
    /// it in the chat's provenance ledger under a fresh fencing token.
    pub(super) async fn checkpoint_before(&mut self, id: ChatId, text: &str) {
        let Some(chat) = self.chats.get(&id) else {
            return;
        };
        let checkpoints = self.checkpoints.entry(id).or_default();
        let turn = checkpoints.turns.last().map_or(1, |last| last.turn + 1);
        let reference = checkpoint::ref_name(id.0, turn, CheckpointMoment::Before);
        let message = format!(
            "leiser-harness checkpoint: chat {}, before turn {turn}",
            id.0
        );
        match checkpoint::capture(&chat.working_directory, &reference, &message).await {
            Ok(before) => {
                checkpoints.turns.push(TurnCheckpoints {
                    turn,
                    title: title(text).unwrap_or_default(),
                    before: before.clone(),
                    after: None,
                });
                checkpoints.open = Some(turn);
                self.save_checkpoints(id);
                self.record_provenance(
                    id,
                    EffectDomain::Repository,
                    ProvenanceKind::CheckpointCaptured { commit: before },
                    true,
                );
            }
            Err(error) => {
                tracing::warn!(chat = ?id, %error, "could not capture a checkpoint before a turn");
            }
        }
    }

    /// Captures the checkpoint after the chat's turn that has just ended and
    /// records it in the chat's provenance ledger.
    pub(super) async fn checkpoint_after(&mut self, id: ChatId) {
        let (Some(chat), Some(checkpoints)) = (self.chats.get(&id), self.checkpoints.get_mut(&id))
        else {
            return;
        };
        let Some(turn) = checkpoints.open.take() else {
            return;
        };
        let reference = checkpoint::ref_name(id.0, turn, CheckpointMoment::After);
        let message = format!(
            "leiser-harness checkpoint: chat {}, after turn {turn}",
            id.0
        );
        match checkpoint::capture(&chat.working_directory, &reference, &message).await {
            Ok(after) => {
                if let Some(ended) = checkpoints.turns.iter_mut().find(|t| t.turn == turn) {
                    ended.after = Some(after.clone());
                }
                self.save_checkpoints(id);
                self.record_provenance(
                    id,
                    EffectDomain::Repository,
                    ProvenanceKind::CheckpointCaptured { commit: after },
                    false,
                );
            }
            Err(error) => {
                tracing::warn!(chat = ?id, %error, "could not capture a checkpoint after a turn");
            }
        }
    }

    /// Records a verification outcome whenever an agent command finishes.
    pub(super) fn record_command_provenance(&mut self, id: ChatId, event: &AgentEvent) {
        if let AgentEvent::CommandFinished {
            command, exit_code, ..
        } = event
        {
            let outcome = if *exit_code == Some(0) {
                SafeOutcome::Positive
            } else {
                SafeOutcome::Negative
            };
            self.record_provenance(
                id,
                EffectDomain::Runtime,
                ProvenanceKind::Verification {
                    command: command.clone(),
                    outcome,
                },
                false,
            );
        }
    }

    /// Records a checkpoint rollback under a fresh fencing token, pruning any
    /// evidence that belonged to rolled-back repository state.
    pub(super) fn record_rollback_provenance(&mut self, id: ChatId, commit: &str) {
        self.record_provenance(
            id,
            EffectDomain::Repository,
            ProvenanceKind::Rollback {
                to_commit: commit.to_owned(),
            },
            true,
        );
    }

    /// Appends one fenced record to the chat's provenance ledger and saves it.
    ///
    /// When `advance_fence` is true, issues a fresh monotonic fencing token
    /// first (for example, on a new turn or checkpoint restore).
    pub(super) fn record_provenance(
        &mut self,
        id: ChatId,
        domain: EffectDomain,
        kind: ProvenanceKind,
        advance_fence: bool,
    ) {
        let ledger = self.provenance.entry(id).or_default();
        let token = if advance_fence {
            ledger.issue_token().ok()
        } else {
            ledger
                .records()
                .last()
                .map(|rec| rec.token)
                .or_else(|| ledger.issue_token().ok())
        };
        let Some(token) = token else {
            return;
        };
        let now_ms = unix_now().saturating_mul(1_000);
        let rewrites = matches!(kind, ProvenanceKind::Rollback { .. });
        match ledger.append(token, now_ms, domain, kind) {
            Ok(_) => {
                let write = if rewrites {
                    save_ledger(&self.store, id.0, ledger)
                } else if let Some(record) = ledger.records().last() {
                    append_record(&self.store, id.0, record)
                } else {
                    Ok(())
                };
                if let Err(error) = write {
                    tracing::warn!(chat = ?id, %error, "could not store provenance ledger");
                }
            }
            Err(error) => {
                tracing::debug!(chat = ?id, %error, "skipped provenance record");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::auto_fix::ChatAutoFix;
    use crate::{AgentCli, AutoFixStop};

    #[test]
    fn provenance_ledger_persists_and_reloads_via_store() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let (store, _) = Store::open(dir.path(), AgentCli::ClaudeCode)?;
        assert!(load_ledger(&store, 42)?.records().is_empty());

        let mut ledger = ProvenanceLedger::new();
        let t1 = ledger.issue_token()?;
        ledger.append(
            t1,
            1_000,
            EffectDomain::Repository,
            ProvenanceKind::CheckpointCaptured {
                commit: "abc123".to_owned(),
            },
        )?;
        save_ledger(&store, 42, &ledger)?;

        let reloaded = load_ledger(&store, 42)?;
        assert_eq!(reloaded.records().len(), 1);
        assert_eq!(reloaded.records()[0].token, t1);
        Ok(())
    }

    #[test]
    fn auto_fix_rejects_stale_push_token_after_switch_or_stop() {
        let mut auto_fix = ChatAutoFix::new();
        auto_fix.switch(true);
        let first_push = auto_fix.pushing();
        assert!(auto_fix.accept_push(first_push));

        // Disabling auto-fix advances the fence and releases the pushing phase
        // so toggling auto-fix back on is never wedged by an ignored push.
        let in_flight = auto_fix.pushing();
        auto_fix.switch(false);
        assert!(!auto_fix.accept_push(in_flight));
        auto_fix.switch(true);
        assert!(auto_fix.due());

        // Stopping auto-fix also invalidates an in-flight push token.
        let second_in_flight = auto_fix.pushing();
        auto_fix.stop(AutoFixStop::PushFailed {
            reason: "network error".to_owned(),
        });
        assert!(!auto_fix.accept_push(second_in_flight));
    }
}
