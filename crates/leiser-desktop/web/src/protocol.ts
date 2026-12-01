// The harness service's local interface, as it arrives over Tauri.
// Mirrors `crates/leiser-service/src/protocol.rs`; keep both in step.

export type RepositoryId = number;
export type ChatId = number;
export type SubscriptionId = number;
export type HostAccountId = number;
export type GitHostKind = "github" | "gitlab";

export type Provider = "anthropic" | "openai" | "google";
export type SubscriptionKind = "login" | "api_key";
export type SignIn = { type: "login" } | { type: "api_key"; api_key: string };
export type LoginOutcome = { type: "signed_in" } | { type: "failed"; reason: string };
export type TodoId = number;

export type AgentCli = "claude_code" | "codex" | "gemini";
export type Checkout =
  | { type: "main" }
  | { type: "new_worktree" }
  | { type: "worktree"; chat: ChatId };
export type ChatStatus = "working" | "waiting_for_you" | "done";
export type PermissionMode = "supervised" | "auto_accept_edits" | "auto" | "full_access";
export type QueueReason = "requested" | "steer_unsupported" | "setting_up";
export type RepositoryScript = "setup" | "done";

/** What the developer chose for a new chat instead of its repository's defaults. */
export interface ChatSettings {
  /** The provider whose agent CLI the chat starts on, and its subscription there. */
  start_on?: StartOn | null;
  permission_mode?: PermissionMode | null;
}

/** A provider's subscription, or its agent CLI's default login (`null`). */
export interface StartOn {
  provider: Provider;
  subscription: SubscriptionId | null;
}

export type Command =
  | { type: "add_repository"; path: string }
  | { type: "start_chat"; repository: RepositoryId; checkout?: Checkout; settings?: ChatSettings }
  | { type: "read_chat_defaults"; repository: RepositoryId }
  | { type: "send_message"; chat: ChatId; text: string }
  | { type: "change_agent_cli"; chat: ChatId; agent_cli: AgentCli }
  | { type: "queue_message"; chat: ChatId; text: string }
  | { type: "steer_message"; chat: ChatId; text: string }
  | { type: "interrupt_turn"; chat: ChatId }
  | { type: "mark_chat_done"; chat: ChatId }
  | { type: "change_permission_mode"; chat: ChatId; permission_mode: PermissionMode }
  | { type: "answer_request"; chat: ChatId; request: string; answer: Answer }
  | { type: "list_repositories" }
  | { type: "list_chats" }
  | { type: "read_chat"; chat: ChatId }
  | { type: "add_subscription"; provider: Provider; name: string; sign_in: SignIn }
  | { type: "rename_subscription"; subscription: SubscriptionId; name: string }
  | { type: "remove_subscription"; subscription: SubscriptionId }
  | { type: "log_in"; subscription: SubscriptionId }
  | { type: "answer_login"; subscription: SubscriptionId; answer: string }
  | { type: "list_subscriptions" }
  | { type: "set_interchangeable"; subscription: SubscriptionId; interchangeable: boolean }
  | { type: "continue_on_subscription"; chat: ChatId; subscription: SubscriptionId | null }
  | {
      type: "change_subscription";
      chat: ChatId;
      provider: Provider;
      subscription: SubscriptionId | null;
    }
  | {
      type: "add_host_account";
      name: string;
      kind: GitHostKind;
      git_host: string;
      login: string;
      author: CommitAuthor;
    }
  | { type: "remove_host_account"; host_account: HostAccountId }
  | { type: "log_in_host_account"; host_account: HostAccountId }
  | { type: "list_host_accounts" }
  | { type: "push"; chat: ChatId }
  | { type: "open_pull_request"; chat: ChatId; title: string; body: string }
  | { type: "check_pull_request"; chat: ChatId }
  | { type: "set_auto_fix"; chat: ChatId; on: boolean }
  | { type: "remove_worktree"; chat: ChatId }
  | { type: "run_repo_check"; repository: RepositoryId }
  | { type: "read_repo_check"; repository: RepositoryId }
  | { type: "read_wayfinder_maps"; repository: RepositoryId }
  | { type: "queue"; command: QueueCommand }
  | { type: "read_service_status" }
  | { type: "list_todos"; chat: ChatId }
  | { type: "add_todo"; chat: ChatId; text: string }
  | { type: "set_todo_done"; chat: ChatId; todo: TodoId; done: boolean }
  | { type: "remove_todo"; chat: ChatId; todo: TodoId }
  | { type: "list_cli_extensions"; repository: RepositoryId }
  | { type: "read_cli_extension_file"; repository: RepositoryId; file: string }
  | {
      type: "save_cli_extension_file";
      repository: RepositoryId;
      file: string;
      text: string;
      previous: string;
    }
  | { type: "list_checkpoints"; chat: ChatId }
  | { type: "read_diff"; chat: ChatId; range: DiffRange }
  | { type: "restore_checkpoint"; chat: ChatId; turn: number; moment: CheckpointMoment }
  | { type: "read_provenance"; chat: ChatId };

export type EffectDomain = "repository" | "runtime" | "external";
export type SafeOutcome =
  | "positive"
  | "negative"
  | "unknown"
  | "stale"
  | "not_established"
  | "escalated";

export type RecoveryAction =
  | { mode: "retry" }
  | { mode: "restore_checkpoint"; commit: string }
  | { mode: "compensate"; operation: string }
  | { mode: "stop_and_escalate"; reason: string };

export type ProvenanceKind =
  | { kind: "request"; reference: string }
  | { kind: "edit"; path: string }
  | { kind: "checkpoint_captured"; commit: string }
  | { kind: "verification"; command: string; outcome: SafeOutcome }
  | { kind: "external_effect"; description: string; outcome: SafeOutcome }
  | { kind: "rollback"; to_commit: string };

export interface ProvenanceRecord {
  seq: number;
  token: number;
  recorded_at_ms: number;
  domain: EffectDomain;
  kind: ProvenanceKind;
  rolled_back: boolean;
}

export type DiffRange = { type: "turn"; turn: number } | { type: "branch" };
export type CheckpointMoment = "before" | "after";

/** The checkpoints of one turn: commits under hidden git refs. */
export interface TurnCheckpoints {
  turn: number;
  /** The first line of the message that started the turn. */
  title: string;
  before: string;
  /** `null` while the turn runs, or when the service stopped before it ended. */
  after: string | null;
}

export interface FileDiff {
  path: string;
  change: FileChange;
  patch: Patch;
}

export type FileChange =
  | { type: "added" }
  | { type: "modified" }
  | { type: "deleted" }
  | { type: "renamed"; from: string };

export type Patch =
  | { type: "text"; hunks: Hunk[] }
  | { type: "binary" }
  | { type: "too_large"; lines: number };

export interface Hunk {
  section: string;
  lines: DiffLine[];
}

export type DiffLine =
  | { type: "context"; old: number; new: number; text: string }
  | { type: "added"; new: number; text: string }
  | { type: "removed"; old: number; text: string };

export type Response =
  | { type: "repository_added"; repository: RepositoryId }
  | { type: "chat_started"; chat: ChatId }
  | {
      type: "chat_defaults";
      agent_cli: AgentCli;
      permission_mode: PermissionMode;
      /** The default subscription of `agent_cli`'s provider; `null`: its default login. */
      subscription: SubscriptionId | null;
    }
  | { type: "message_sent" }
  | { type: "message_queued"; reason: QueueReason }
  | { type: "message_steered" }
  | { type: "interrupt_requested" }
  | { type: "agent_cli_changed" }
  | { type: "chat_marked_done" }
  | { type: "permission_mode_changed" }
  | { type: "request_answered" }
  | { type: "repositories"; repositories: RepositoryOverview[] }
  | { type: "chats"; chats: ChatOverview[] }
  | {
      type: "chat";
      status: ChatStatus;
      branch: Branch;
      permission_mode: PermissionMode;
      applied_permission_mode: PermissionMode;
      open_requests: string[];
      agent_cli: AgentCli;
      subscription: SubscriptionId | null;
      host_account: HostAccountBinding;
      commit_author: CommitAuthor | null;
      usage_limit: UsageLimit | null;
      /** Missing from services older than pull requests. */
      place?: ChatPlace;
      pull_request?: PullRequest | null;
      /** Missing from services older than auto-fix. */
      auto_fix?: AutoFix;
      transcript: TranscriptEntry[];
    }
  | { type: "subscription_added"; subscription: SubscriptionId }
  | { type: "subscription_renamed" }
  | { type: "subscription_removed" }
  | { type: "login_started" }
  | { type: "login_answered" }
  | { type: "subscriptions"; subscriptions: SubscriptionOverview[] }
  | { type: "subscription_changed" }
  | { type: "host_account_added"; host_account: HostAccountId }
  | { type: "host_account_removed" }
  | { type: "host_account_login_started" }
  | { type: "host_accounts"; host_accounts: HostAccountOverview[] }
  | { type: "pushed"; branch: string }
  | { type: "pull_request_opened"; pull_request: PullRequest }
  | { type: "pull_request"; pull_request: PullRequest }
  | { type: "worktree_removed" }
  | { type: "auto_fix_set"; auto_fix: AutoFix }
  | { type: "interchangeable_set" }
  | { type: "continued_on_subscription" }
  | { type: "repo_check_started" }
  | { type: "repo_check"; check: RepoCheck }
  | { type: "wayfinder_maps"; maps: WayfinderMaps }
  | { type: "queue"; answer: QueueAnswer }
  | { type: "service_status"; version: string; update_waiting: boolean }
  | { type: "todos"; todos: Todo[] }
  | { type: "todo_added"; todo: TodoId }
  | { type: "todo_updated" }
  | { type: "todo_removed" }
  | { type: "cli_extensions"; extensions: CliExtension[]; unreadable: UnreadableCliExtensionFile[] }
  | { type: "cli_extension_file"; text: string }
  | { type: "cli_extension_file_saved" }
  | { type: "checkpoints"; branch_base: string; turns: TurnCheckpoints[] }
  | { type: "diff"; files: FileDiff[] }
  | { type: "checkpoint_restored" }
  | { type: "provenance"; records: ProvenanceRecord[]; recommended_recovery: RecoveryAction | null };

export type CommandError =
  | { type: "not_a_git_repository"; path: string }
  | { type: "queue"; error: QueueError }
  | { type: "unknown_repository"; repository: RepositoryId }
  | { type: "unknown_chat"; chat: ChatId }
  | { type: "chat_in_another_repository"; chat: ChatId }
  | { type: "not_in_a_worktree"; chat: ChatId }
  | { type: "setting_up"; chat: ChatId }
  | { type: "worktree"; reason: string }
  | { type: "repository_config"; reason: string }
  | { type: "turn_running"; chat: ChatId }
  | { type: "no_turn_running"; chat: ChatId }
  | { type: "unknown_request"; chat: ChatId; request: string }
  | { type: "answer_does_not_fit"; chat: ChatId; request: string }
  | { type: "agent_cli_not_configured"; agent_cli: AgentCli }
  | { type: "agent_cli"; reason: string }
  | { type: "empty_todo" }
  | { type: "unknown_todo"; chat: ChatId; todo: TodoId }
  | { type: "storage"; reason: string }
  | { type: "unknown_subscription"; subscription: SubscriptionId }
  | { type: "unknown_subscription_name"; provider: Provider; name: string }
  | { type: "subscription_name_taken"; provider: Provider; name: string }
  | { type: "empty_subscription_name" }
  | { type: "empty_api_key" }
  | { type: "wrong_provider"; subscription: SubscriptionId; provider: Provider }
  | { type: "not_a_login_subscription"; subscription: SubscriptionId }
  | { type: "subscription_setup"; reason: string }
  | { type: "no_login_running"; subscription: SubscriptionId }
  | { type: "keychain"; reason: string }
  | { type: "repository_config"; reason: string }
  | { type: "unknown_host_account"; host_account: HostAccountId }
  | { type: "unknown_host_account_name"; name: string }
  | { type: "host_account_name_taken"; name: string }
  | { type: "empty_host_account_field"; field: string }
  | { type: "host_account_setup"; reason: string }
  | { type: "no_host_account"; repository: RepositoryId }
  | { type: "host_account_mismatch"; name: string; git_host: string; expected: string; actual: string }
  | { type: "host_account_unverified"; name: string; reason: string }
  | { type: "no_branch"; chat: ChatId }
  | { type: "push_failed"; reason: string }
  | { type: "protected_branch"; branch: string }
  | { type: "force_push"; branch: string }
  | { type: "ai_attribution"; commit: string; line: string }
  | { type: "pull_request_exists"; chat: ChatId; number: number }
  | { type: "pull_request_opening"; chat: ChatId }
  | { type: "empty_pull_request_title" }
  | { type: "no_pull_request"; chat: ChatId }
  | { type: "pull_request_not_merged"; chat: ChatId; number: number }
  | { type: "pull_request_failed"; reason: string }
  | { type: "no_base_branch" }
  | { type: "worktree_removed"; chat: ChatId }
  | { type: "worktree_has_changes"; chat: ChatId }
  | { type: "worktree_has_unpushed_commits"; chat: ChatId }
  | { type: "repo_check_not_configured" }
  | { type: "repo_check_running"; repository: RepositoryId }
  | { type: "not_a_cli_extension_file"; file: string }
  | { type: "unknown_checkpoint"; chat: ChatId; turn: number; moment: CheckpointMoment }
  | { type: "checkpoint"; reason: string }
  | { type: "cli_extension_file_changed"; file: string }
  | { type: "invalid_cli_extension_file"; file: string; reason: string }
  | { type: "cli_extension_file_access"; file: string; reason: string }
  | { type: "no_usage_limit"; chat: ChatId }
  | { type: "service_stopped" }
  | { type: "unreadable_command" };

/** A rule of `repo-check`, such as `D3`. */
export type CheckId = string;

export type RepoCheck =
  | { state: "not_run" }
  | { state: "running" }
  | { state: "done"; report: RepoCheckReport; opt_outs: OptOuts }
  | { state: "unreadable"; reason: string; output: string }
  | { state: "failed"; reason: string };

export interface RepoCheckReport {
  commit: string | null;
  summary: string;
  must: Finding[];
  should: Finding[];
}

export interface Finding {
  title: string;
  checks: CheckId[];
  details: string;
}

export type OptOuts =
  | { type: "applied"; checks: SwitchedOffCheck[] }
  | { type: "unreadable"; reason: string };

export interface SwitchedOffCheck {
  check: CheckId;
  reason: string;
}

export interface RepositoryOverview {
  repository: RepositoryId;
  name: string;
  path: string;
}

export interface CommitAuthor {
  name: string;
  email: string;
}

export interface HostAccountOverview {
  host_account: HostAccountId;
  name: string;
  kind: GitHostKind;
  git_host: string;
  login: string;
  author: CommitAuthor;
  config_dir: string;
  logging_in: boolean;
}

/** The host account a repository's `.leiser/config.toml` binds it to. */
export type HostAccountBinding =
  | { type: "unbound" }
  | {
      type: "bound";
      host_account: HostAccountId;
      name: string;
      kind: GitHostKind;
      git_host: string;
      login: string;
    }
  | { type: "unknown"; name: string }
  | { type: "unreadable"; reason: string };

export interface SubscriptionOverview {
  subscription: SubscriptionId;
  provider: Provider;
  name: string;
  kind: SubscriptionKind;
  home: string;
  logging_in: boolean;
  /** Chats may move to and from it by themselves at a usage limit. */
  interchangeable: boolean;
}

/** The usage limit a chat's last turn stopped at. */
export interface UsageLimit {
  limit: string;
  /** `null`: the agent CLI's own default login. */
  subscription: SubscriptionId | null;
  resets_in_seconds: number | null;
}

/** Where a chat works. */
export type ChatPlace = "main_checkout" | "worktree" | "removed_worktree";

export type PullRequestState = "open" | "merged" | "closed";

export interface PullRequest {
  number: number;
  url: string;
  head: string;
  base: string;
  state: PullRequestState;
}

/** A repository's open wayfinder maps, as the harness last read them from the git host. */
export type WayfinderMaps =
  | { type: "not_read" }
  | { type: "unavailable"; reason: string }
  /** Newest first. */
  | { type: "read"; maps: WayfinderMap[] };

export interface WayfinderMap {
  number: number;
  title: string;
  url: string;
  /** In map order: the first frontier ticket is the next to take. */
  tickets: Ticket[];
}

export interface Ticket {
  number: number;
  title: string;
  url: string;
  /** From its `wayfinder:<type>` label; `null` without one. */
  ticket_type: TicketType | null;
  state: TicketState;
  /** The tickets of the same map that block this one, open or closed. */
  blocked_by: number[];
}

export type TicketType = "research" | "prototype" | "grilling" | "task";

/** An issue on the git host, in the repository or in another one. */
export type IssueRef =
  | { type: "here"; number: number }
  | { type: "elsewhere"; repository: string; number: number };

export type TicketState =
  | { type: "closed" }
  | { type: "claimed"; assignees: string[] }
  | { type: "blocked"; open_blockers: IssueRef[] }
  | { type: "frontier" };

/** Whether the harness watches the chat's open pull request and fixes it. */
export type AutoFix = { type: "on" } | { type: "off" } | { type: "stopped"; reason: AutoFixStop };

export type AutoFixStop =
  | { type: "no_progress"; attempts: number }
  | { type: "check_failed_again"; name: string }
  | { type: "conflict_again" }
  | { type: "push_failed"; reason: string }
  | { type: "poll_failed"; reason: string };

export type AutoFixTrigger =
  | { type: "check_failed"; name: string; url: string }
  | { type: "conflict"; base: string }
  | { type: "comment"; author: string; body: string; location: CommentLocation | null };

/** Where in a pull request's files a comment is. */
export interface CommentLocation {
  path: string;
  line: number | null;
}

export interface ChatOverview {
  chat: ChatId;
  repository: RepositoryId;
  title: string | null;
  status: ChatStatus;
  /** The worktree the chat works in; `null` in the main checkout. */
  worktree: string | null;
}

export interface Todo {
  id: TodoId;
  text: string;
  done: boolean;
}

/** A skill, MCP server, hook or instruction file an agent CLI loads. */
export interface CliExtension {
  agent_cli: AgentCli;
  kind: CliExtensionKind;
  name: string;
  /** Where the agent CLI loads it from, relative to the repository. */
  path: string;
  /** The file that holds it, symlinks resolved; read and save by this. */
  file: string;
}

export type CliExtensionKind =
  | { type: "instruction_file"; imported_by: string | null }
  | { type: "skill"; description: string | null }
  | { type: "mcp_server"; launch: string | null }
  | { type: "hook"; matcher: string | null; commands: string[] };

export interface UnreadableCliExtensionFile {
  agent_cli: AgentCli;
  path: string;
  file: string;
  reason: string;
}

export type Branch =
  | { type: "named"; name: string }
  | { type: "detached"; commit: string }
  | { type: "unknown" };

export type TranscriptEntry =
  | { type: "user_message"; text: string }
  | { type: "agent"; agent_cli: AgentCli; event: AgentEvent }
  | { type: "script_finished"; script: RepositoryScript; exit_code: number | null; output: string }
  | { type: "answer"; request: string; answer: Answer }
  | {
      type: "continued_on_subscription";
      provider: Provider;
      subscription: SubscriptionId | null;
      automatic: boolean;
    }
  | { type: "auto_fix_triggered"; pull_request: number; triggers: AutoFixTrigger[] }
  | { type: "auto_fix_stopped"; reason: AutoFixStop };

export type Answer =
  | { type: "approve" }
  | { type: "decline"; feedback: string | null }
  | { type: "answers"; answers: Record<string, string[]> };

export interface Question {
  id: string;
  header: string;
  question: string;
  options: QuestionOption[];
  multi_select: boolean;
}

export interface QuestionOption {
  label: string;
  description: string;
}

export type AgentEvent =
  | { type: "message"; text: string }
  | { type: "tool_call"; name: string; detail: string }
  | { type: "tool_result"; name: string; output: string }
  | { type: "command_finished"; command: string; exit_code: number | null; output: string }
  | { type: "approval_requested"; request: string; description: string }
  | { type: "question_asked"; request: string; questions: Question[] }
  | { type: "usage_limit_reached"; limit: string; resets_in_seconds: number | null }
  | { type: "turn_ended" }
  | { type: "turn_interrupted" }
  | { type: "turn_failed"; reason: string }
  | { type: "session_ended" };

export type ServiceEvent =
  | { type: "agent"; chat: ChatId; event: AgentEvent }
  | { type: "message_queued"; chat: ChatId; text: string; reason: QueueReason }
  | { type: "message_steered"; chat: ChatId; text: string }
  | { type: "queued_message_sent"; chat: ChatId; text: string }
  | { type: "script_started"; chat: ChatId; script: RepositoryScript }
  | {
      type: "script_finished";
      chat: ChatId;
      script: RepositoryScript;
      exit_code: number | null;
      output: string;
    }
  | { type: "status_changed"; chat: ChatId; status: ChatStatus }
  | {
      type: "continued_on_subscription";
      chat: ChatId;
      provider: Provider;
      subscription: SubscriptionId | null;
      automatic: boolean;
    }
  | { type: "request_answered"; chat: ChatId; request: string; answer: Answer }
  | { type: "login_output"; subscription: SubscriptionId; text: string }
  | { type: "login_finished"; subscription: SubscriptionId; outcome: LoginOutcome }
  | { type: "host_account_login_output"; host_account: HostAccountId; text: string }
  | { type: "host_account_login_finished"; host_account: HostAccountId; outcome: LoginOutcome }
  | { type: "repo_check_started"; repository: RepositoryId }
  | { type: "repo_check_finished"; repository: RepositoryId }
  | { type: "wayfinder_maps_changed"; repository: RepositoryId }
  | { type: "queue_changed"; repository: RepositoryId }
  | { type: "todos_changed"; chat: ChatId; todos: Todo[] }
  | { type: "checkpoint_restored"; chat: ChatId; turn: number; moment: CheckpointMoment }
  | { type: "pull_request_changed"; chat: ChatId; pull_request: PullRequest }
  | { type: "worktree_removed"; chat: ChatId }
  | { type: "auto_fix_changed"; chat: ChatId; auto_fix: AutoFix }
  | {
      type: "auto_fix_triggered";
      chat: ChatId;
      pull_request: number;
      triggers: AutoFixTrigger[];
    }
  | { type: "service_update_waiting" };

/** The app's connection to the harness service (not part of the service's protocol). */
export type ServiceConnection =
  | { state: "connecting" }
  | { state: "connected"; service_version: string }
  | { state: "unavailable"; reason: string };

// ---- Task queue (`crates/leiser-service/src/queue.rs`) ----

export type QueueItemId = number;

/** What a queued task asks the agent to do. */
export type QueueTask = { type: "prompt"; text: string } | { type: "issue"; number: number };

/** How a repository's queue runs its tasks. */
export interface QueueSettings {
  /** How many tasks run at once, each in a worktree of its own. */
  concurrency: number;
  /** `null`: the service's default agent CLI. */
  agent_cli: AgentCli | null;
  /** `null`: the repository's permission mode. */
  permission_mode: PermissionMode | null;
}

export type QueueCommand =
  | { type: "read"; repository: RepositoryId }
  | {
      type: "enqueue";
      repository: RepositoryId;
      task: QueueTask;
      agent_cli: AgentCli | null;
      permission_mode: PermissionMode | null;
    }
  | { type: "move"; item: QueueItemId; to: number }
  | { type: "cancel"; item: QueueItemId }
  | { type: "remove"; item: QueueItemId }
  | { type: "pause"; repository: RepositoryId }
  | { type: "resume"; repository: RepositoryId }
  | { type: "change_settings"; repository: RepositoryId; settings: QueueSettings };

export type QueueAnswer =
  | { type: "queue"; queue: RepositoryQueue }
  | { type: "enqueued"; item: QueueItemId; queue: RepositoryQueue };

export interface RepositoryQueue {
  repository: RepositoryId;
  settings: QueueSettings;
  status: QueueStatus;
  /** Every task in line order. */
  items: QueueItem[];
}

export type QueueStatus =
  | { type: "idle" }
  | { type: "running" }
  | { type: "paused" }
  | { type: "waiting_for_usage_limits"; resets_in_seconds: number | null }
  | { type: "waiting_for_update" };

export interface QueueItem {
  item: QueueItemId;
  task: QueueTask;
  title: string;
  agent_cli: AgentCli | null;
  permission_mode: PermissionMode | null;
  state: QueueItemState;
}

export type QueueItemState =
  | { type: "queued" }
  | { type: "starting" }
  | { type: "running"; chat: ChatId; waiting_for_you: boolean }
  | { type: "needs_attention"; chat: ChatId | null; reason: AttentionReason }
  | { type: "completed"; chat: ChatId }
  | { type: "pull_request_ready"; chat: ChatId; number: number; url: string }
  | { type: "cancelled"; chat: ChatId | null };

export type AttentionReason =
  | { type: "start_failed"; reason: string }
  | { type: "turn_failed"; reason: string }
  | { type: "interrupted" }
  | { type: "session_ended" }
  | { type: "stopped" }
  | {
      type: "usage_limit";
      limit: string;
      subscription: SubscriptionId | null;
      resets_in_seconds: number | null;
    }
  | { type: "service_restarted" };

export type QueueError =
  | { type: "unknown_item"; item: QueueItemId }
  | { type: "empty_prompt" }
  | { type: "invalid_issue" }
  | { type: "invalid_concurrency"; concurrency: number; max: number }
  | { type: "not_queued"; item: QueueItemId }
  | { type: "still_active"; item: QueueItemId }
  | { type: "finished"; item: QueueItemId };
