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
import { IconAlert, IconChevronRight, IconLayers, IconPlus, IconRefresh, IconSearch, IconSparkles, IconTrash } from "./Icons";

type Show = "all" | "mine" | "problems" | "same" | "off" | "used" | "unused";

type Group = { key: string; title: string; hint: string; skills: AgentSkill[]; closed: boolean };

function groupOf(s: AgentSkill): Omit<Group, "skills"> {
  const at = s.home_label ? ` · ${s.home_label}` : "";
  switch (s.origin) {
    case "user":
      return { key: `0${s.home_label}`, title: `Suas, em todos os projetos${at}`, hint: "Pastas de skills do seu usuário", closed: false };
    case "project":
      return { key: `1${s.project_name}${s.project_id}`, title: `Projeto ${s.project_name}`, hint: "Só valem dentro deste projeto", closed: false };
    case "synced":
      return { key: `2${s.home_label}`, title: `Sincronizadas do claude.ai${at}`, hint: "Só leitura", closed: true };
    case "plugin":
      return { key: `3${s.home_label}`, title: `De plugins${at}`, hint: "Só leitura", closed: true };
    default:
      return { key: `4${s.home_label}`, title: `Embutidas nas IAs${at}`, hint: "Só leitura", closed: true };
  }
}

function plain(text: string) {
  return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
}

const Row = memo(function Row({ skill, active, pick }: { skill: AgentSkill; active: boolean; pick: (id: string) => void }) {
  const broken = skill.problems.some((p) => p.level === "error");
  return (
    <button type="button" className={"sk-row" + (active ? " active" : "")} aria-current={active || undefined} onClick={() => pick(skill.id)}>
      <span className="sk-row-main">
        <span className="sk-row-name">
          <strong>{skill.name}</strong>
          {broken && (
            <span className="sk-flag danger" title={skill.problems.find((p) => p.level === "error")?.text}>
              <IconAlert size={12} /> com erro
            </span>
          )}
          {skill.same_name.length > 0 && (
            <span className={"sk-flag" + (skill.divergent ? " warn" : "")} title="Há outra skill com este nome">
              <IconLayers size={12} /> {skill.divergent ? "versões diferentes" : "repetida"}
            </span>
          )}
        </span>
        <span className="sk-row-desc">{skill.description || "Sem descrição"}</span>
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
  }, [filtered]);

  // Com busca ou filtro, esconder resultado em grupo fechado só atrapalharia.
  const filtering = !!search.trim() || !!ai || !!place || show !== "all";
  const onlyClosed = groups.every((g) => g.closed);

  const pick = useCallback((id: string) => {
    if (dirty.current && !window.confirm("Descartar as alterações que você não salvou nesta skill?")) return;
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
            title={ai === a.id ? "Mostrar todas as IAs" : `Mostrar só o que o ${AI_NAME[a.id]} enxerga`}
            onClick={() => setAi(ai === a.id ? "" : a.id)}
          >
            <strong>{AI_NAME[a.id]}</strong>
            <span className="sk-sum-n">{a.skills}</span>
            <span className="muted small">
              {!a.present ? "não encontrada neste computador" : `ligadas · ${tokens(a.tokens)} em toda conversa`}
            </span>
            {a.unknown > 0 && <span className="muted small">mais {a.unknown} de plugins, com estado não confirmado</span>}
          </button>
        ))}
      </div>

      <div className="sk-bar">
        <div className="side-search sk-search">
          <IconSearch size={13} />
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Buscar por nome, descrição ou pasta" aria-label="Buscar skills" />
        </div>
        <select aria-label="Onde" value={place} onChange={(e) => setPlace(e.target.value)}>
          <option value="">Todos os lugares</option>
          <option value="global">Globais</option>
          {places.map(([id, name]) => (
            <option key={id} value={String(id)}>
              Projeto {name}
            </option>
          ))}
        </select>
        <select aria-label="Mostrar" value={show} onChange={(e) => setShow(e.target.value as Show)}>
          <option value="all">Todas</option>
          <option value="mine">Que posso editar</option>
          <option value="problems">Com avisos</option>
          <option value="same">Nome repetido</option>
          <option value="off">Desligadas</option>
          <option value="used">Com uso registrado</option>
          <option value="unused">Sem uso registrado</option>
        </select>
        <span className="grow" />
        <button type="button" className="ghost" onClick={() => setDialog("trash")}>
          <IconTrash size={14} />
          Lixeira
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
          Atualizar
        </button>
        <button type="button" className="primary" disabled={!inventory} onClick={() => setDialog("new")}>
          <IconPlus size={14} />
          Nova skill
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
            <strong>{removed.name}</strong> foi para a lixeira do SheepDesk.
          </span>
          <button type="button" onClick={() => void undo()}>
            Desfazer
          </button>
          <button type="button" className="ghost" onClick={() => setRemoved(null)}>
            Fechar
          </button>
        </div>
      )}
      {inventory?.notices.map((n) => (
        <div key={n} className="banner warning small">
          <IconAlert size={14} />
          <span className="grow">{n}</span>
        </div>
      ))}

      <div className={"sk-grid" + (selected ? " has-detail" : "")}>
        <div className="sk-list" aria-label="Skills encontradas">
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
                  <strong>Nada com esses filtros</strong>
                  <button
                    type="button"
                    onClick={() => {
                      setQuery("");
                      setAi("");
                      setPlace("");
                      setShow("all");
                    }}
                  >
                    Limpar filtros
                  </button>
                </>
              ) : (
                <>
                  <strong>Nenhuma skill neste computador</strong>
                  <span className="muted small">Uma skill é uma pasta com instruções que a IA lê quando a tarefa combina com a descrição.</span>
                </>
              )}
            </div>
          )}
          {!inventory && loading && (
            <div className="sk-none muted small">
              <span className="spinner" />
              Lendo as pastas de skills...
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
              onRemoved={(item) => {
                setRemoved(item);
                setSelectedId("");
                void load();
              }}
            />
          ) : (
            <div className="sk-none sk-pick">
              <IconSparkles size={22} />
              <strong>Escolha uma skill</strong>
              <span className="muted small">Veja quem enxerga, ligue ou desligue em cada IA e leia o conteúdo.</span>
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
