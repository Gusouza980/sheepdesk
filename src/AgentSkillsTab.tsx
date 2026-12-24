import { memo, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import {
  AI_NAME,
  AI_SHORT,
  STATUS_NAME,
  agentSkills,
  tokens,
  type AgentSkill,
  type AiId,
  type Inventory,
  type TrashItem,
  type Usage,
} from "./agentSkills";
import AgentSkillDetail from "./AgentSkillDetail";
import { NewSkillDialog, ShareDialog, TrashDialog } from "./AgentSkillDialogs";
import { libraryApi, updates, type LocalLibrary } from "./library";
import { InstallDialog, PublishDialog } from "./LibraryDialogs";
import { orgApi, type OrgStatus } from "./org";
import { invoke } from "@tauri-apps/api/core";
import { IconAlert, IconChevronRight, IconLayers, IconPlus, IconRefresh, IconSearch, IconSparkles, IconTrash } from "./Icons";
import { language, tr, useLanguage } from "./i18n";

type Show = "all" | "mine" | "problems" | "same" | "off" | "used" | "unused";

type Group = { key: string; title: string; hint: string; skills: AgentSkill[]; closed: boolean };

function groupOf(s: AgentSkill): Omit<Group, "skills"> {
  const at = s.home_label ? ` · ${s.home_label}` : "";
  switch (s.origin) {
    case "user":
      return { key: `0${s.home_label}`, title: tr.agentSkills.yoursInAllProjects(at), hint: tr.agentSkills.skillsFoldersInYourHomeDirectory, closed: false };
    case "project":
      return { key: `1${s.project_name}${s.project_id}`, title: tr.agentSkills.project2(s.project_name), hint: tr.agentSkills.onlyApplyInsideThisProject, closed: false };
    case "synced":
      return { key: `2${s.home_label}`, title: tr.agentSkills.syncedFromClaudeAi(at), hint: tr.agentSkills.readOnly, closed: true };
    case "plugin":
      return { key: `3${s.home_label}`, title: tr.agentSkills.fromPlugins(at), hint: tr.agentSkills.readOnly, closed: true };
    default:
      return { key: `4${s.home_label}`, title: tr.agentSkills.builtIntoTheAis(at), hint: tr.agentSkills.readOnly, closed: true };
  }
}

function plain(text: string) {
  return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
}

const Row = memo(function Row({ skill, active, pick }: { skill: AgentSkill; active: boolean; pick: (id: string) => void }) {
  useLanguage();
  const broken = skill.problems.some((p) => p.level === "error");
  return (
    <button type="button" className={"sk-row" + (active ? " active" : "")} aria-current={active || undefined} onClick={() => pick(skill.id)}>
      <span className="sk-row-main">
        <span className="sk-row-name">
          <strong>{skill.name}</strong>
          {broken && (
            <span className="sk-flag danger" title={skill.problems.find((p) => p.level === "error")?.text}>
              <IconAlert size={12} /> {tr.common.withError}
            </span>
          )}
          {skill.same_name.length > 0 && (
            <span className={"sk-flag" + (skill.divergent ? " warn" : "")} title={tr.agentSkills.thereIsAnotherSkillWithThis}>
              <IconLayers size={12} /> {skill.divergent ? tr.agentSkills.differentVersions : tr.agentSkills.duplicate}
            </span>
          )}
        </span>
        <span className="sk-row-desc">{skill.description || tr.agentSkills.noDescription2}</span>
      </span>
      <span className="sk-ais">
        {skill.ais.map((a) => (
          <span key={a.ai} className={"sk-ai " + a.status} title={`${AI_NAME[a.ai]}: ${STATUS_NAME[a.status].toLowerCase()}`}>
            {AI_SHORT[a.ai]}
          </span>
        ))}
      </span>
    </button>
  );
});

export default function AgentSkillsTab() {
  const [inventory, setInventory] = useState<Inventory | null>(null);
  const [usage, setUsage] = useState<Usage[] | null>(null);
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(true);
  const [selectedId, setSelectedId] = useState("");
  const [query, setQuery] = useState("");
  const [ai, setAi] = useState<AiId | "">("");
  const [place, setPlace] = useState("");
  const [show, setShow] = useState<Show>("all");
  const [toggledGroups, setToggledGroups] = useState<Record<string, boolean>>({});
  const [dialog, setDialog] = useState<"" | "new" | "trash">("");
  const [sharing, setSharing] = useState<AgentSkill | null>(null);
  const [removed, setRemoved] = useState<TrashItem | null>(null);
  const [stamp, setStamp] = useState(0);
  const dirty = useRef(false);
  const [team, setTeam] = useState<{ status: OrgStatus; library: LocalLibrary; folders: Map<string, number> } | null>(null);
  const [publishing, setPublishing] = useState<AgentSkill | null>(null);
  const [updating, setUpdating] = useState(false);
  const search = useDeferredValue(query);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      setInventory(await agentSkills.inventory());
      setStamp((n) => n + 1);
      setError("");
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  const loadUsage = useCallback(() => {
    agentSkills.usage().then(setUsage, () => setUsage([]));
  }, []);

  useEffect(() => {
    void load();
    loadUsage();
  }, [load, loadUsage]);

  // Com organização, o último estado lido basta: daqui nada vai à rede.
  const loadTeam = useCallback(async () => {
    try {
      const status = await invoke<OrgStatus>("org_status");
      if (!status.view?.skills) return setTeam(null);
      const [library, local] = await Promise.all([libraryApi.local(), orgApi.local()]);
      setTeam({ status, library, folders: new Map(local.flatMap((l) => ((l.linked ?? l.matches[0]) === undefined ? [] : [[l.project, (l.linked ?? l.matches[0])!] as const]))) });
    } catch {
      setTeam(null);
    }
  }, []);
  useEffect(() => void loadTeam(), [loadTeam, stamp]);
  const teamUpdates = useMemo(() => (team ? updates(team.status.view!.skills!, team.library.here, team.folders) : []), [team]);

  const used = useMemo(() => new Set(usage?.map((u) => u.skill)), [usage]);
  const byId = useMemo(() => new Map(inventory?.skills.map((s) => [s.id, s])), [inventory]);
  const places = useMemo(() => {
    const out = new Map<number, string>();
    for (const t of inventory?.targets ?? []) if (t.project_id != null) out.set(t.project_id, t.place);
    return [...out];
  }, [inventory]);

  const filtered = useMemo(() => {
    const words = plain(search).split(/\s+/).filter(Boolean);
    return (inventory?.skills ?? []).filter((s) => {
      if (ai && !s.ais.some((a) => a.ai === ai)) return false;
      if (place === "global" ? s.project_id != null : place && String(s.project_id) !== place) return false;
      if (show === "mine" && s.origin !== "user" && s.origin !== "project") return false;
      if (show === "problems" && !s.problems.length) return false;
      if (show === "same" && !s.same_name.length) return false;
      if (show === "off" && !s.ais.some((a) => a.status === "off" && (!ai || a.ai === ai))) return false;
      if (show === "used" && !used.has(s.id)) return false;
      if (show === "unused" && used.has(s.id)) return false;
      if (!words.length) return true;
      const text = plain(`${s.name} ${s.folder} ${s.description} ${s.project_name ?? ""} ${s.plugin?.name ?? ""} ${s.path}`);
      return words.every((w) => text.includes(w));
    });
  }, [inventory, search, ai, place, show, used]);

  const groups = useMemo(() => {
    const out = new Map<string, Group>();
    for (const s of filtered) {
      const g = groupOf(s);
      const found = out.get(g.key);
      if (found) found.skills.push(s);
      else out.set(g.key, { ...g, skills: [s] });
    }
    for (const g of out.values()) g.skills.sort((a, b) => a.name.localeCompare(b.name) || a.id.localeCompare(b.id));
    return [...out.values()].sort((a, b) => a.key.localeCompare(b.key));
  }, [filtered, language()]);

  // Com busca ou filtro, esconder resultado em grupo fechado só atrapalharia.
  const filtering = !!search.trim() || !!ai || !!place || show !== "all";
  const onlyClosed = groups.every((g) => g.closed);

  const pick = useCallback((id: string) => {
    if (dirty.current && !window.confirm(tr.agentSkills.discardUnsavedChangesToThisSkill)) return;
    dirty.current = false;
    setSelectedId(id);
  }, []);

  const goTo = useCallback(
    async (id: string) => {
      await load();
      dirty.current = false;
      setSelectedId(id);
    },
    [load],
  );

  async function undo() {
    if (!removed) return;
    try {
      await agentSkills.restore(removed.id);
      setRemoved(null);
      await load();
    } catch (e) {
      setError(String(e));
    }
  }

  const selected = byId.get(selectedId) ?? null;
  const total = inventory?.skills.length ?? 0;

  return (
    <section className="sk">
      <div className="sk-summary">
        {inventory?.ais.map((a) => (
          <button
            key={a.id}
            type="button"
            className={"sk-sum" + (ai === a.id ? " active" : "")}
            aria-pressed={ai === a.id}
            title={ai === a.id ? tr.agentSkills.showAllAis : tr.agentSkills.showOnlyWhatCanSee(AI_NAME[a.id])}
            onClick={() => setAi(ai === a.id ? "" : a.id)}
          >
            <strong>{AI_NAME[a.id]}</strong>
            <span className="sk-sum-n">{a.skills}</span>
            <span className="muted small">
              {!a.present ? tr.agentSkills.notFoundOnThisComputer : tr.agentSkills.onInEveryConversation(tokens(a.tokens))}
            </span>
            {a.unknown > 0 && <span className="muted small">{tr.agentSkills.plusFromPluginsStatusNotConfirmed(a.unknown)}</span>}
          </button>
        ))}
      </div>

      <div className="sk-bar">
        <div className="side-search sk-search">
          <IconSearch size={13} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={tr.agentSkills.searchByNameDescriptionOrFolder} aria-label={tr.agentSkills.searchSkills} />
        </div>
        <select aria-label={tr.agentSkills.where} value={place} onChange={(e) => setPlace(e.target.value)}>
          <option value="">{tr.agentSkills.everywhere}</option>
          <option value="global">{tr.agentSkills.global}</option>
          {places.map(([id, name]) => (
            <option key={id} value={String(id)}>
              {tr.agentSkills.project3(name)}
            </option>
          ))}
        </select>
        <select aria-label={tr.agentSkills.show} value={show} onChange={(e) => setShow(e.target.value as Show)}>
          <option value="all">{tr.common.all}</option>
          <option value="mine">{tr.agentSkills.iCanEdit}</option>
          <option value="problems">{tr.agentSkills.withWarnings}</option>
          <option value="same">{tr.agentSkills.duplicateName}</option>
          <option value="off">{tr.agentSkills.off3}</option>
          <option value="used">{tr.agentSkills.withRecordedUsage}</option>
          <option value="unused">{tr.agentSkills.withoutRecordedUsage}</option>
        </select>
        <span className="grow" />
        <button type="button" className="ghost" onClick={() => setDialog("trash")}>
          <IconTrash size={14} />
          {tr.agentSkills.trash}
        </button>
        <button
          type="button"
          className="ghost"
          disabled={loading}
          onClick={() => {
            void load();
            loadUsage();
          }}
        >
          {loading ? <span className="spinner" /> : <IconRefresh size={14} />}
          {tr.common.refresh}
        </button>
        <button type="button" className="primary" disabled={!inventory} onClick={() => setDialog("new")}>
          <IconPlus size={14} />
          {tr.agentSkills.newSkill}
        </button>
      </div>

      {error && (
        <div className="banner danger small" role="alert">
          <span>{error}</span>
        </div>
      )}
      {removed && (
        <div className="banner info small" role="status">
          <span className="grow">
            {tr.agentSkills.wasMovedToSheepdeskTrash(removed.name)}
          </span>
          <button type="button" onClick={() => void undo()}>
            {tr.agentSkills.undo}
          </button>
          <button type="button" className="ghost" onClick={() => setRemoved(null)}>
            {tr.common.close}
          </button>
        </div>
      )}
      {teamUpdates.length > 0 && (
        <div className="banner info small">
          <span className="grow">{tr.library.updatesAvailable(teamUpdates.length)}</span>
          <button type="button" onClick={() => setUpdating(true)}>{tr.library.seeUpdates}</button>
        </div>
      )}
      {inventory?.notices.map((n) => (
        <div key={n} className="banner warning small">
          <IconAlert size={14} />
          <span className="grow">{n}</span>
        </div>
      ))}

      <div className={"sk-grid" + (selected ? " has-detail" : "")}>
        <div className="sk-list" aria-label={tr.agentSkills.skillsFound}>
          {groups.map((g) => {
            const open = toggledGroups[g.key] ?? (!g.closed || filtering || onlyClosed);
            return (
              <div key={g.key} className="sk-group">
                <button
                  type="button"
                  className="sk-group-head"
                  aria-expanded={open}
                  title={g.hint}
                  onClick={() => setToggledGroups((prev) => ({ ...prev, [g.key]: !open }))}
                >
                  <IconChevronRight size={13} className={"sk-turn" + (open ? " open" : "")} />
                  <span className="grow ellipsis">{g.title}</span>
                  <span className="muted small">{g.skills.length}</span>
                </button>
                {open && g.skills.map((s) => <Row key={s.id} skill={s} active={s.id === selected?.id} pick={pick} />)}
              </div>
            );
          })}
          {inventory && !filtered.length && (
            <div className="sk-none">
              {total ? (
                <>
                  <strong>{tr.agentSkills.nothingMatchesTheseFilters}</strong>
                  <button
                    type="button"
                    onClick={() => {
                      setQuery("");
                      setAi("");
                      setPlace("");
                      setShow("all");
                    }}
                  >
                    {tr.common.clearFilters}
                  </button>
                </>
              ) : (
                <>
                  <strong>{tr.agentSkills.noSkillsOnThisComputer}</strong>
                  <span className="muted small">{tr.agentSkills.skillIsFolderOfInstructionsAi}</span>
                </>
              )}
            </div>
          )}
          {!inventory && loading && (
            <div className="sk-none muted small">
              <span className="spinner" />
              {tr.agentSkills.readingTheSkillsFolders}
            </div>
          )}
        </div>

        <div className="sk-detail">
          {selected ? (
            <AgentSkillDetail
              key={selected.id}
              skill={selected}
              stamp={stamp}
              usage={usage}
              byId={byId}
              dirty={dirty}
              back={() => pick("")}
              pick={pick}
              reload={load}
              share={() => setSharing(selected)}
              publish={team ? () => setPublishing(selected) : undefined}
              onRemoved={(item) => {
                setRemoved(item);
                setSelectedId("");
                void load();
              }}
            />
          ) : (
            <div className="sk-none sk-pick">
              <IconSparkles size={22} />
              <strong>{tr.agentSkills.chooseASkill}</strong>
              <span className="muted small">{tr.agentSkills.seeWhoCanSeeItTurn}</span>
            </div>
          )}
        </div>
      </div>

      {dialog === "new" && inventory && (
        <NewSkillDialog
          targets={inventory.targets}
          close={() => setDialog("")}
          done={(id) => {
            setDialog("");
            void goTo(id);
          }}
        />
      )}
      {publishing && team && (
        <PublishDialog
          status={team.status}
          view={team.status.view!}
          local={publishing}
          close={() => {
            setPublishing(null);
            void loadTeam();
          }}
        />
      )}
      {updating && team && (
        <InstallDialog
          updating
          jobs={teamUpdates}
          targets={team.library.targets}
          close={(changed) => {
            setUpdating(false);
            if (changed) void load();
          }}
        />
      )}
      {dialog === "trash" && <TrashDialog close={() => setDialog("")} changed={load} />}
      {sharing && inventory && (
        <ShareDialog
          skill={sharing}
          targets={inventory.targets}
          links={inventory.links}
          close={() => setSharing(null)}
          done={(id) => {
            setSharing(null);
            void goTo(id);
          }}
        />
      )}
    </section>
  );
}
