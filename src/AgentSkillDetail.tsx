import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
  AI_NAME,
  ORIGIN_NAME,
  STATUS_NAME,
  agentSkills,
  bytes,
  tokens,
  when,
  type AgentSkill,
  type AiState,
  type FileText,
  type Problem,
  type SkillDetail,
  type TrashItem,
  type Usage,
} from "./agentSkills";
import { IconAlert, IconArrowLeft, IconCheck, IconCopy, IconEdit, IconLock, IconTrash, IconUpload } from "./Icons";
import Markdown from "./Markdown";
import { notify } from "./notifications";
import { tr } from "./i18n";

type Props = {
  skill: AgentSkill;
  /** Muda a cada releitura do inventário: o conteúdo é relido junto. */
  stamp: number;
  usage: Usage[] | null;
  byId: Map<string, AgentSkill>;
  dirty: RefObject<boolean>;
  back: () => void;
  pick: (id: string) => void;
  reload: () => Promise<void>;
  share: () => void;
  /** Só com uma organização que já tem a biblioteca. */
  publish?: () => void;
  onRemoved: (item: TrashItem) => void;
};

/** Só estas IAs deixam registro de uso que o app sabe ler. */
const RECORDS_USE = { claude: true, codex: true, cursor: false, gemini: false };

function lastUse(state: AiState, skill: AgentSkill, usage: Usage[] | null) {
  if (!usage) return tr.agentSkills.readingLastUse;
  const found = usage.find((u) => u.skill === skill.id && u.ai === state.ai);
  if (found) return `${tr.agentSkills.usedWhen(when(found.last))}${found.count > 1 ? tr.agentSkills.times(found.count) : ""}`;
  return RECORDS_USE[state.ai] ? tr.agentSkills.noUsageRecorded : tr.agentSkills.thisAiDoesNotRecordUsage;
}

export default function AgentSkillDetail({ skill, stamp, usage, byId, dirty, back, pick, reload, share, publish, onRemoved }: Props) {
  const [detail, setDetail] = useState<SkillDetail | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  const [view, setView] = useState<"read" | "raw" | "files">("read");
  const [file, setFile] = useState<{ path: string; data?: FileText; error?: string } | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [problems, setProblems] = useState<Problem[]>([]);
  const [removing, setRemoving] = useState(false);
  const opened = useRef("");

  // Quem edita não perde o texto numa releitura; a revisão antiga faz o salvar recusar se mudou.
  const editing = draft != null;
  const readable = !skill.link?.broken && !skill.link?.outside;

  useEffect(() => {
    if (editing || !readable) return;
    let live = true;
    agentSkills.detail(skill.id).then(
      (d) => {
        if (!live) return;
        setDetail(d);
        setError("");
      },
      (e) => {
        if (!live) return;
        setDetail(null);
        setError(String(e));
      },
    );
    return () => {
      live = false;
    };
  }, [skill.id, stamp, editing, readable]);

  useEffect(() => {
    if (draft == null) return;
    const timer = window.setTimeout(() => {
      agentSkills.validate(draft, skill.folder).then(setProblems, () => {});
    }, 250);
    return () => window.clearTimeout(timer);
  }, [draft, skill.folder]);

  const change = useCallback(
    (text: string | null) => {
      setDraft(text);
      dirty.current = text != null && text !== detail?.text.replace(/\r\n/g, "\n");
    },
    [detail, dirty],
  );

  async function run(what: string, work: () => Promise<void>) {
    if (busy) return;
    setBusy(what);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy("");
    }
  }

  const toggle = (a: AiState) =>
    run(a.ai, async () => {
      const enable = a.status === "off";
      const done = await agentSkills.toggle(skill.id, a.ai, enable, a.revision);
      await reload();
      notify(tr.agentSkills.toggled(skill.name, AI_NAME[a.ai], enable), tr.agentSkills.savedToAppliesToNewSessions(done.path), "success");
    });

  const save = () =>
    run("save", async () => {
      if (draft == null || !detail) return;
      const done = await agentSkills.save(skill.id, draft, detail.revision);
      change(null);
      await reload();
      notify(tr.common.skillSaved, done.path, "success");
    });

  const remove = () =>
    run("remove", async () => {
      onRemoved(await agentSkills.remove(skill.id));
    });

  function openFile(path: string) {
    opened.current = path;
    setFile({ path });
    agentSkills.file(skill.id, path).then(
      (data) => opened.current === path && setFile({ path, data }),
      (e) => opened.current === path && setFile({ path, error: String(e) }),
    );
  }

  const twins = skill.same_name.map((id) => byId.get(id)).filter((s) => s != null);
  const blocking = problems.some((p) => p.level === "error");

  return (
    <article className="sk-card">
      <button type="button" className="ghost sk-back" onClick={back}>
        <IconArrowLeft size={14} />
        {tr.agentSkills.allSkills}
      </button>

      <header className="sk-head">
        <div className="sk-title">
          <h2>{skill.name}</h2>
          <span className="tag">
            {ORIGIN_NAME[skill.origin]}
            {skill.project_name ? ` ${skill.project_name}` : skill.plugin ? ` ${skill.plugin.name}` : ""}
          </span>
        </div>
        <p>{skill.description || tr.agentSkills.noDescription}</p>
        <div className="sk-path">
          <code>{skill.path}</code>
          <button
            type="button"
            className="ghost icon-btn"
            title={tr.common.copyPath}
            aria-label={tr.common.copyPath}
            onClick={() => navigator.clipboard.writeText(skill.path).then(() => notify(tr.common.pathCopied, skill.path, "info"), () => {})}
          >
            <IconCopy size={13} />
          </button>
        </div>
        {skill.link && (
          <p className="muted small">
            {tr.agentSkills.thisIsLinkTo(skill.link.target)}
            {skill.link.broken ? tr.agentSkills.whichNoLongerExists : skill.link.outside ? "." : tr.agentSkills.editingItHereChangesOriginal}
          </p>
        )}
        {skill.linked_from.length > 0 && !skill.link && (
          <p className="muted small">
            {tr.agentSkills.alsoLinkedFrom(skill.linked_from.join(", "))}.
          </p>
        )}
        <div className="row sk-actions">
          <button type="button" disabled={!!skill.read_only || !detail || editing} title={skill.read_only || undefined} onClick={() => detail && change(detail.text.replace(/\r\n/g, "\n"))}>
            <IconEdit size={14} />
            {tr.common.edit}
          </button>
          <button type="button" disabled={!detail || editing} onClick={share}>
            <IconCopy size={14} />
            {tr.agentSkills.useInAnotherAi}
          </button>
          {publish && (skill.origin === "user" || skill.origin === "project") && (
            <button type="button" disabled={!detail || editing} onClick={publish}>
              <IconUpload size={14} />
              {tr.library.publishShort}
            </button>
          )}
          {skill.removable && !editing && (
            <button type="button" className="ghost sk-remove" onClick={() => setRemoving(true)}>
              <IconTrash size={14} />
              {skill.link ? tr.agentSkills.removeLink : tr.common.remove}
            </button>
          )}
        </div>
        {skill.read_only && (
          <p className="sk-lock">
            <IconLock size={13} />
            {skill.read_only}
          </p>
        )}
      </header>

      {removing && (
        <div className="banner warning small" role="alertdialog" aria-label={tr.agentSkills.confirmRemoval}>
          <span className="grow">
            {skill.link
              ? tr.agentSkills.onlyLinkIsRemovedOriginalFolder
              : tr.agentSkills.wholeFolderGoesToSheepdeskTrash}
            {!skill.link && skill.ais.length > 1 && tr.agentSkills.itWillNoLongerShowUp(skill.ais.map((a) => AI_NAME[a.ai]).join(", "))}
            {!skill.link && skill.linked_from.length > 0 && tr.agentSkills.thisWillBreakLinkIn(skill.linked_from.join(", "))}
          </span>
          <button type="button" className="stop" disabled={!!busy} onClick={() => void remove()}>
            {busy === "remove" ? <span className="spinner" /> : <IconTrash size={14} />}
            {tr.agentSkills.moveToTrash}
          </button>
          <button type="button" className="ghost" onClick={() => setRemoving(false)}>
            {tr.common.cancel}
          </button>
        </div>
      )}

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}

      {!editing && (
        <section className="sk-sec">
          <h3>{tr.agentSkills.whoCanSeeIt}</h3>
          <div className="sk-table">
            {skill.ais.map((a) => (
              <div key={a.ai} className="sk-state">
                <div className="sk-state-top">
                  <strong>{AI_NAME[a.ai]}</strong>
                  <span className={"sk-status " + a.status}>{STATUS_NAME[a.status]}</span>
                  <span className="grow" />
                  {a.can_toggle ? (
                    <button
                      type="button"
                      role="switch"
                      className="sk-switch"
                      aria-checked={a.status !== "off"}
                      aria-label={tr.agentSkills.in(skill.name, AI_NAME[a.ai])}
                      title={a.status === "off" ? tr.agentSkills.turnOn : tr.agentSkills.turnOff}
                      disabled={!!busy}
                      onClick={() => void toggle(a)}
                    >
                      <span />
                    </button>
                  ) : (
                    <span className="muted small">{tr.agentSkills.noSwitchHere}</span>
                  )}
                </div>
                {a.note && <p>{a.note}</p>}
                <p className="muted">{a.can_toggle ? tr.agentSkills.whenYouTurnItOnOr(a.how) : a.how}</p>
                {a.effects.map((e) => (
                  <p key={e} className="muted">
                    {e}
                  </p>
                ))}
                <p className="muted">
                  {a.tokens > 0 ? tr.agentSkills.takesUpInEveryConversation(tokens(a.tokens)) : tr.agentSkills.takesUpNoSpaceInConversations} · {lastUse(a, skill, usage)}
                </p>
              </div>
            ))}
            {!skill.ais.length && <p className="muted small sk-state">{tr.agentSkills.noInstalledAiLooksForSkills}</p>}
          </div>
        </section>
      )}

      {!editing && twins.length > 0 && (
        <section className="sk-sec">
          <h3>{skill.divergent ? tr.agentSkills.otherVersionsWithThisName : tr.agentSkills.identicalCopies}</h3>
          <ul className="sk-plain">
            {twins.map((t) => (
              <li key={t.id}>
                <button type="button" className="sk-linkish" onClick={() => pick(t.id)}>
                  {t.path}
                </button>
              </li>
            ))}
          </ul>
        </section>
      )}

      {!editing && skill.problems.length > 0 && (
        <section className="sk-sec">
          <h3>{tr.agentSkills.warnings}</h3>
          <ProblemList items={skill.problems} />
        </section>
      )}

      {editing ? (
        <section className="sk-sec">
          <h3>{tr.agentSkills.editSkillMd}</h3>
          <textarea
            className="mono sk-editor"
            aria-label={tr.agentSkills.skillMdContent}
            spellCheck={false}
            autoFocus
            value={draft}
            onChange={(e) => change(e.target.value)}
          />
          <ProblemList items={problems} />
          <div className="row end">
            <span className="muted small grow">{tr.agentSkills.appKeepsCopyOfFileBefore}</span>
            <button
              type="button"
              className="ghost"
              onClick={() => {
                if (!dirty.current || window.confirm(tr.agentSkills.discardChanges)) change(null);
              }}
            >
              {tr.common.cancel}
            </button>
            <button type="button" className="primary" disabled={!!busy || blocking} onClick={() => void save()}>
              {busy === "save" ? <span className="spinner" /> : <IconCheck size={14} />}
              {tr.common.save}
            </button>
          </div>
        </section>
      ) : (
        detail && (
          <section className="sk-sec">
            <div className="row">
              <h3 className="grow">{tr.agentSkills.content}</h3>
              <span className="muted small">{tr.agentSkills.whenUsed(tokens(skill.body_tokens))}</span>
              <div className="segmented">
                {(
                  [
                    ["read", tr.agentSkills.preview],
                    ["raw", tr.common.text],
                    ["files", tr.common.files(detail.files.length)],
                  ] as const
                ).map(([id, label]) => (
                  <button key={id} type="button" className={view === id ? "active" : ""} aria-pressed={view === id} onClick={() => setView(id)}>
                    {label}
                  </button>
                ))}
              </div>
            </div>
            {view === "read" && (
              <div className="sk-content">{detail.body.trim() ? <Markdown text={detail.body} /> : <p className="muted">{tr.agentSkills.noInstructions}</p>}</div>
            )}
            {view === "raw" && <pre className="sk-content">{detail.text}</pre>}
            {view === "files" && (
              <div className="sk-files">
                {detail.files.map((f) => (
                  <button key={f.path} type="button" className={"sk-file" + (file?.path === f.path ? " active" : "")} disabled={f.link} onClick={() => openFile(f.path)}>
                    <code>{f.path}</code>
                    {f.script && <span className="sk-flag warn">{tr.agentSkills.executable}</span>}
                    {f.link && <span className={"sk-flag" + (f.broken ? " danger" : "")}>{f.broken ? tr.agentSkills.brokenLink : tr.agentSkills.link}</span>}
                    <span className="muted small">{f.link ? "" : bytes(f.size)}</span>
                  </button>
                ))}
                {detail.hidden > 0 && (
                  <p className="muted small">
                    {detail.hidden === 1 ? tr.agentSkills.n1ItemHidden : tr.agentSkills.itemsHidden(detail.hidden)} {tr.agentSkills.becauseItLooksLikeItHolds}
                  </p>
                )}
                {detail.truncated && <p className="muted small">{tr.agentSkills.listWasCutShortThisSkill}</p>}
                {file && (
                  <div className="sk-viewer">
                    <strong className="mono small">{file.path}</strong>
                    {file.error ? (
                      <p className="muted small">{file.error}</p>
                    ) : !file.data ? (
                      <span className="spinner" />
                    ) : file.data.text == null ? (
                      <p className="muted small">{tr.agentSkills.notATextFile(bytes(file.data.size))}</p>
                    ) : (
                      <>
                        <pre className="sk-content">{file.data.text}</pre>
                        {file.data.truncated && <p className="muted small">{tr.agentSkills.showingOnlyBeginningOf(bytes(file.data.size))}</p>}
                      </>
                    )}
                  </div>
                )}
              </div>
            )}
          </section>
        )
      )}
    </article>
  );
}

function ProblemList({ items }: { items: Problem[] }) {
  if (!items.length) return null;
  return (
    <ul className="sk-problems">
      {items.map((p) => (
        <li key={p.text} className={p.level}>
          <IconAlert size={14} />
          <span>{p.text}</span>
        </li>
      ))}
    </ul>
  );
}
