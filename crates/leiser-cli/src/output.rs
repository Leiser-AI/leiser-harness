//! Human-readable and JSON formatters for `leiser` CLI commands.

use std::fmt::Write as _;
use std::io::Write;

use leiser_service::{
    EffectDomain, ProvenanceKind, ProvenanceRecord, QueueItem, QueueItemState, QueueStatus,
    RecoveryAction, SafeOutcome,
};
use serde::Serialize;

use crate::{CliError, ProvenanceOutput, QueueAddOutput, QueueListOutput, StatusOutput};

pub(crate) fn write_json(out: &mut impl Write, value: &impl Serialize) -> Result<(), CliError> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

pub(crate) fn print_status(out: &mut impl Write, status: &StatusOutput) -> Result<(), CliError> {
    writeln!(
        out,
        "leiser-harness-service v{} (pid {}, data dir: {}){}",
        status.service_version,
        status.service_pid,
        status.data_dir.display(),
        if status.update_waiting {
            " [update waiting]"
        } else {
            ""
        }
    )?;
    if status.repositories.is_empty() {
        writeln!(out, "Repositories: none")?;
        return Ok(());
    }
    writeln!(out, "Repositories ({}):", status.repositories.len())?;
    for repo in &status.repositories {
        let count = status
            .chats
            .iter()
            .filter(|chat| chat.repository == repo.repository)
            .count();
        writeln!(
            out,
            "  [{}] {} ({}) — {} chat(s)",
            repo.repository,
            repo.name,
            repo.path.display(),
            count
        )?;
    }
    if !status.chats.is_empty() {
        writeln!(out, "Chats ({}):", status.chats.len())?;
        for chat in &status.chats {
            let title = chat.title.as_deref().unwrap_or("(untitled)");
            writeln!(
                out,
                "  #{} [repo {}] {:?} — {}",
                chat.chat, chat.repository, chat.status, title
            )?;
        }
    }
    Ok(())
}

pub(crate) fn print_queue_list(
    out: &mut impl Write,
    list: &QueueListOutput,
) -> Result<(), CliError> {
    if list.queues.is_empty() {
        writeln!(out, "No repositories registered.")?;
        return Ok(());
    }
    for entry in &list.queues {
        writeln!(
            out,
            "Repository [{}] {} ({}) — queue {} (concurrency {})",
            entry.repository.repository,
            entry.repository.name,
            entry.repository.path.display(),
            format_queue_status(&entry.queue.status),
            entry.queue.settings.concurrency
        )?;
        if entry.queue.items.is_empty() {
            writeln!(out, "  (queue empty)")?;
            continue;
        }
        for item in &entry.queue.items {
            writeln!(out, "  {}", format_queue_item(item))?;
        }
    }
    Ok(())
}

pub(crate) fn print_queue_add(
    out: &mut impl Write,
    added: &QueueAddOutput,
) -> Result<(), CliError> {
    writeln!(
        out,
        "Enqueued task {} in repository [{}] {}: {}",
        added.item,
        added.repository.repository,
        added.repository.name,
        added.task.title()
    )?;
    Ok(())
}

pub(crate) fn print_provenance(
    out: &mut impl Write,
    provenance: &ProvenanceOutput,
) -> Result<(), CliError> {
    writeln!(
        out,
        "Chat #{} provenance ({} record(s)):",
        provenance.chat,
        provenance.records.len()
    )?;
    if let Some(action) = &provenance.recommended_recovery {
        writeln!(out, "Recommended recovery: {}", format_recovery(action))?;
    }
    if provenance.records.is_empty() {
        writeln!(out, "  (no provenance records)")?;
        return Ok(());
    }
    for record in &provenance.records {
        writeln!(out, "  {}", format_provenance_record(record))?;
    }
    Ok(())
}

fn format_provenance_record(record: &ProvenanceRecord) -> String {
    let domain = match record.domain {
        EffectDomain::Repository => "repo",
        EffectDomain::Runtime => "runtime",
        EffectDomain::External => "external",
    };
    let status = if record.rolled_back {
        " [rolled back]"
    } else {
        ""
    };
    let summary = match &record.kind {
        ProvenanceKind::Request { reference } => format!("request {reference}"),
        ProvenanceKind::Edit { path } => format!("edit {path}"),
        ProvenanceKind::CheckpointCaptured { commit } => {
            format!("checkpoint {}", short_sha(commit))
        }
        ProvenanceKind::Verification { command, outcome } => {
            format!("verify `{command}` -> {}", format_outcome(*outcome))
        }
        ProvenanceKind::ExternalEffect {
            description,
            outcome,
        } => {
            format!("external `{description}` -> {}", format_outcome(*outcome))
        }
        ProvenanceKind::Rollback { to_commit } => {
            format!("rollback -> {}", short_sha(to_commit))
        }
    };
    format!(
        "#{} [fence {} | {domain}] {summary}{status}",
        record.seq, record.token
    )
}

fn format_outcome(outcome: SafeOutcome) -> &'static str {
    match outcome {
        SafeOutcome::Positive => "positive",
        SafeOutcome::Negative => "negative",
        SafeOutcome::Unknown => "unknown",
        SafeOutcome::Stale => "stale",
        SafeOutcome::NotEstablished => "not_established",
        SafeOutcome::Escalated => "escalated",
    }
}

fn format_recovery(action: &RecoveryAction) -> String {
    match action {
        RecoveryAction::Retry => String::from("retry"),
        RecoveryAction::RestoreCheckpoint { commit } => {
            format!("restore checkpoint {}", short_sha(commit))
        }
        RecoveryAction::Compensate { operation } => format!("compensate: {operation}"),
        RecoveryAction::StopAndEscalate { reason } => format!("stop and escalate: {reason}"),
    }
}

fn short_sha(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

fn format_queue_status(status: &QueueStatus) -> String {
    match status {
        QueueStatus::Idle => String::from("idle"),
        QueueStatus::Running => String::from("running"),
        QueueStatus::Paused => String::from("paused"),
        QueueStatus::WaitingForUsageLimits { resets_in_seconds } => match resets_in_seconds {
            Some(secs) => format!("waiting for usage limits (resets in {secs}s)"),
            None => String::from("waiting for usage limits"),
        },
        QueueStatus::WaitingForUpdate => String::from("waiting for update"),
    }
}

fn format_queue_item(item: &QueueItem) -> String {
    let mut line = format!(
        "#{} [{}] {}",
        item.item,
        format_item_state(&item.state),
        item.title
    );
    if let Some(agent_cli) = item.agent_cli {
        let _ = write!(line, " ({agent_cli})");
    }
    if let Some(mode) = item.permission_mode {
        let _ = write!(line, " [{mode}]");
    }
    line
}

fn format_item_state(state: &QueueItemState) -> String {
    match state {
        QueueItemState::Queued => String::from("queued"),
        QueueItemState::Starting => String::from("starting"),
        QueueItemState::Running {
            chat,
            waiting_for_you,
        } => {
            if *waiting_for_you {
                format!("running chat #{chat}, waiting for approval")
            } else {
                format!("running chat #{chat}")
            }
        }
        QueueItemState::NeedsAttention { chat, reason } => match chat {
            Some(chat) => format!("needs attention chat #{chat}: {reason:?}"),
            None => format!("needs attention: {reason:?}"),
        },
        QueueItemState::Completed { chat } => format!("completed chat #{chat}"),
        QueueItemState::PullRequestReady { chat, number, .. } => {
            format!("PR #{number} ready (chat #{chat})")
        }
        QueueItemState::Cancelled { chat } => match chat {
            Some(chat) => format!("cancelled chat #{chat}"),
            None => String::from("cancelled"),
        },
    }
}
