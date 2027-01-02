// What an AI agent proposes for the keys, above the drawing on Key mapping:
// every key of it and what it would do, and the two answers. Opened, its keys
// are unsaved changes like any other, and the strip only says whose they were
// (lib/proposals.ts).

import { useEffect, useRef, type ReactNode } from "react";
import { AlertTriangle, Bot, Check } from "lucide-react";
import type { AgentKeyChange } from "../../bindings/AgentKeyChange";
import type { AgentProposal } from "../../bindings/AgentProposal";
import type { AgentProposalEnd } from "../../bindings/AgentProposalEnd";
import type { KeyboardInfo } from "../../bindings/KeyboardInfo";
import type { KeymapCatalog } from "../../bindings/KeymapCatalog";
import { agentName } from "../../lib/agents";
import { decimal, listOf, useT, type MessageKey } from "../../lib/i18n";
import { actionSays, useActions, viewOf } from "../../lib/keyActions";
import { useKeymap } from "../../lib/keymap";
import { actionText, comboText, type MacroNames } from "../../lib/keymapLabels";
import { useSaving, type KeyAt } from "../../lib/keysAndMacros";
import { useLayoutLabel } from "../../lib/layout";
import { useMacros } from "../../lib/macros";
import { secondsOf } from "../../lib/macroSpeed";
import {
  allowAgain,
  declineProposal,
  hindranceOf,
  keysLost,
  mayStart,
  openProposal,
  opensProgram,
  stepsOf,
  useProposals,
  verdictsOn,
  type Hindrance,
} from "../../lib/proposals";
import { useRecorder } from "../../lib/recorder";
import { pressesOf } from "../../lib/recording";
import { useApp } from "../../lib/store";
import type { ReadyShortcut } from "../../lib/windowsShortcuts";
import { InfoBar } from "../controls";

const WHY: Record<Hindrance, MessageKey | null> = {
  keyboard: "ap.no.keyboard",
  edits: "ap.no.edits",
  changed: "ap.no.changed",
  unread: "ap.no.unread",
  loading: null,
};

const GONE: Record<AgentProposalEnd | "declined" | "outdated" | "allowed", MessageKey> = {
  declined: "ap.gone.declined",
  allowed: "ap.again.done",
  outdated: "ap.gone",  off: "ap.gone",
  expired: "ap.gone.expired",
  withdrawn: "ap.gone.withdrawn",
};

interface Words {
  kb: KeyboardInfo;
  /** A key's name, "Fn + " before it on that layer. */
  capOf: (at: KeyAt) => string;
  catalog: KeymapCatalog | null;
  ready: readonly ReadyShortcut[];
  macroNames: MacroNames;
}

export function ProposalStrip(words: Words) {
  const t = useT();
  const { waiting, opened, gone } = useProposals();
  // After an answer the button is gone: what comes of it is read out.
  const after = useRef<HTMLDivElement>(null);
  const answered = useRef(false);
  useEffect(() => {
    if (!answered.current || waiting) return;
    answered.current = false;
    after.current?.focus({ preventScroll: true });
  }, [waiting]);

  if (waiting) {
    return (
      <Waiting
        {...words}
        proposal={waiting}
        onAnswer={() => {
          answered.current = true;
        }}
      />
    );
  }
  if (opened?.recordId === words.kb.recordId) {
    return (
      <div ref={after} tabIndex={-1} className="outline-none">
        <InfoBar icon={<Bot size={20} strokeWidth={1.6} />} title={opened.agent === "cli" ? t("ap.openedCli") : t("ap.opened", { agent: agentName(opened.agent, t) })} data="proposal-opened">
          {t("ap.note")}
        </InfoBar>
      </div>
    );
  }
  return gone ? (
    <div ref={after} tabIndex={-1} className="outline-none">
      <InfoBar
        tone="ok"
        icon={<Check size={20} strokeWidth={1.6} />}
        title={t(GONE[gone])}
        live
        data="proposal-gone"
        actions={
          gone === "declined" && (
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                after.current?.focus({ preventScroll: true });
                allowAgain();
              }}
              data-proposal-again
            >
              {t("ap.again")}
            </button>
          )
        }
      />
    </div>
  ) : null;
}

function Waiting({ proposal, onAnswer, ...words }: Words & { proposal: AgentProposal; onAnswer: () => void }) {
  const t = useT();
  const { kb, capOf } = words;
  const locale = useApp((s) => s.locale);
  // What the rules go by: read again when one of them changes.
  useKeymap();
  useMacros();
  const saving = useSaving((s) => s.running !== null);
  const recording = useRecorder((s) => s.take !== null);
  const here = proposal.recordId === kb.recordId;
  const hindrance = hindranceOf(kb, proposal);
  const why = hindrance && WHY[hindrance];
  const verdicts = here ? verdictsOn(kb, proposal.changes) : [];
  // Done by hand in the meantime: nothing to propose there any more.
  const changes = proposal.changes.filter((_, i) => verdicts[i] !== "same");
  const lost = here ? keysLost(kb, changes) : [];
  // These stand in the warning itself, right above the buttons: with many keys
  // the list has scrolled away by then.
  const starts = (c: AgentKeyChange) => c.job.kind === "macro" && mayStart(c.job.presses);
  const risky = here ? changes.filter(starts) : [];
  const warning = useRef<HTMLDivElement>(null);
  const plain = changes.filter((c) => !starts(c));
  return (
    <section className="card flex flex-col gap-4 p-5" aria-labelledby="ap-title" data-proposal={proposal.id}>
      <div className="flex items-start gap-3">
        <Bot size={20} strokeWidth={1.6} className="mt-0.5 shrink-0 text-signal" aria-hidden />
        <div className="min-w-0">
          <h2 id="ap-title" className="km-title">
            {proposal.agent === "cli" ? t("ap.titleCli", { count: changes.length }) : t("ap.title", { agent: agentName(proposal.agent, t), count: changes.length })}
          </h2>
          <p className="mt-0.5 text-[13px] text-ink-2">{t("ap.note")}</p>
        </div>
      </div>
      {here && plain.length > 0 && <Changes of={plain} {...words} />}
      {lost.length > 0 && (
        <Warning data="lost">{t("ap.lost", { keys: listOf(lost.map((led) => capOf({ layer: "base", led })), locale) })}</Warning>
      )}
      {risky.length > 0 && (
        <div id="ap-starts" ref={warning} className="flex flex-col gap-2">
          <Warning data="starts">{t("ap.starts", { count: risky.length })}</Warning>
          <Changes of={risky} {...words} />
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2.5">
        <button
          type="button"
          className="btn-primary"
          disabled={hindrance !== null || saving || recording}
          aria-describedby={[why && "ap-why", risky.length > 0 && "ap-starts"].filter(Boolean).join(" ") || undefined}
          // Tab comes here from above the strip: what the macros press comes
          // into view with the button. Not under a mouse that is pressing it.
          onFocus={(e) => {
            if (e.currentTarget.matches(":focus-visible")) warning.current?.scrollIntoView({ block: "nearest" });
          }}
          onClick={() => {
            onAnswer();
            openProposal(kb, proposal);
          }}
          data-proposal-open
        >
          {t("ap.open")}
        </button>
        <button
          type="button"
          className="btn-secondary"
          onClick={() => {
            onAnswer();
            declineProposal(kb, proposal);
          }}
          aria-describedby={hindrance === "changed" ? undefined : "ap-rest"}
          data-proposal-decline
        >
          {t("ap.decline")}
        </button>
        {why && (
          <p id="ap-why" className="min-w-0 flex-1 basis-[260px] text-[13px] text-warn" role="status" data-proposal-why={hindrance}>
            {t(why, { model: proposal.model })}
          </p>
        )}
        {hindrance !== "changed" && (
          <p id="ap-rest" className="min-w-0 flex-1 basis-[260px] text-[12px] text-ink-2">
            {t("ap.rest")}
          </p>
        )}
      </div>
    </section>
  );
}

function Warning({ data, children }: { data: string; children: ReactNode }) {
  return (
    <p className="flex max-w-[80ch] items-start gap-2 text-[13px] text-warn" data-proposal-warns={data}>
      <AlertTriangle size={16} strokeWidth={1.6} className="mt-0.5 shrink-0" aria-hidden />
      <span>{children}</span>
    </p>
  );
}

function Changes({ of, ...words }: Words & { of: readonly AgentKeyChange[] }) {
  return (
    <ul className="-mx-2 flex flex-col gap-px" data-proposal-keys={of.length}>
      {of.map((c) => (
        <Change key={`${c.layer}:${c.key}`} change={c} {...words} />
      ))}
    </ul>
  );
}

/** One key: what it gets, every press of a macro in order, and what it has. */
function Change({ change, kb, capOf, catalog, ready, macroNames }: Words & { change: AgentKeyChange }) {
  const t = useT();
  const layout = useLayoutLabel();
  const actions = useActions((s) => s.state);
  const { saved, recordId } = useKeymap();
  const minDelay = useMacros((s) => s.limits.minDelayMs);
  const k = kb.geometry?.keys.find((x) => x.id === change.key);
  const { layer, job } = change;
  const has = k && saved?.[layer][k.led];
  const view = has ? viewOf(has, actions, {}, { keyboard: recordId, layer, led: k.led, saved: has }) : null;
  const steps = job.kind === "macro" ? stepsOf(job.presses) : [];
  const gets = job.kind === "action" ? actionText(job.action, catalog, t, macroNames, layout, ready) : "";
  const now = has && (view ? actionSays(view, t) : actionText(has, catalog, t, macroNames, layout, ready));
  return (
    <li className="flex items-start gap-3 rounded-lg px-2 py-1.5" data-proposal-key={`${layer}:${change.key}`}>
      <span className="km-keychip num shrink-0">{k ? capOf({ layer, led: k.led }) : change.key}</span>
      <span className="min-w-0 pt-0.5">
        {job.kind === "action" ? (
          <span className="block text-[14px]">
            {opensProgram(job) ? t("ap.opens", { what: gets }) : gets}
          </span>
        ) : (
          <>
            <span className="block text-[14px] break-words">{t("ap.macro", { name: job.name })}</span>
            <span className="num block text-[13px] break-words text-ink-2" data-proposal-presses>
              {job.presses.map((p) => comboText(p, catalog, layout)).join("  ›  ")}
            </span>
            <span className="block text-[12px] text-ink-2">
              {t("mc.keys", { count: pressesOf(steps).length })} · {t("mc.speed.fast", { s: decimal(secondsOf(steps, minDelay), 1) })}
            </span>
          </>
        )}
        {now && <span className="block text-[12px] text-ink-2">{t("ap.now", { what: now })}</span>}
      </span>
    </li>
  );
}
