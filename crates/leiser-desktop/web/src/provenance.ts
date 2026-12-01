// Renders a chat's provenance ledger and SAFE recovery guidance inside the
// diff/checkpoint panel. The view displays only what the harness service reports.

import type { EffectDomain, ProvenanceRecord, RecoveryAction, SafeOutcome } from "./protocol";
import type { ProvenanceView } from "./service";

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string,
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

function shortSha(commit: string): string {
  return commit.slice(0, 10);
}

function domainLabel(domain: EffectDomain): string {
  switch (domain) {
    case "repository":
      return "repo";
    case "runtime":
      return "runtime";
    case "external":
      return "external";
  }
}

function outcomeLabel(outcome: SafeOutcome): string {
  switch (outcome) {
    case "positive":
      return "positive";
    case "negative":
      return "negative";
    case "unknown":
      return "unknown";
    case "stale":
      return "stale";
    case "not_established":
      return "not established";
    case "escalated":
      return "escalated";
  }
}

function describeRecovery(action: RecoveryAction): { title: string; detail: string; danger: boolean } {
  switch (action.mode) {
    case "retry":
      return {
        title: "SAFE recovery: retry",
        detail: "The last runtime verification failed; re-running the check or turn is safe.",
        danger: false,
      };
    case "restore_checkpoint":
      return {
        title: `SAFE recovery: restore checkpoint ${shortSha(action.commit)}`,
        detail: "Repository state diverged after a failed mutation; restore the captured checkpoint.",
        danger: false,
      };
    case "compensate":
      return {
        title: "SAFE recovery: compensate",
        detail: `Run the compensating action: ${action.operation}`,
        danger: false,
      };
    case "stop_and_escalate":
      return {
        title: "SAFE recovery: stop and escalate",
        detail: action.reason,
        danger: true,
      };
  }
}

function describeRecord(record: ProvenanceRecord): { summary: string; outcome?: SafeOutcome } {
  switch (record.kind.kind) {
    case "request":
      return { summary: `Request: ${record.kind.reference}` };
    case "edit":
      return { summary: `Edit: ${record.kind.path}` };
    case "checkpoint_captured":
      return { summary: `Checkpoint ${shortSha(record.kind.commit)}` };
    case "verification":
      return { summary: `Verify ${record.kind.command}`, outcome: record.kind.outcome };
    case "external_effect":
      return { summary: `External: ${record.kind.description}`, outcome: record.kind.outcome };
    case "rollback":
      return { summary: `Rollback to ${shortSha(record.kind.to_commit)}` };
  }
}

/** Renders the provenance timeline and recovery callout into `container`. */
export function renderProvenance(container: HTMLElement, view: ProvenanceView): void {
  const details = el("details", "provenance-panel");
  if (view.recommendedRecovery !== null) {
    details.open = true;
  }

  const summary = el("summary", "provenance-summary");
  summary.append(el("span", "section-label", `Provenance (${view.records.length})`));
  if (view.recommendedRecovery !== null) {
    const pillClass =
      view.recommendedRecovery.mode === "stop_and_escalate"
        ? "provenance-badge danger"
        : "provenance-badge warning";
    summary.append(el("span", pillClass, "Recovery needed"));
  }
  details.append(summary);

  if (view.recommendedRecovery !== null) {
    const info = describeRecovery(view.recommendedRecovery);
    const callout = el("div", info.danger ? "callout danger" : "callout");
    callout.append(el("strong", undefined, info.title), el("span", undefined, ` — ${info.detail}`));
    details.append(callout);
  }

  if (view.records.length === 0) {
    details.append(el("p", "muted provenance-empty", "No provenance records captured yet."));
  } else {
    const list = el("ol", "provenance-list");
    for (const record of [...view.records].reverse()) {
      const item = el("li", record.rolled_back ? "provenance-item rolled-back" : "provenance-item");
      const meta = el("span", "provenance-meta");
      meta.append(
        el("span", "provenance-seq", `#${record.seq}`),
        el("span", "provenance-badge", `fence ${record.token}`),
        el("span", "provenance-badge", domainLabel(record.domain)),
      );
      const described = describeRecord(record);
      if (described.outcome !== undefined) {
        const outcomeClass =
          described.outcome === "positive"
            ? "provenance-badge positive"
            : "provenance-badge danger";
        meta.append(el("span", outcomeClass, outcomeLabel(described.outcome)));
      }
      if (record.rolled_back) {
        meta.append(el("span", "provenance-badge", "rolled back"));
      }
      item.append(meta, el("span", "provenance-text", described.summary));
      list.append(item);
    }
    details.append(list);
  }

  container.replaceChildren(details);
}
