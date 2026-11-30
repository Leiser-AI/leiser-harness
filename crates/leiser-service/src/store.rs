//! What the harness service keeps on disk, so chats survive a restart.
//!
//! Layout of the data directory (see ADR 0006):
//!
//! - `state.json`: repositories, subscriptions, chats, their agent session
//!   ids per agent CLI, their subscription per provider and a pending
//!   handoff. Holds
//!   the storage version of the whole directory and is replaced atomically
//!   on every change.
//! - `chats/<chat id>.jsonl`: one chat's transcript, one
//!   [`TranscriptEntry`] per line, only ever appended to.
//! - `subscriptions/<subscription id>/`: a subscription's config directory
//!   for its agent CLI (see `subscriptions.rs`). API keys are not here:
//!   they are in the OS keychain.
//! - `repo-checks/<repository id>.json`: the repository's last
//!   `repo-check` result, replaced atomically when the next one finishes.
//!   It has its own storage version, [`REPO_CHECK_VERSION`].
//! - `todos/<chat id>.json`: one chat's todo list, replaced atomically on
//!   every change. A chat without the file has an empty todo list. Added in
//!   version 2 without a version bump: an older harness service never
//!   reads or writes these files, so it cannot damage them.
//! - `checkpoints/<chat id>.json`: one chat's turns with the commits of
//!   their checkpoints, replaced atomically on every change. The commits
//!   themselves live in the repository, under hidden refs (see
//!   `checkpoint.rs`). Added in version 3 without a version bump, as the
//!   todo lists were.
//! - `queue.json`: every repository's task queue, replaced atomically on
//!   every change. It has its own storage version (see `queue.rs`) and was
//!   added without a version bump of `state.json`.
//!
//! The stored types are separate from the protocol types, except for
//! [`TranscriptEntry`] and the `repo-check` report. A change that old data no longer parses with bumps
//! [`VERSION`] and migrates the older version in [`Store::open`].

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::git_host::CommitId;
use crate::repo_check::Outcome;
use crate::{
    AgentCli, AgentEvent, AutoFix, GitHostKind, PermissionMode, Provider, PullRequestState,
    SubscriptionKind, TranscriptEntry, TurnCheckpoints,
};

/// The storage version this harness service writes.
///
/// - 1: one agent session per chat; transcript entries without agent CLI.
/// - 2: a chat can change agent CLI: it keeps one agent session per agent
///   CLI and a pending handoff, and agent entries name their agent CLI.
///   Later additions that version 2 data without them reads as defaults:
///   whether a chat works in a worktree, whether it is done and when its
///   status last changed, its permission mode (Auto), and
///   transcript entries for finished repository scripts.
/// - 3: subscriptions, and each chat's subscription per provider. Later
///   additions that version 3 data without them reads as defaults: a
///   chat's permission mode (Auto), transcript entries for the
///   developer's answers and for continuing on another subscription,
///   whether a subscription is interchangeable (no), and a chat's usage
///   limit and the messages it holds back (none).
/// - 4: the Gemini CLI and Google as an agent CLI and a provider. The
///   shape is version 3's, so version 3 data reads as it is; the number
///   makes an older harness service refuse data that may name them.
const VERSION: u32 = 4;
/// An older service must refuse a snapshot while cleanup is outstanding.
const CLEANUP_VERSION: u32 = 5;

const STATE_FILE: &str = "state.json";
const CHATS_DIR: &str = "chats";
const SUBSCRIPTIONS_DIR: &str = "subscriptions";
/// Holds one CLI config directory per host account (`gh` or `glab`).
const HOST_ACCOUNTS_DIR: &str = "host-accounts";

const REPO_CHECKS_DIR: &str = "repo-checks";

/// The storage version of a stored `repo-check` result.
///
/// - 1: the outcome of the run, with the report before opt-outs.
const REPO_CHECK_VERSION: u32 = 1;

#[derive(Serialize)]
struct RepoCheckRef<'a> {
    version: u32,
    outcome: &'a Outcome,
}

#[derive(Deserialize)]
struct StoredRepoCheck {
    version: u32,
    outcome: serde_json::Value,
}
const TODOS_DIR: &str = "todos";
const CHECKPOINTS_DIR: &str = "checkpoints";

/// Why the harness service could not read or write its data.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("could not access {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} is corrupt: {source}", path.display())]
    Corrupt {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error(
        "storage version {found} is not supported; this harness service \
         reads versions up to {supported}"
    )]
    UnsupportedVersion { found: u32, supported: u32 },
}

/// The contents of `state.json`, storage versions 3 and 4.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StateV3 {
    pub next_id: u64,
    pub repositories: Vec<RepositoryV1>,
    pub subscriptions: Vec<SubscriptionV3>,
    /// Added after version 3 was released; older files have none.
    #[serde(default)]
    pub host_accounts: Vec<HostAccountV3>,
    pub chats: Vec<ChatV3>,
    /// Registrations already removed whose files or key still need cleanup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_removals: Vec<PendingRemoval>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PendingRemoval {
    HostAccount(crate::HostAccountId),
    Subscription(crate::SubscriptionId, SubscriptionKind),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HostAccountV3 {
    pub id: u64,
    pub name: String,
    /// Added after version 3 was released; older accounts are GitHub.
    #[serde(default)]
    pub kind: GitHostKind,
    pub git_host: String,
    pub login: String,
    pub author_name: String,
    pub author_email: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SubscriptionV3 {
    pub id: u64,
    pub provider: Provider,
    pub name: String,
    pub kind: SubscriptionKind,
    /// Whether chats may move to and from it by themselves at a usage
    /// limit.
    #[serde(default)]
    pub interchangeable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatV3 {
    pub id: u64,
    pub repository: u64,
    pub working_directory: PathBuf,
    /// The agent CLI the chat's next message goes to.
    pub agent_cli: AgentCli,
    /// The chat's agent sessions, at most one per agent CLI.
    pub agent_sessions: Vec<AgentSessionV2>,
    /// The handoff the chat's next message carries.
    pub handoff: Option<HandoffV2>,
    /// Whether `working_directory` is a worktree rather than the main
    /// checkout.
    pub worktree: bool,
    /// Whether the developer marked the chat as done.
    pub done: bool,
    /// When the chat's status last changed, in the harness service's count
    /// of status changes; the sidebar lists the latest first.
    pub status_changed: u64,
    /// The chat's permission mode. Chats stored before permission modes
    /// existed run in the default, Auto.
    #[serde(default)]
    pub permission_mode: PermissionMode,
    /// The chat's subscription per provider; a provider without one runs
    /// on the agent CLI's own default login.
    pub subscriptions: Vec<ChatSubscriptionV3>,
    /// The usage limit the chat's last turn stopped at, until the next
    /// turn starts.
    #[serde(default)]
    pub usage_limit: Option<UsageLimitV3>,
    /// Messages queued when the usage limit was hit, or during setup when
    /// the first of them could not be sent; they go out after the chat's
    /// next turn.
    #[serde(default)]
    pub held: Vec<String>,
    /// Whether the harness removed the chat's worktree after its pull
    /// request was merged.
    #[serde(default)]
    pub worktree_removed: bool,
    /// The chat's pull request, once it is open.
    #[serde(default)]
    pub pull_request: Option<PullRequestV3>,
    /// The chat's auto-fix; on for chats stored before it existed.
    #[serde(default)]
    pub auto_fix: AutoFixV3,
}

/// A chat's auto-fix: its setting and what it remembers between polls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AutoFixV3 {
    pub setting: AutoFix,
    /// The ids of the comments it has handled; `None` takes the next
    /// poll's comments as handled.
    pub seen_comments: Option<Vec<String>>,
    /// The checks attempts tried to fix, by name.
    pub checks: BTreeMap<String, TriedV3>,
    pub conflict: Option<ConflictV3>,
    pub attempts: Option<AttemptsV3>,
    pub awaiting_push: Option<AwaitingPushV3>,
}

impl Default for AutoFixV3 {
    fn default() -> Self {
        Self {
            setting: AutoFix::On,
            seen_comments: None,
            checks: BTreeMap::new(),
            conflict: None,
            attempts: None,
            awaiting_push: None,
        }
    }
}

/// An attempt at a problem: the head commit it was tried on, and the
/// commit auto-fix pushed with the fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TriedV3 {
    pub on: CommitId,
    pub fixed_in: Option<CommitId>,
}

/// A conflict with base commit `base` an attempt tried to resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ConflictV3 {
    pub base: CommitId,
    pub tried: TriedV3,
}

/// How many attempts auto-fix made on one head commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AttemptsV3 {
    pub head: CommitId,
    pub count: u32,
}

/// A pushed fix the git host had not reported yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AwaitingPushV3 {
    pub head_before: CommitId,
    pub polls: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PullRequestV3 {
    pub number: u64,
    pub url: String,
    pub head: String,
    pub base: String,
    pub state: PullRequestState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UsageLimitV3 {
    pub limit: String,
    /// The subscription that hit it; `None` is the default login.
    pub subscription: Option<u64>,
    /// When it resets, in seconds since the Unix epoch.
    pub resets_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ChatSubscriptionV3 {
    pub provider: Provider,
    pub subscription: u64,
}

/// The contents of `state.json`, storage version 2.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StateV2 {
    next_id: u64,
    repositories: Vec<RepositoryV1>,
    chats: Vec<ChatV2>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ChatV2 {
    id: u64,
    repository: u64,
    working_directory: PathBuf,
    /// The agent CLI the chat's next message goes to.
    agent_cli: AgentCli,
    /// The chat's agent sessions, at most one per agent CLI.
    agent_sessions: Vec<AgentSessionV2>,
    /// The handoff the chat's next message carries.
    handoff: Option<HandoffV2>,
    /// Whether `working_directory` is a worktree rather than the main
    /// checkout.
    #[serde(default)]
    worktree: bool,
    /// Whether the developer marked the chat as done.
    #[serde(default)]
    done: bool,
    /// When the chat's status last changed; `0` for chats stored before
    /// the count existed.
    #[serde(default)]
    status_changed: u64,
    /// The chat's permission mode; chats stored before permission modes
    /// existed run in the default, Auto.
    #[serde(default)]
    permission_mode: PermissionMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AgentSessionV2 {
    pub agent_cli: AgentCli,
    /// The agent CLI's id of the agent session.
    pub id: String,
    /// How many transcript entries, from the first, the agent session has
    /// seen; set when the chat changes away from its agent CLI.
    pub known: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum HandoffV2 {
    /// For a new agent session: the chat so far.
    NewSession,
    /// For a resumed agent session: the entries after the first `known`.
    Resume { known: usize },
}

/// The contents of `todos/<chat id>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TodoListV1 {
    /// The last todo id given out; ids are never used again.
    pub last_id: u64,
    pub todos: Vec<TodoV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TodoV1 {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

/// The contents of `checkpoints/<chat id>.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CheckpointsV1 {
    pub turns: Vec<TurnCheckpointsV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TurnCheckpointsV1 {
    pub turn: u64,
    pub title: String,
    /// The commit with the files before the turn.
    pub before: String,
    /// The commit with the files after it, once the turn has ended.
    pub after: Option<String>,
}

impl From<TurnCheckpointsV1> for TurnCheckpoints {
    fn from(stored: TurnCheckpointsV1) -> Self {
        Self {
            turn: stored.turn,
            title: stored.title,
            before: stored.before,
            after: stored.after,
        }
    }
}

impl From<&TurnCheckpoints> for TurnCheckpointsV1 {
    fn from(turn: &TurnCheckpoints) -> Self {
        Self {
            turn: turn.turn,
            title: turn.title.clone(),
            before: turn.before.clone(),
            after: turn.after.clone(),
        }
    }
}

/// The contents of `state.json`, storage version 1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct StateV1 {
    next_id: u64,
    repositories: Vec<RepositoryV1>,
    chats: Vec<ChatV1>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RepositoryV1 {
    pub id: u64,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ChatV1 {
    id: u64,
    repository: u64,
    working_directory: PathBuf,
    /// The agent CLI's id of the chat's agent session, once it has one.
    agent_session: Option<String>,
}

/// A transcript line of storage version 1.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum TranscriptEntryV1 {
    UserMessage { text: String },
    Agent { event: AgentEvent },
}

/// Only the version, read before the rest so each version parses on its own.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

#[derive(Serialize)]
struct VersionedRef<'a> {
    version: u32,
    #[serde(flatten)]
    state: &'a StateV3,
}

#[derive(Deserialize)]
struct VersionedV3 {
    #[serde(flatten)]
    state: StateV3,
}

#[derive(Deserialize)]
struct VersionedV2 {
    #[serde(flatten)]
    state: StateV2,
}

#[derive(Deserialize)]
struct VersionedV1 {
    #[serde(flatten)]
    state: StateV1,
}

/// The harness service's data directory.
#[derive(Debug)]
pub(crate) struct Store {
    dir: PathBuf,
}

impl Store {
    /// Opens the data directory, creating it if needed, and reads the state.
    /// Data of an older storage version is migrated; version 1 knew one
    /// agent CLI, taken to be `agent_cli`.
    pub fn open(dir: &Path, agent_cli: AgentCli) -> Result<(Self, StateV3), StorageError> {
        let store = Self {
            dir: dir.to_path_buf(),
        };
        for dir in [CHATS_DIR, TODOS_DIR, CHECKPOINTS_DIR] {
            let dir = store.dir.join(dir);
            fs::create_dir_all(&dir).map_err(|source| StorageError::Io { path: dir, source })?;
        }
        let path = store.dir.join(STATE_FILE);
        let state = match fs::read(&path) {
            Ok(bytes) => parse_state(&path, &bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Stored::V3(StateV3::default()),
            Err(source) => return Err(StorageError::Io { path, source }),
        };
        let state = match state {
            Stored::V1(state) => {
                for chat in &state.chats {
                    store.repair_transcript(chat.id)?;
                }
                let state = store.migrate_v1(state, agent_cli)?;
                store.migrate_v2(state)?
            }
            Stored::V2(state) => {
                for chat in &state.chats {
                    store.repair_transcript(chat.id)?;
                }
                store.migrate_v2(state)?
            }
            Stored::V3(state) => {
                for chat in &state.chats {
                    store.repair_transcript(chat.id)?;
                }
                state
            }
        };
        Ok((store, state))
    }

    /// Converts storage version 2 to 3 and writes it: no subscriptions yet,
    /// so every chat runs on the agent CLIs' own default logins.
    fn migrate_v2(&self, state: StateV2) -> Result<StateV3, StorageError> {
        let state = StateV3 {
            next_id: state.next_id,
            repositories: state.repositories,
            subscriptions: Vec::new(),
            host_accounts: Vec::new(),
            pending_removals: Vec::new(),
            chats: state
                .chats
                .into_iter()
                .map(|chat| ChatV3 {
                    id: chat.id,
                    repository: chat.repository,
                    working_directory: chat.working_directory,
                    agent_cli: chat.agent_cli,
                    agent_sessions: chat.agent_sessions,
                    handoff: chat.handoff,
                    worktree: chat.worktree,
                    done: chat.done,
                    status_changed: chat.status_changed,
                    permission_mode: chat.permission_mode,
                    subscriptions: Vec::new(),
                    usage_limit: None,
                    held: Vec::new(),
                    worktree_removed: false,
                    pull_request: None,
                    auto_fix: AutoFixV3::default(),
                })
                .collect(),
        };
        self.save(&state)?;
        Ok(state)
    }

    /// Converts storage version 1 to 2. Each transcript is replaced
    /// atomically, and `state.json` is written only after the migration to
    /// the current version, so a crash midway leaves version 1, which
    /// migrates again: version 1 reads converted lines.
    fn migrate_v1(&self, state: StateV1, agent_cli: AgentCli) -> Result<StateV2, StorageError> {
        for chat in &state.chats {
            let path = self.transcript_path(chat.id);
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(source) => return Err(StorageError::Io { path, source }),
            };
            let mut converted = Vec::new();
            for line in text.lines() {
                let entry =
                    match serde_json::from_str(line).map_err(|source| StorageError::Corrupt {
                        path: path.clone(),
                        source,
                    })? {
                        TranscriptEntryV1::UserMessage { text } => {
                            TranscriptEntry::UserMessage { text }
                        }
                        TranscriptEntryV1::Agent { event } => {
                            TranscriptEntry::Agent { agent_cli, event }
                        }
                    };
                serde_json::to_writer(&mut converted, &entry).map_err(|source| {
                    StorageError::Io {
                        path: path.clone(),
                        source: source.into(),
                    }
                })?;
                converted.push(b'\n');
            }
            replace(&path, &converted)?;
        }
        let state = StateV2 {
            next_id: state.next_id,
            repositories: state.repositories,
            chats: state
                .chats
                .into_iter()
                .map(|chat| ChatV2 {
                    id: chat.id,
                    repository: chat.repository,
                    working_directory: chat.working_directory,
                    agent_cli,
                    agent_sessions: chat
                        .agent_session
                        .map(|id| AgentSessionV2 {
                            agent_cli,
                            id,
                            known: 0,
                        })
                        .into_iter()
                        .collect(),
                    handoff: None,
                    worktree: false,
                    done: false,
                    status_changed: 0,
                    permission_mode: PermissionMode::default(),
                })
                .collect(),
        };
        Ok(state)
    }

    /// Replaces `state.json` atomically: a crash leaves the old or the new
    /// state, never a mix.
    pub fn save(&self, state: &StateV3) -> Result<(), StorageError> {
        let path = self.dir.join(STATE_FILE);
        let mut bytes = serde_json::to_vec_pretty(&VersionedRef {
            version: if state.pending_removals.is_empty() {
                VERSION
            } else {
                CLEANUP_VERSION
            },
            state,
        })
        .map_err(|source| StorageError::Io {
            path: path.clone(),
            source: source.into(),
        })?;
        bytes.push(b'\n');
        replace(&path, &bytes)
    }

    /// Appends an entry to a chat's transcript.
    pub fn append(&self, chat: u64, entry: &TranscriptEntry) -> Result<(), StorageError> {
        self.append_with(chat, entry, File::write_all)
    }

    /// [`Store::append`] with the write itself passed in, so a test can make
    /// it fail halfway.
    fn append_with(
        &self,
        chat: u64,
        entry: &TranscriptEntry,
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<(), StorageError> {
        let path = self.transcript_path(chat);
        let io_error = |source| StorageError::Io {
            path: path.clone(),
            source,
        };
        let mut line = serde_json::to_vec(entry).map_err(|source| io_error(source.into()))?;
        line.push(b'\n');
        // One write per line: a crash can only cut off the last line,
        // which `repair_transcript` removes on the next start.
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(io_error)?;
        let complete = file.metadata().map_err(io_error)?.len();
        let Err(error) = write(&mut file, &line) else {
            return Ok(());
        };
        drop(file);
        // A failed write (a full disk) can leave part of the line behind;
        // the next entry would run into it. Cut it off again. The append
        // handle cannot shorten the file on every platform, so reopen it.
        if let Err(repair) = OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(complete))
        {
            tracing::warn!(
                path = %path.display(),
                error = %repair,
                "could not cut off a partly written transcript line"
            );
        }
        Err(io_error(error))
    }

    /// Reads a chat's transcript; a chat without one has an empty one.
    pub fn transcript(&self, chat: u64) -> Result<Vec<TranscriptEntry>, StorageError> {
        let path = self.transcript_path(chat);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(StorageError::Io { path, source }),
        };
        text.lines()
            .map(|line| {
                serde_json::from_str(line).map_err(|source| StorageError::Corrupt {
                    path: path.clone(),
                    source,
                })
            })
            .collect()
    }

    /// Reads a chat's todo list; a chat without one has an empty one.
    pub fn todos(&self, chat: u64) -> Result<TodoListV1, StorageError> {
        let path = self.todos_path(chat);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|source| StorageError::Corrupt { path, source }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(TodoListV1::default()),
            Err(source) => Err(StorageError::Io { path, source }),
        }
    }

    /// Replaces a chat's todo list atomically.
    pub fn save_todos(&self, chat: u64, todos: &TodoListV1) -> Result<(), StorageError> {
        let path = self.todos_path(chat);
        let mut bytes = serde_json::to_vec_pretty(todos).map_err(|source| StorageError::Io {
            path: path.clone(),
            source: source.into(),
        })?;
        bytes.push(b'\n');
        replace(&path, &bytes)
    }

    fn todos_path(&self, chat: u64) -> PathBuf {
        self.dir.join(TODOS_DIR).join(format!("{chat}.json"))
    }

    /// Reads a chat's checkpoints; a chat without the file has none.
    pub fn checkpoints(&self, chat: u64) -> Result<CheckpointsV1, StorageError> {
        let path = self.checkpoints_path(chat);
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|source| StorageError::Corrupt { path, source }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CheckpointsV1::default()),
            Err(source) => Err(StorageError::Io { path, source }),
        }
    }

    /// Replaces a chat's checkpoints atomically.
    pub fn save_checkpoints(
        &self,
        chat: u64,
        checkpoints: &CheckpointsV1,
    ) -> Result<(), StorageError> {
        let path = self.checkpoints_path(chat);
        let mut bytes =
            serde_json::to_vec_pretty(checkpoints).map_err(|source| StorageError::Io {
                path: path.clone(),
                source: source.into(),
            })?;
        bytes.push(b'\n');
        replace(&path, &bytes)
    }

    fn checkpoints_path(&self, chat: u64) -> PathBuf {
        self.dir.join(CHECKPOINTS_DIR).join(format!("{chat}.json"))
    }

    /// Root data directory managed by this store.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Removes a last line that a crash cut off, so the next entry starts
    /// on a line of its own.
    fn repair_transcript(&self, chat: u64) -> Result<(), StorageError> {
        let path = self.transcript_path(chat);
        let io_error = |source| StorageError::Io {
            path: path.clone(),
            source,
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(source) => return Err(io_error(source)),
        };
        if bytes.is_empty() || bytes.ends_with(b"\n") {
            return Ok(());
        }
        let complete = bytes
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |i| i + 1);
        OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(u64::try_from(complete).map_err(io::Error::other)?))
            .map_err(io_error)
    }

    /// The path of a file directly in the data directory.
    pub fn file_path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Reads a file directly in the data directory; `None` when there is
    /// none.
    pub fn read_file(&self, name: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let path = self.file_path(name);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(StorageError::Io { path, source }),
        }
    }

    /// Replaces a file directly in the data directory atomically with
    /// `value` as JSON.
    pub fn write_json(&self, name: &str, value: &impl Serialize) -> Result<(), StorageError> {
        let path = self.file_path(name);
        let mut bytes = serde_json::to_vec_pretty(value).map_err(|source| StorageError::Io {
            path: path.clone(),
            source: source.into(),
        })?;
        bytes.push(b'\n');
        replace(&path, &bytes)
    }

    /// The directory that holds one directory per subscription.
    pub fn subscriptions_dir(&self) -> PathBuf {
        self.dir.join(SUBSCRIPTIONS_DIR)
    }

    pub fn host_accounts_dir(&self) -> PathBuf {
        self.dir.join(HOST_ACCOUNTS_DIR)
    }

    /// Stores the repository's last `repo-check` result.
    pub fn save_repo_check(&self, repository: u64, outcome: &Outcome) -> Result<(), StorageError> {
        let dir = self.dir.join(REPO_CHECKS_DIR);
        fs::create_dir_all(&dir).map_err(|source| StorageError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = self.repo_check_path(repository);
        let mut bytes = serde_json::to_vec_pretty(&RepoCheckRef {
            version: REPO_CHECK_VERSION,
            outcome,
        })
        .map_err(|source| StorageError::Io {
            path: path.clone(),
            source: source.into(),
        })?;
        bytes.push(b'\n');
        replace(&path, &bytes)
    }

    /// The repository's last `repo-check` result; `None` if it never ran.
    pub fn repo_check(&self, repository: u64) -> Result<Option<Outcome>, StorageError> {
        let path = self.repo_check_path(repository);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(StorageError::Io { path, source }),
        };
        let corrupt = |source| StorageError::Corrupt {
            path: path.clone(),
            source,
        };
        let stored: StoredRepoCheck = serde_json::from_slice(&bytes).map_err(corrupt)?;
        if stored.version != REPO_CHECK_VERSION {
            return Err(StorageError::UnsupportedVersion {
                found: stored.version,
                supported: REPO_CHECK_VERSION,
            });
        }
        serde_json::from_value(stored.outcome)
            .map(Some)
            .map_err(corrupt)
    }

    fn repo_check_path(&self, repository: u64) -> PathBuf {
        self.dir
            .join(REPO_CHECKS_DIR)
            .join(format!("{repository}.json"))
    }

    fn transcript_path(&self, chat: u64) -> PathBuf {
        self.dir.join(CHATS_DIR).join(format!("{chat}.jsonl"))
    }
}

/// Replaces a file atomically: write a temporary file, then rename it.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    let io_error = |source| StorageError::Io {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::create(&temporary).map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    fs::rename(&temporary, path).map_err(io_error)
}

/// The state as stored, in its storage version.
enum Stored {
    V1(StateV1),
    V2(StateV2),
    V3(StateV3),
}

fn parse_state(path: &Path, bytes: &[u8]) -> Result<Stored, StorageError> {
    let corrupt = |source| StorageError::Corrupt {
        path: path.to_path_buf(),
        source,
    };
    let Versioned { version } = serde_json::from_slice(bytes).map_err(corrupt)?;
    match version {
        // A new version gets a variant of `Stored`; `Store::open` migrates
        // the older ones to the current one.
        1 => Ok(Stored::V1(
            serde_json::from_slice::<VersionedV1>(bytes)
                .map_err(corrupt)?
                .state,
        )),
        2 => Ok(Stored::V2(
            serde_json::from_slice::<VersionedV2>(bytes)
                .map_err(corrupt)?
                .state,
        )),
        // Versions 3, 4 and 5 (pending cleanup) all share `VersionedV3`'s shape.
        3 | VERSION | CLEANUP_VERSION => Ok(Stored::V3(
            serde_json::from_slice::<VersionedV3>(bytes)
                .map_err(corrupt)?
                .state,
        )),
        found => Err(StorageError::UnsupportedVersion {
            found,
            supported: CLEANUP_VERSION,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> TranscriptEntry {
        TranscriptEntry::UserMessage {
            text: text.to_owned(),
        }
    }

    /// A write that stops halfway through the line, as on a full disk.
    fn half_then_disk_full(file: &mut File, line: &[u8]) -> io::Result<()> {
        file.write_all(&line[..line.len() / 2])?;
        Err(io::Error::new(io::ErrorKind::StorageFull, "disk full"))
    }

    #[test]
    fn version_3_data_loads_and_is_saved_as_version_4() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut state) = Store::open(dir.path(), AgentCli::ClaudeCode).unwrap();
        state.next_id = 7;
        store.save(&state).unwrap();
        let path = dir.path().join(STATE_FILE);
        let mut stored: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        stored["version"] = 3.into();
        fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();

        let (store, state) = Store::open(dir.path(), AgentCli::ClaudeCode).unwrap();
        store.save(&state).unwrap();

        assert_eq!(state.next_id, 7);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["version"], 4);
    }

    #[test]
    fn a_failed_append_leaves_no_fragment_for_the_next_one() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(dir.path(), AgentCli::ClaudeCode).unwrap();
        store.append(1, &message("first")).unwrap();

        let failed = store.append_with(1, &message("lost"), half_then_disk_full);
        assert!(matches!(failed, Err(StorageError::Io { .. })));
        store.append(1, &message("after")).unwrap();

        assert_eq!(
            store.transcript(1).unwrap(),
            [message("first"), message("after")]
        );
    }
}
