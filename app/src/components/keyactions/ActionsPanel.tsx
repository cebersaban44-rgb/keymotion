// Key mapping › Quick actions: what a key does on this computer. A key
// first, then what it does, or the other way round; then the thing itself.
// The keys set already are listed, with a switch for each.

import { ArrowUp, Check, FileText, Folder, FolderSearch, Globe, Search, type LucideIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ActionJob } from "../../bindings/ActionJob";
import type { ChosenPath } from "../../bindings/ChosenPath";
import type { InstalledApp } from "../../bindings/InstalledApp";
import { inlineError, type InlineError } from "../../lib/errors";
import { useT, type MessageKey } from "../../lib/i18n";
import { choosePath, getApps, getUsualFolders } from "../../lib/ipc";
import {
  oneLine,
  pathName,
  sameJob,
  siteName,
  TEXT_MAX,
  webAddressOk,
  type KeyActionView,
  type NewAction,
} from "../../lib/keyActions";
import { useApp } from "../../lib/store";
import { ErrorText } from "../ErrorText";
import { ActionIcon } from "./ActionIcon";
import { Scene } from "./scenes";

export type ActionKind = ActionJob["kind"];

const KINDS: { kind: ActionKind; label: MessageKey }[] = [
  { kind: "app", label: "act.app" },
  { kind: "path", label: "act.path" },
  { kind: "web", label: "act.web" },
  { kind: "text", label: "act.text" },
  { kind: "focus", label: "act.focus" },
];

export function Tiles({
  kind,
  small,
  disabled,
  onKind,
}: {
  kind: ActionKind | null;
  small: boolean;
  disabled: boolean;
  onKind: (kind: ActionKind) => void;
}) {
  const t = useT();
  return (
    <div className={`km-tiles ${small ? "is-small" : ""}`} role="group" aria-label={t("act.what")}>
      {KINDS.map((k) => (
        <button
          key={k.kind}
          type="button"
          className="km-tile"
          aria-pressed={kind === k.kind}
          disabled={disabled}
          onClick={() => onKind(k.kind)}
          data-action-kind={k.kind}
        >
          <span className="km-tile-scene">
            <Scene kind={k.kind} />
          </span>
          <span className="km-tile-name">{t(k.label)}</span>
        </button>
      ))}
    </div>
  );
}

/** "What should [Num +] do?": the key as a cap, wherever the language puts
 *  it in the sentence. */
function Question({ cap }: { cap: string }) {
  const [before, after] = useT()("act.question", { key: "\u0000" }).split("\u0000");
  return (
    <h2 className="km-title">
      {before}
      <span className="km-keychip num">{cap}</span>
      {after}
    </h2>
  );
}

export function ActionsPanel({
  cap,
  view,
  pending,
  kind,
  onKind,
  onChoose,
  onUndo,
  onCancel,
  disabled,
  shortcuts,
}: {
  /** The selected key's name; `null` without one. */
  cap: string | null;
  /** What it does, or what was chosen before a key was. */
  view: KeyActionView | null;
  /** Something is chosen and waits for its key. */
  pending: boolean;
  kind: ActionKind | null;
  onKind: (kind: ActionKind) => void;
  onChoose: (action: NewAction) => void;
  /** What is typed can't be opened (yet): not on the key either. */
  onUndo: () => void;
  onCancel: () => void;
  disabled: boolean;
  /** Windows' own shortcuts, while no kind is chosen. */
  shortcuts: ReactNode;
}) {
  const t = useT();
  const detail = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<InlineError | null>(null);
  const job = view?.job ?? null;

  // What comes next is in view, above the save bar.
  useEffect(() => {
    setError(null);
    if (kind) detail.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [kind]);

  const choose = (action: NewAction) => {
    setError(null);
    onChoose(action);
  };
  const browse = (folder: boolean) => {
    setError(null);
    choosePath(folder).then(
      (p) => p && choose({ name: pathName(p.name), job: { kind: "path", path: p.path, folder } }),
      (e) => setError(inlineError(e, t)),
    );
  };

  return (
    <div className="flex flex-col gap-3.5" data-actions-panel>
      <div className="flex min-h-8 flex-wrap items-center gap-x-2.5 gap-y-0.5">
        {cap ? (
          <Question cap={cap} />
        ) : (
          <h2 className="km-title" data-action-pick={pending || undefined}>
            {pending && <ArrowUp size={20} aria-hidden />}
            {t(pending ? "act.pickKey" : kind ? "act.what" : "act.empty.title")}
          </h2>
        )}
        {kind && (
          <button type="button" className="btn-subtle btn-sm ml-auto" onClick={onCancel} data-action-cancel>
            {t("act.cancel")}
          </button>
        )}
        {!cap && !kind && <p className="basis-full text-ink-2">{t("act.empty.body")}</p>}
      </div>

      <Tiles kind={kind} small={kind !== null} disabled={disabled} onKind={onKind} />

      {kind ? (
        <div ref={detail} className="km-detail" data-action-detail={kind}>
          {kind === "app" && <Apps job={job} onChoose={choose} onBrowse={() => browse(false)} />}
          {kind === "path" && <Paths view={view} onChoose={choose} onBrowse={browse} />}
          {kind === "web" && <Site job={job} onChoose={choose} onUndo={onUndo} />}
          {kind === "text" && <SavedText job={job} onChoose={choose} onUndo={onUndo} />}
          {kind === "focus" && (
            <div className="flex items-center gap-4 rounded-lg border border-line bg-bg-raise px-3.5 py-3">
              <span className="km-cap" aria-hidden>
                <ActionIcon job={{ kind: "focus" }} size={19} />
              </span>
              {t("act.focus.help")}
            </div>
          )}
          {error && <ErrorText className="mt-3 text-danger" error={error} />}
        </div>
      ) : (
        <div className="border-t border-line pt-4">{shortcuts}</div>
      )}
    </div>
  );
}

/** Read once a visit: a program installed meanwhile shows the next time. */
function useApps(): { apps: InstalledApp[] | null; error: InlineError | null } {
  const t = useT();
  const [apps, setApps] = useState<InstalledApp[] | null>(null);
  const [error, setError] = useState<InlineError | null>(null);
  useEffect(() => {
    let live = true;
    getApps().then(
      (list) => live && setApps(list),
      (e) => live && setError(inlineError(e, t)),
    );
    return () => {
      live = false;
    };
    // The list does not change with the language.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  return { apps, error };
}

function Apps({
  job,
  onChoose,
  onBrowse,
}: {
  job: ActionJob | null;
  onChoose: (action: NewAction) => void;
  onBrowse: () => void;
}) {
  const t = useT();
  const locale = useApp((s) => s.locale);
  const { apps, error } = useApps();
  const [query, setQuery] = useState("");
  // Open programs first, then by name.
  const sorted = useMemo(
    () =>
      apps?.toSorted((a, b) => Number(b.open) - Number(a.open) || a.name.localeCompare(b.name, locale)) ?? null,
    [apps, locale],
  );
  const q = query.trim().toLocaleLowerCase(locale);
  const shown = sorted?.filter((a) => a.name.toLocaleLowerCase(locale).includes(q));
  return (
    <>
      <Box icon={Search}>
        <input
          type="text"
          className="bare"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={t("act.app.search")}
          aria-label={t("act.app.search")}
          spellCheck={false}
          autoFocus
        />
      </Box>
      <div className="km-apps" data-action-apps>
        {!shown && !error && <p className="col-span-full py-2 text-[13px] text-ink-2">{t("act.loading")}</p>}
        {shown?.length === 0 && <p className="col-span-full py-2 text-[13px] text-ink-2">{t("act.app.none")}</p>}
        {shown?.map((a) => {
          const app: ActionJob = { kind: "app", id: a.id };
          const on = !!job && sameJob(job, app);
          return (
            <button
              key={a.id}
              type="button"
              className="km-app"
              aria-pressed={on}
              onClick={() => onChoose({ name: a.name, job: app })}
            >
              <ActionIcon job={app} size={20} />
              <span className="min-w-0 flex-1 truncate">{a.name}</span>
              {on && <Check size={15} className="shrink-0 text-signal" aria-hidden />}
            </button>
          );
        })}
      </div>
      {error && <ErrorText className="mt-2 text-danger" error={error} />}
      <button type="button" className="km-link mt-3" onClick={onBrowse}>
        <FolderSearch size={15} aria-hidden />
        {t("act.app.browse")}
      </button>
    </>
  );
}

function Paths({
  view,
  onChoose,
  onBrowse,
}: {
  view: KeyActionView | null;
  onChoose: (action: NewAction) => void;
  onBrowse: (folder: boolean) => void;
}) {
  const t = useT();
  const [folders, setFolders] = useState<ChosenPath[]>([]);
  useEffect(() => {
    getUsualFolders().then(setFolders, console.error);
  }, []);
  const job = view?.job?.kind === "path" ? view.job : null;
  return (
    <>
      {job && (
        <div className="mb-3 flex items-center gap-3 rounded border border-signal bg-signal/12 px-3 py-2.5">
          <span className="km-cap" aria-hidden>
            <ActionIcon job={job} size={17} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="block truncate">{view!.name}</span>
            <span className="block truncate text-[12px] text-ink-2" title={job.path}>
              {job.path}
            </span>
          </span>
          <Check size={18} className="shrink-0 text-signal" aria-hidden />
        </div>
      )}
      <div className="flex flex-wrap gap-1.5">
        {folders.map((f) => (
          <button
            key={f.path}
            type="button"
            className="km-chip"
            aria-pressed={job?.path === f.path}
            onClick={() => onChoose({ name: f.name, job: { kind: "path", path: f.path, folder: true } })}
          >
            <Folder size={15} aria-hidden />
            {f.name}
          </button>
        ))}
      </div>
      <div className="mt-3 flex flex-wrap gap-2">
        <button type="button" className="btn-secondary" onClick={() => onBrowse(false)} data-action-file>
          <FileText size={15} aria-hidden />
          {t("act.path.file")}
        </button>
        <button type="button" className="btn-secondary" onClick={() => onBrowse(true)}>
          <Folder size={15} aria-hidden />
          {t("act.path.folder")}
        </button>
      </div>
    </>
  );
}

function Site({
  job,
  onChoose,
  onUndo,
}: {
  job: ActionJob | null;
  onChoose: (action: NewAction) => void;
  onUndo: () => void;
}) {
  const t = useT();
  const [text, setText] = useState(job?.kind === "web" ? job.url.replace(/^https:\/\//i, "") : "");
  const typed = text.trim();
  const ok = webAddressOk(typed);
  const bad = !ok && typed.length > 3;
  return (
    <>
      <Box icon={Globe}>
        <input
          type="text"
          className="bare"
          inputMode="url"
          autoCapitalize="off"
          spellCheck={false}
          value={text}
          onChange={(e) => {
            const next = e.target.value;
            setText(next);
            const url = next.trim();
            if (webAddressOk(url))
              onChoose({
                name: siteName(url),
                job: { kind: "web", url: /^https?:\/\//i.test(url) ? url : `https://${url}` },
              });
            else if (ok) onUndo();
          }}
          placeholder="youtube.com"
          aria-label={t("act.web")}
          aria-invalid={bad}
          autoFocus
          data-action-url
        />
        {ok && <Check size={17} className="shrink-0 text-signal" aria-hidden />}
      </Box>
      <p className={`mt-2 text-[13px] ${bad ? "text-warn" : "text-ink-2"}`}>{t(bad ? "act.web.bad" : "act.web.help")}</p>
    </>
  );
}

function SavedText({
  job,
  onChoose,
  onUndo,
}: {
  job: ActionJob | null;
  onChoose: (action: NewAction) => void;
  onUndo: () => void;
}) {
  const t = useT();
  const [text, setText] = useState(job?.kind === "text" ? job.text : "");
  return (
    <>
      <textarea
        className="block min-h-[92px] w-full"
        value={text}
        maxLength={TEXT_MAX}
        onChange={(e) => {
          const next = oneLine(e.target.value).slice(0, TEXT_MAX);
          setText(next);
          const kept = next.trim();
          if (kept) onChoose({ name: t("act.list.text"), job: { kind: "text", text: kept } });
          else if (text.trim()) onUndo();
        }}
        placeholder={t("act.text.placeholder")}
        aria-label={t("act.text")}
        autoFocus
        data-action-text
      />
      <div className="mt-2 flex justify-between gap-3 text-[13px] text-ink-2">
        <p>{t("act.text.help")}</p>
        <span className="num whitespace-nowrap">{t("act.text.count", { n: text.length, max: TEXT_MAX })}</span>
      </div>
      <p className="mt-1.5 text-[13px] text-ink-2" data-action-text-game>
        {t("act.text.game")}
      </p>
    </>
  );
}

function Box({ icon: Icon, children }: { icon: LucideIcon; children: ReactNode }) {
  return (
    <label className="km-box">
      <Icon size={16} className="shrink-0 text-ink-3" aria-hidden />
      {children}
    </label>
  );
}
