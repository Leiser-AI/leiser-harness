//! `leiser provenance <chat-id>` subcommand implementation.

use std::io::Write;

use leiser_service::{ChatId, Command, LocalClient, ProvenanceRecord, RecoveryAction, Response};
use serde::Serialize;

use crate::output::{print_provenance, write_json};
use crate::{Action, CliError, ParsedFlags};

/// JSON payload emitted for `leiser provenance <chat-id> --json`.
#[derive(Debug, Serialize)]
pub struct ProvenanceOutput {
    pub chat: ChatId,
    pub records: Vec<ProvenanceRecord>,
    pub recommended_recovery: Option<RecoveryAction>,
}

pub(crate) fn build_action(parsed: &ParsedFlags) -> Result<Action, CliError> {
    if parsed.repo.is_some()
        || parsed.issue.is_some()
        || parsed.agent_cli.is_some()
        || parsed.permission_mode.is_some()
    {
        return Err(CliError::Usage(
            "`provenance` only accepts global flags (`--data-dir`, `--json`)".to_owned(),
        ));
    }
    let Some(raw_chat) = parsed.positionals.get(1) else {
        return Err(CliError::Usage(
            "`provenance` requires a `<chat-id>`".to_owned(),
        ));
    };
    if parsed.positionals.len() > 2 {
        return Err(CliError::Usage(format!(
            "unexpected argument `{}` after `provenance <chat-id>`",
            parsed.positionals[2]
        )));
    }
    let id: u64 = raw_chat
        .parse()
        .map_err(|_| CliError::Usage(format!("invalid chat id `{raw_chat}`")))?;
    if id == 0 {
        return Err(CliError::Usage("chat ids start at 1".to_owned()));
    }
    Ok(Action::Provenance { chat_id: id })
}

pub(crate) async fn execute(
    client: &LocalClient,
    chat_id: u64,
    json: bool,
    out: &mut impl Write,
) -> Result<(), CliError> {
    let Response::Chats { chats } = client.execute(Command::ListChats).await? else {
        return Err(CliError::UnexpectedResponse { expected: "Chats" });
    };
    let selector = chat_id.to_string();
    let Some(chat) = chats
        .iter()
        .find(|overview| overview.chat.to_string() == selector)
    else {
        let available = if chats.is_empty() {
            String::from("none")
        } else {
            chats
                .iter()
                .map(|c| format!("#{}", c.chat))
                .collect::<Vec<_>>()
                .join(", ")
        };
        return Err(CliError::UnknownChat { chat_id, available });
    };
    let Response::Provenance {
        records,
        recommended_recovery,
    } = client
        .execute(Command::ReadProvenance { chat: chat.chat })
        .await?
    else {
        return Err(CliError::UnexpectedResponse {
            expected: "Provenance",
        });
    };
    let output = ProvenanceOutput {
        chat: chat.chat,
        records,
        recommended_recovery,
    };
    if json {
        write_json(out, &output)
    } else {
        print_provenance(out, &output)
    }
}

#[cfg(test)]
mod tests {
    use crate::{Action, ParseOutcome, parse_args};

    #[test]
    fn parses_provenance_command_and_rejects_bad_ids() -> Result<(), Box<dyn std::error::Error>> {
        let ParseOutcome::Run(cli) = parse_args(["--json", "provenance", "7"])? else {
            return Err("expected Run".into());
        };
        assert!(cli.json);
        assert_eq!(cli.action, Action::Provenance { chat_id: 7 });

        assert!(parse_args(["provenance"]).is_err());
        assert!(parse_args(["provenance", "0"]).is_err());
        assert!(parse_args(["provenance", "abc"]).is_err());
        assert!(parse_args(["provenance", "7", "extra"]).is_err());
        Ok(())
    }
}
