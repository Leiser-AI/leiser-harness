// Talking to the harness service through the app's Rust side.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  AgentCli,
  Answer,
  AutoFix,
  Branch,
  ChatId,
  Checkout,
  ChatOverview,
  ChatPlace,
  ChatSettings,
  ChatStatus,
  CheckpointMoment,
  CliExtension,
  Command,
  CommandError,
  CommitAuthor,
  GitHostKind,
  HostAccountBinding,
  HostAccountId,
  HostAccountOverview,
  DiffRange,
  FileDiff,
  PermissionMode,
  ProvenanceRecord,
  Provider,
  PullRequest,
  QueueAnswer,
  QueueCommand,
  QueueError,
  QueueReason,
  RecoveryAction,
  RepoCheck,
  RepositoryId,
  RepositoryOverview,
  Response,
  ServiceConnection,
  ServiceEvent,
  SignIn,
  SubscriptionId,
  SubscriptionOverview,
  Todo,
  TodoId,
  TranscriptEntry,
  TurnCheckpoints,
  UnreadableCliExtensionFile,
  UsageLimit,
  WayfinderMaps,
} from "./protocol";

/** A chat as the service reports it. */
export interface ChatView {
  status: ChatStatus;
  branch: Branch;
  permissionMode: PermissionMode;
  appliedPermissionMode: PermissionMode;
  /** Approval requests and questions the running turn waits for, oldest first. */
  openRequests: string[];
  agentCli: AgentCli;
  /** `null`: the agent CLI's own default login. */
  subscription: SubscriptionId | null;
  hostAccount: HostAccountBinding;
  /** Who commits are made by where the chat works; `null` when git has no author. */
  commitAuthor: CommitAuthor | null;
  /** The usage limit the last turn stopped at, until the next turn. */
  usageLimit: UsageLimit | null;
  place: ChatPlace;
  /** The chat's pull request, as the harness last saw it. */
  pullRequest: PullRequest | null;
  /** Whether the harness fixes the chat's pull request by itself. */
  autoFix: AutoFix;
  transcript: TranscriptEntry[];
}

export const PERMISSION_MODE_NAMES: Record<PermissionMode, string> = {
  supervised: "Supervised",
  auto_accept_edits: "Auto-accept edits",
  auto: "Auto",
  full_access: "Full access",
};

export const AGENT_CLI_NAMES: Record<AgentCli, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
};

export const PROVIDER_NAMES: Record<Provider, string> = {
  anthropic: "Anthropic",
  openai: "OpenAI",
  google: "Google",
};

/** The provider whose subscriptions an agent CLI runs on. */
export const AGENT_CLI_PROVIDERS: Record<AgentCli, Provider> = {
  claude_code: "anthropic",
  codex: "openai",
  gemini: "google",
};

/** A command the service refused, with the reason it gave. */
export class ServiceError extends Error {
  constructor(readonly error: CommandError) {
    super(describe(error));
  }
}

function describe(error: CommandError): string {
  switch (error.type) {
    case "not_a_git_repository":
      return `Not a git repository: ${error.path}`;
    case "unknown_repository":
      return "The harness service does not know this repository.";
    case "unknown_chat":
      return "The harness service does not know this chat.";
    case "chat_in_another_repository":
      return "That chat belongs to another repository.";
    case "not_in_a_worktree":
      return "That chat works in the main checkout, not in a worktree.";
    case "setting_up":
      return "The chat's worktree is still being set up.";
    case "worktree":
      return `Could not create the chat's worktree: ${error.reason}`;
    case "repository_config":
      return `The repository's .leiser/config.toml cannot be used: ${error.reason}`;
    case "turn_running":
      return "A turn is running; queue the message or interrupt the turn.";
    case "no_turn_running":
      return "No turn is running.";
    case "unknown_request":
      return "The agent no longer waits for this answer.";
    case "answer_does_not_fit":
      return "This answer does not fit the request.";
    case "agent_cli_not_configured":
      return `${AGENT_CLI_NAMES[error.agent_cli]} is not set up in the harness service.`;
    case "agent_cli":
      return `The agent CLI failed: ${error.reason}`;
    case "empty_todo":
      return "A todo needs a text.";
    case "unknown_todo":
      return `Todo ${error.todo} no longer exists.`;
    case "storage":
      return `The harness service could not store the chat: ${error.reason}`;
    case "unknown_host_account":
      return "This host account was removed.";
    case "unknown_host_account_name":
      return `The repository's .leiser/config.toml names a host account "${error.name}" that is not registered. Add it under Host accounts.`;
    case "host_account_name_taken":
      return `A host account is already named "${error.name}".`;
    case "empty_host_account_field":
      return `A host account needs a ${error.field}.`;
    case "host_account_setup":
      return `Could not set up the host account: ${error.reason}`;
    case "no_host_account":
      return 'Push blocked: this repository is bound to no host account. Name one in its .leiser/config.toml, for example host_account = "Work GitHub".';
    case "host_account_mismatch":
      return `Push blocked: it would sign in to ${error.git_host} as ${error.actual}, but this repository is bound to host account "${error.name}" (${error.expected}). Log in to "${error.name}" again as ${error.expected}.`;
    case "host_account_unverified":
      return `Push blocked: could not check host account "${error.name}": ${error.reason}`;
    case "no_branch":
      return "No branch is checked out to push.";
    case "push_failed":
      return `The push failed: ${error.reason}`;
    case "protected_branch":
      return `Push blocked: ${error.branch} is a protected branch. Work on a branch of its own and open a pull request.`;
    case "force_push":
      return `Push blocked: it would overwrite commits on origin's ${error.branch} that this branch does not have (a force push). Bring those commits into the branch first, for example with a merge.`;
    case "ai_attribution":
      return `Push blocked: commit ${error.commit} carries AI attribution (${error.line}). Reword the commit without it.`;
    case "pull_request_exists":
      return `This chat already has pull request #${error.number}. Push to update it.`;
    case "pull_request_opening":
      return "The pull request is being opened.";
    case "empty_pull_request_title":
      return "A pull request needs a title.";
    case "no_pull_request":
      return "This chat has no pull request.";
    case "pull_request_not_merged":
      return `Pull request #${error.number} is not merged yet.`;
    case "pull_request_failed":
      return `The pull request failed: ${error.reason}`;
    case "no_base_branch":
      return "The repository has no base branch for a pull request. Set base_branch in its .leiser/config.toml.";
    case "worktree_removed":
      return "This chat's worktree was removed; the chat is read-only.";
    case "worktree_has_changes":
      return "The worktree has uncommitted changes. Commit or discard them first.";
    case "worktree_has_unpushed_commits":
      return "The worktree has commits that were never pushed. Push them first.";
    case "repo_check_not_configured":
      return "repo-check is not set up in the harness service.";
    case "repo_check_running":
      return "repo-check is already running in this repository.";
    case "not_a_cli_extension_file":
      return `${error.file} holds no CLI extension of this repository any more.`;
    case "cli_extension_file_changed":
      return `${error.file} changed since you opened it. Reload it, then edit again.`;
    case "invalid_cli_extension_file":
      return `Not saved: the agent CLI could not read ${error.file} any more. ${error.reason}`;
    case "cli_extension_file_access":
      return `Could not access ${error.file}: ${error.reason}`;
    case "queue":
      return describeQueueError(error.error);
    case "service_stopped":
      return "The harness service has stopped.";
    case "unreadable_command":
      return "The harness service could not read this command. It may be older than the app.";
    case "no_usage_limit":
      return "The chat's last turn did not stop at a usage limit.";
    case "unknown_subscription":
      return "This chat's subscription was removed. Choose another one in the top bar.";
    case "unknown_subscription_name":
      return `The repository's .leiser/config.toml names a ${PROVIDER_NAMES[error.provider]} subscription "${error.name}" that is not registered.`;
    case "subscription_name_taken":
      return `A ${PROVIDER_NAMES[error.provider]} subscription is already named "${error.name}".`;
    case "empty_subscription_name":
      return "A subscription needs a name.";
    case "empty_api_key":
      return "Enter the API key.";
    case "wrong_provider":
      return `That subscription is not a ${PROVIDER_NAMES[error.provider]} subscription.`;
    case "not_a_login_subscription":
      return "This subscription signs in with an API key, not by login.";
    case "no_login_running":
      return "The login has already ended. Start it again with Log in.";
    case "subscription_setup":
      return `Could not set up the subscription: ${error.reason}`;
    case "keychain":
      return `The OS keychain failed: ${error.reason}`;
    case "unknown_checkpoint":
      return `Turn ${error.turn} has no checkpoint ${error.moment} it.`;
    case "checkpoint":
      return `Git failed on the chat's checkpoints: ${error.reason}`;
  }
}

async function execute(command: Command): Promise<Response> {
  try {
    return await invoke<Response>("execute", { command });
  } catch (error) {
    // The app's Rust side rejects with the service's `CommandError`; any
    // other rejection (such as a broken bridge) arrives as a string.
    if (typeof error === "object" && error !== null && "type" in error) {
      throw new ServiceError(error as CommandError);
    }
    throw new Error(String(error));
  }
}

function unexpected(response: Response): never {
  throw new Error(`Unexpected answer from the harness service: ${response.type}`);
}

export async function addRepository(path: string): Promise<RepositoryId> {
  const response = await execute({ type: "add_repository", path });
  return response.type === "repository_added" ? response.repository : unexpected(response);
}

/**
 * Starts a chat; without a checkout, in a new worktree. What `settings`
 * leaves out comes from the repository's defaults.
 */
export async function startChat(
  repository: RepositoryId,
  checkout?: Checkout,
  settings?: ChatSettings,
): Promise<ChatId> {
  const response = await execute({ type: "start_chat", repository, checkout, settings });
  return response.type === "chat_started" ? response.chat : unexpected(response);
}

/** What a new chat in a repository starts with. */
export interface ChatDefaults {
  agentCli: AgentCli;
  permissionMode: PermissionMode;
  /** `null`: the agent CLI's own default login. */
  subscription: SubscriptionId | null;
}

/** What a new chat in the repository starts with when the developer chooses nothing else. */
export async function readChatDefaults(repository: RepositoryId): Promise<ChatDefaults> {
  const response = await execute({ type: "read_chat_defaults", repository });
  return response.type === "chat_defaults"
    ? {
        agentCli: response.agent_cli,
        permissionMode: response.permission_mode,
        subscription: response.subscription,
      }
    : unexpected(response);
}

export async function markChatDone(chat: ChatId): Promise<void> {
  const response = await execute({ type: "mark_chat_done", chat });
  if (response.type !== "chat_marked_done") unexpected(response);
}

export async function sendMessage(chat: ChatId, text: string): Promise<void> {
  const response = await execute({ type: "send_message", chat, text });
  if (response.type !== "message_sent") unexpected(response);
}

/** Queues the message for when the running turn ends. */
export async function queueMessage(chat: ChatId, text: string): Promise<QueueReason | null> {
  const response = await execute({ type: "queue_message", chat, text });
  if (response.type === "message_queued") return response.reason;
  // Without a running turn the service sends the message at once.
  return response.type === "message_sent" ? null : unexpected(response);
}

export async function interruptTurn(chat: ChatId): Promise<void> {
  const response = await execute({ type: "interrupt_turn", chat });
  if (response.type !== "interrupt_requested") unexpected(response);
}

/** Changes the chat's permission mode; it applies from the next turn. */
export async function changePermissionMode(chat: ChatId, mode: PermissionMode): Promise<void> {
  const response = await execute({ type: "change_permission_mode", chat, permission_mode: mode });
  if (response.type !== "permission_mode_changed") unexpected(response);
}

/** Answers an approval request or a question of the running turn. */
export async function answerRequest(chat: ChatId, request: string, answer: Answer): Promise<void> {
  const response = await execute({ type: "answer_request", chat, request, answer });
  if (response.type !== "request_answered") unexpected(response);
}

export async function listRepositories(): Promise<RepositoryOverview[]> {
  const response = await execute({ type: "list_repositories" });
  return response.type === "repositories" ? response.repositories : unexpected(response);
}

export async function listChats(): Promise<ChatOverview[]> {
  const response = await execute({ type: "list_chats" });
  return response.type === "chats" ? response.chats : unexpected(response);
}

export async function readChat(chat: ChatId): Promise<ChatView> {
  const response = await execute({ type: "read_chat", chat });
  return response.type === "chat"
    ? {
        status: response.status,
        branch: response.branch,
        permissionMode: response.permission_mode,
        appliedPermissionMode: response.applied_permission_mode,
        openRequests: response.open_requests,
        agentCli: response.agent_cli,
        subscription: response.subscription,
        hostAccount: response.host_account,
        commitAuthor: response.commit_author,
        usageLimit: response.usage_limit,
        place: response.place ?? "worktree",
        pullRequest: response.pull_request ?? null,
        autoFix: response.auto_fix ?? { type: "off" },
        transcript: response.transcript,
      }
    : unexpected(response);
}

export async function listSubscriptions(): Promise<SubscriptionOverview[]> {
  const response = await execute({ type: "list_subscriptions" });
  return response.type === "subscriptions" ? response.subscriptions : unexpected(response);
}

/** Registers a subscription; a login subscription's login starts at once. */
export async function addSubscription(
  provider: Provider,
  name: string,
  signIn: SignIn,
): Promise<SubscriptionId> {
  const response = await execute({ type: "add_subscription", provider, name, sign_in: signIn });
  return response.type === "subscription_added" ? response.subscription : unexpected(response);
}

export async function renameSubscription(subscription: SubscriptionId, name: string): Promise<void> {
  const response = await execute({ type: "rename_subscription", subscription, name });
  if (response.type !== "subscription_renamed") unexpected(response);
}

export async function removeSubscription(subscription: SubscriptionId): Promise<void> {
  const response = await execute({ type: "remove_subscription", subscription });
  if (response.type !== "subscription_removed") unexpected(response);
}

export async function logIn(subscription: SubscriptionId): Promise<void> {
  const response = await execute({ type: "log_in", subscription });
  if (response.type !== "login_started") unexpected(response);
}

/** Types a line, such as the code from the browser, into a running login. */
export async function answerLogin(subscription: SubscriptionId, answer: string): Promise<void> {
  const response = await execute({ type: "answer_login", subscription, answer });
  if (response.type !== "login_answered") unexpected(response);
}

export async function changeSubscription(
  chat: ChatId,
  provider: Provider,
  subscription: SubscriptionId | null,
): Promise<void> {
  const response = await execute({ type: "change_subscription", chat, provider, subscription });
  if (response.type !== "subscription_changed") unexpected(response);
}

export async function listHostAccounts(): Promise<HostAccountOverview[]> {
  const response = await execute({ type: "list_host_accounts" });
  return response.type === "host_accounts" ? response.host_accounts : unexpected(response);
}

export async function addHostAccount(
  name: string,
  kind: GitHostKind,
  gitHost: string,
  login: string,
  author: CommitAuthor,
): Promise<HostAccountId> {
  const response = await execute({
    type: "add_host_account",
    name,
    kind,
    git_host: gitHost,
    login,
    author,
  });
  return response.type === "host_account_added" ? response.host_account : unexpected(response);
}

export async function removeHostAccount(hostAccount: HostAccountId): Promise<void> {
  const response = await execute({ type: "remove_host_account", host_account: hostAccount });
  if (response.type !== "host_account_removed") unexpected(response);
}

/** Runs the git host's login (`gh auth login` or `glab auth login`) for the host account. */
export async function logInHostAccount(hostAccount: HostAccountId): Promise<void> {
  const response = await execute({ type: "log_in_host_account", host_account: hostAccount });
  if (response.type !== "host_account_login_started") unexpected(response);
}

/** Pushes the chat's branch and opens its pull request, after the host account check. */
export async function openPullRequest(chat: ChatId, title: string, body: string): Promise<PullRequest> {
  const response = await execute({ type: "open_pull_request", chat, title, body });
  return response.type === "pull_request_opened" ? response.pull_request : unexpected(response);
}

/** Asks the git host for the state of the chat's pull request. */
export async function checkPullRequest(chat: ChatId): Promise<PullRequest> {
  const response = await execute({ type: "check_pull_request", chat });
  return response.type === "pull_request" ? response.pull_request : unexpected(response);
}

/** Switches auto-fix of the chat's pull request on or off. */
export async function setAutoFix(chat: ChatId, on: boolean): Promise<AutoFix> {
  const response = await execute({ type: "set_auto_fix", chat, on });
  return response.type === "auto_fix_set" ? response.auto_fix : unexpected(response);
}

/** Removes the chat's worktree and local branch after its pull request was merged. */
export async function removeWorktree(chat: ChatId): Promise<void> {
  const response = await execute({ type: "remove_worktree", chat });
  if (response.type !== "worktree_removed") unexpected(response);
}

/** Pushes the chat's branch once the host account checks out; returns the branch. */
export async function push(chat: ChatId): Promise<string> {
  const response = await execute({ type: "push", chat });
  return response.type === "pushed" ? response.branch : unexpected(response);
}

export async function setInterchangeable(
  subscription: SubscriptionId,
  interchangeable: boolean,
): Promise<void> {
  const response = await execute({ type: "set_interchangeable", subscription, interchangeable });
  if (response.type !== "interchangeable_set") unexpected(response);
}

/** After a usage limit: continues the chat on another subscription. */
export async function continueOnSubscription(
  chat: ChatId,
  subscription: SubscriptionId | null,
): Promise<void> {
  const response = await execute({ type: "continue_on_subscription", chat, subscription });
  if (response.type !== "continued_on_subscription") unexpected(response);
}

/** Runs repo-check on the repository again; it only reads. */
export async function runRepoCheck(repository: RepositoryId): Promise<void> {
  const response = await execute({ type: "run_repo_check", repository });
  if (response.type !== "repo_check_started") unexpected(response);
}

/** The repository's last repo-check, without the checks it switches off. */
export async function readRepoCheck(repository: RepositoryId): Promise<RepoCheck> {
  const response = await execute({ type: "read_repo_check", repository });
  return response.type === "repo_check" ? response.check : unexpected(response);
}

function describeQueueError(error: QueueError): string {
  switch (error.type) {
    case "unknown_item":
      return "This task is no longer in the queue.";
    case "empty_prompt":
      return "A task needs a prompt.";
    case "invalid_issue":
      return "Enter the number of an issue, starting at 1.";
    case "invalid_concurrency":
      return `A queue runs 1 to ${error.max} tasks at once.`;
    case "not_queued":
      return "Only queued tasks can be moved.";
    case "still_active":
      return "The task is still queued or running; cancel it first.";
    case "finished":
      return "The task is finished already.";
  }
}

/** Runs a command on a repository's task queue; answers with the queue after it. */
export async function queueCommand(command: QueueCommand): Promise<QueueAnswer> {
  const response = await execute({ type: "queue", command });
  return response.type === "queue" ? response.answer : unexpected(response);
}

/** The repository's open wayfinder maps, as the harness last read them. */
export async function readWayfinderMaps(repository: RepositoryId): Promise<WayfinderMaps> {
  const response = await execute({ type: "read_wayfinder_maps", repository });
  return response.type === "wayfinder_maps" ? response.maps : unexpected(response);
}

/** Why a link did not open, as the app's Rust side reports it. */
type OpenError = { type: "not_https"; url: string } | { type: "failed"; reason: string };

/** Opens an `https://` link, such as a ticket on the git host, in the developer's browser. */
export async function openInBrowser(url: string): Promise<void> {
  try {
    await invoke("open_in_browser", { url });
  } catch (error) {
    if (typeof error === "object" && error !== null && "type" in error) {
      const failure = error as OpenError;
      throw new Error(
        failure.type === "not_https"
          ? `Only https links open in the browser, not ${failure.url}.`
          : `The browser did not open: ${failure.reason}`,
      );
    }
    throw new Error(String(error));
  }
}

/** Whether an update of the harness service waits for running turns. */
export async function serviceUpdateWaiting(): Promise<boolean> {
  const response = await execute({ type: "read_service_status" });
  return response.type === "service_status" ? response.update_waiting : unexpected(response);
}

/** The app's connection to the harness service right now. */
export function serviceConnection(): Promise<ServiceConnection> {
  return invoke<ServiceConnection>("service_connection");
}

export async function listTodos(chat: ChatId): Promise<Todo[]> {
  const response = await execute({ type: "list_todos", chat });
  return response.type === "todos" ? response.todos : unexpected(response);
}

export async function addTodo(chat: ChatId, text: string): Promise<TodoId> {
  const response = await execute({ type: "add_todo", chat, text });
  return response.type === "todo_added" ? response.todo : unexpected(response);
}

export async function setTodoDone(chat: ChatId, todo: TodoId, done: boolean): Promise<void> {
  const response = await execute({ type: "set_todo_done", chat, todo, done });
  if (response.type !== "todo_updated") unexpected(response);
}

export async function removeTodo(chat: ChatId, todo: TodoId): Promise<void> {
  const response = await execute({ type: "remove_todo", chat, todo });
  if (response.type !== "todo_removed") unexpected(response);
}

/** A chat's checkpoints per turn and what its branch is compared to. */
export interface Checkpoints {
  branchBase: string;
  turns: TurnCheckpoints[];
}

export async function listCheckpoints(chat: ChatId): Promise<Checkpoints> {
  const response = await execute({ type: "list_checkpoints", chat });
  return response.type === "checkpoints"
    ? { branchBase: response.branch_base, turns: response.turns }
    : unexpected(response);
}

export async function readDiff(chat: ChatId, range: DiffRange): Promise<FileDiff[]> {
  const response = await execute({ type: "read_diff", chat, range });
  return response.type === "diff" ? response.files : unexpected(response);
}

export async function restoreCheckpoint(
  chat: ChatId,
  turn: number,
  moment: CheckpointMoment,
): Promise<void> {
  const response = await execute({ type: "restore_checkpoint", chat, turn, moment });
  if (response.type !== "checkpoint_restored") unexpected(response);
}

/** A chat's provenance ledger and any SAFE recovery action recommended by the service. */
export interface ProvenanceView {
  records: ProvenanceRecord[];
  recommendedRecovery: RecoveryAction | null;
}

export async function readProvenance(chat: ChatId): Promise<ProvenanceView> {
  const response = await execute({ type: "read_provenance", chat });
  return response.type === "provenance"
    ? { records: response.records, recommendedRecovery: response.recommended_recovery }
    : unexpected(response);
}

/** The CLI extensions each agent CLI loads from a repository. */
export interface CliExtensions {
  extensions: CliExtension[];
  unreadable: UnreadableCliExtensionFile[];
}

export async function listCliExtensions(repository: RepositoryId): Promise<CliExtensions> {
  const response = await execute({ type: "list_cli_extensions", repository });
  return response.type === "cli_extensions"
    ? { extensions: response.extensions, unreadable: response.unreadable }
    : unexpected(response);
}

export async function readCliExtensionFile(repository: RepositoryId, file: string): Promise<string> {
  const response = await execute({ type: "read_cli_extension_file", repository, file });
  return response.type === "cli_extension_file" ? response.text : unexpected(response);
}

/** Saves `text` if the file still holds `previous`, the text it was opened with. */
export async function saveCliExtensionFile(
  repository: RepositoryId,
  file: string,
  text: string,
  previous: string,
): Promise<void> {
  const response = await execute({ type: "save_cli_extension_file", repository, file, text, previous });
  if (response.type !== "cli_extension_file_saved") unexpected(response);
}

/** Asks the developer for a folder; `null` when they cancel. */
export function pickFolder(): Promise<string | null> {
  return invoke<string | null>("pick_folder");
}

/**
 * Calls `onEvent` for every service event, `onLost` when some were lost,
 * and `onConnection` when the connection to the service changes, such as
 * while the service restarts after an update.
 */
export async function subscribe(
  onEvent: (event: ServiceEvent) => void,
  onLost: () => void,
  onConnection: (connection: ServiceConnection) => void,
): Promise<UnlistenFn> {
  const events = await listen<ServiceEvent>("service-event", ({ payload }) => onEvent(payload));
  const lost = await listen("service-events-lost", onLost);
  const connection = await listen<ServiceConnection>("service-connection", ({ payload }) =>
    onConnection(payload),
  );
  return () => {
    events();
    lost();
    connection();
  };
}
