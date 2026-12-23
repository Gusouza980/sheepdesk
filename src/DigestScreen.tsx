import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  IconAlert,
  IconCheck,
  IconChevronRight,
  IconEdit,
  IconGitBranch,
  IconPullRequest,
  IconRefresh,
  IconSettings,
  IconSparkles,
  IconTasks,
  IconUsers,
} from "./Icons";

type Kind =
  | "approval"
  | "review"
  | "pull_blocked"
  | "task_overdue"
  | "task_today"
  | "ai_done"
  | "ai_failed"
  | "merged"
  | "commits"
  | "dirty"
  | "unpushed"
  | "behind";

export type DigestTarget =
  | { type: "project" | "git" | "session" }
  | { type: "pull"; number: number }
  | { type: "task"; id: number; column: number };

export type DigestItem = {
  kind: Kind;
  project: number;
  name: string;
  title: string;
  detail: string;
  lines: string[];
  at: number | null;
  target: DigestTarget;
};

type Section = { items: DigestItem[]; total: number };

export type Digest = {
  day: string;
  generated_at: number;
  need: Section;
  happened: Section;
  remember: Section;
  yesterday: {
    commits: { project: number; name: string; count: number; subjects: string[] }[];
    tasks: { project: number; name: string; title: string; done: boolean; seconds: number }[];
    seconds: number;
  };
  fetched: { project: number; name: string; at: number | null }[];
  missing: { project: number; name: string; source: "git" | "pulls"; reason: string; detail: string }[];
  projects: number;
};

type Prefs = { auto_open: boolean; push: boolean; push_at: number; ai: boolean };
type Setup = { prefs: Prefs; phone: { connected: boolean; push: boolean; devices: number | null; ready: boolean | null } };

const KINDS: Record<Kind, { label: string; tone: string; icon: typeof IconTasks }> = {
  approval: { label: "Aprovação da IA", tone: "warn", icon: IconSparkles },
  review: { label: "Revisão pedida", tone: "info", icon: IconPullRequest },
  pull_blocked: { label: "Seu PR", tone: "danger", icon: IconPullRequest },
  task_overdue: { label: "Tarefa atrasada", tone: "danger", icon: IconTasks },
  task_today: { label: "Tarefa de hoje", tone: "warn", icon: IconTasks },
  ai_done: { label: "IA concluiu", tone: "ok", icon: IconSparkles },
  ai_failed: { label: "IA falhou", tone: "danger", icon: IconSparkles },
  merged: { label: "PR mesclado", tone: "ok", icon: IconCheck },
  commits: { label: "Commits de outras pessoas", tone: "", icon: IconUsers },
  dirty: { label: "Sem commit", tone: "", icon: IconEdit },
  unpushed: { label: "Sem push", tone: "", icon: IconGitBranch },
  behind: { label: "Branch atrasada", tone: "", icon: IconGitBranch },
};

/** Quantos itens cada bloco mostra antes do "Ver mais". */
const SHORT = 8;

// O último resumo e o parágrafo do dia ficam prontos para a próxima visita à tela.
let last: Digest | null = null;
let lastIntro: { day: string; text: string } | null = null;

const plural = (n: number, one: string, many: string) => `${n.toLocaleString("pt-BR")} ${n === 1 ? one : many}`;
const toTime = (minutes: number) => `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;

function spent(seconds: number) {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return h ? `${h} h${m ? ` ${m} min` : ""}` : `${m} min`;
}

/** "hoje às 08:00", "ontem às 18:20", "12/12 às 09:10". */
function moment(secs: number) {
  const d = new Date(secs * 1000);
  const yesterday = new Date();
  yesterday.setDate(yesterday.getDate() - 1);
  const day =
    d.toDateString() === new Date().toDateString()
      ? "hoje"
      : d.toDateString() === yesterday.toDateString()
        ? "ontem"
        : d.toLocaleDateString("pt-BR", { day: "2-digit", month: "2-digit" });
  return `${day} às ${d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })}`;
}

type Props = {
  /** Sessões da IA abertas aqui, esperando uma resposta. */
  waiting: DigestItem[];
  onOpen: (item: DigestItem) => void;
  onNeed: (count: number) => void;
  onOpenStandup: () => void;
  onOpenRemote: () => void;
  onOpenSettings: () => void;
};

export default function DigestScreen({ waiting, onOpen, onNeed, onOpenStandup, onOpenRemote, onOpenSettings }: Props) {
  const [digest, setDigest] = useState<Digest | null>(last);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [setup, setSetup] = useState<Setup | null>(null);
  const [adjusting, setAdjusting] = useState(false);
  const [intro, setIntro] = useState<{ text: string; busy: boolean; error: string }>({ text: "", busy: false, error: "" });
  const busy = useRef(false);
  const need = useRef(onNeed);
  need.current = onNeed;

  const load = useCallback(async (force: boolean) => {
    if (busy.current) return;
    busy.current = true;
    setLoading(true);
    try {
      last = await invoke<Digest>("digest_get", { force });
      setDigest(last);
      need.current(last.need.total);
      setError("");
    } catch (e) {
      setError(String(e));
    }
    busy.current = false;
    setLoading(false);
  }, []);

  useEffect(() => {
    // Aberto (sozinho ou pelo botão), não abre de novo hoje.
    invoke("digest_opened").catch(() => {});
    invoke<Setup>("digest_setup").then(setSetup, () => {});
    void load(false);
  }, [load]);

  const write = useCallback(async (force: boolean) => {
    setIntro((i) => ({ ...i, busy: true, error: "" }));
    try {
      const text = (await invoke<string | null>("digest_intro", { force })) ?? "";
      if (last) lastIntro = { day: last.day, text };
      setIntro({ text, busy: false, error: "" });
    } catch (e) {
      setIntro({ text: "", busy: false, error: String(e) });
    }
  }, []);

  const day = digest?.day;
  const ai = setup?.prefs.ai ?? false;
  useEffect(() => {
    if (!day || !ai) return;
    if (lastIntro?.day === day) setIntro({ text: lastIntro.text, busy: false, error: "" });
    else void write(false);
  }, [day, ai, write]);

  async function save(change: Partial<Prefs>) {
    if (!setup) return;
    const prefs = { ...setup.prefs, ...change };
    setSetup({ ...setup, prefs });
    try {
      setSetup(await invoke<Setup>("digest_save", { prefs }));
    } catch (e) {
      setError(String(e));
      setSetup(await invoke<Setup>("digest_setup").catch(() => setup));
    }
  }

  const needed: Section = {
    items: [...waiting, ...(digest?.need.items ?? [])],
    total: waiting.length + (digest?.need.total ?? 0),
  };
  const date = digest ? new Date(`${digest.day}T12:00:00`).toLocaleDateString("pt-BR", { weekday: "long", day: "numeric", month: "long" }) : "";
  const rest = digest
    ? [
        digest.happened.total ? plural(digest.happened.total, "novidade desde ontem", "novidades desde ontem") : "",
        digest.remember.total ? plural(digest.remember.total, "lembrete", "lembretes") : "",
      ].filter(Boolean)
    : [];
  const fetches = new Map(digest?.fetched.map((f) => [f.project, f.at]) ?? []);

  return (
    <div className="dg">
      <div className="dg-head">
        <div className="grow">
          <p className="dg-big">
            {!digest
              ? loading
                ? "Juntando os seus projetos..."
                : "Resumo do dia"
              : needed.total
                ? `${plural(needed.total, "item precisa", "itens precisam")} de você`
                : "Nada precisa de você agora"}
          </p>
          <p className="muted">
            {digest
              ? [date.charAt(0).toUpperCase() + date.slice(1), ...rest, loading ? "atualizando..." : `lido ${moment(digest.generated_at)}`].join(" · ")
              : "PRs, tarefas, IA e Git de todos os projetos. Projetos lentos não seguram os outros."}
          </p>
        </div>
        <button type="button" aria-expanded={adjusting} onClick={() => setAdjusting(!adjusting)}>
          <IconSettings size={14} />
          Ajustes
        </button>
        <button type="button" disabled={loading} onClick={() => void load(true)}>
          {loading ? <span className="spinner" /> : <IconRefresh size={14} />}
          Atualizar
        </button>
      </div>

      {error && (
        <div role="alert" className="banner danger">
          <IconAlert size={17} />
          <span className="grow">{error}</span>
        </div>
      )}

      {adjusting && setup && <Adjust setup={setup} save={save} openRemote={onOpenRemote} openSettings={onOpenSettings} />}

      {ai && (intro.busy || intro.text || intro.error) && (
        <section className="dg-intro" aria-label="Por onde começar">
          <div className="row between">
            <span className="row">
              <IconSparkles size={15} className="ok" />
              <strong>Por onde começar</strong>
              <span className="muted small">escrito pela IA</span>
            </span>
            {!intro.busy && (
              <button type="button" className="ghost" onClick={() => void write(true)}>
                {intro.error ? "Tentar de novo" : "Escrever de novo"}
              </button>
            )}
          </div>
          {intro.busy ? <p className="muted">Escrevendo...</p> : intro.error ? <p className="muted">Não deu para escrever: {intro.error}</p> : <p>{intro.text}</p>}
        </section>
      )}

      {digest && digest.missing.length > 0 && (
        <details className="dg-missing">
          <summary>
            <IconAlert size={15} />
            {plural(new Set(digest.missing.map((m) => m.project)).size, "projeto com dados faltando", "projetos com dados faltando")}
            <span className="muted small ellipsis grow">{[...new Set(digest.missing.map((m) => m.name))].join(", ")}</span>
            <IconChevronRight size={15} className="dg-turn" />
          </summary>
          <ul>
            {digest.missing.map((m) => (
              <li key={`${m.project}:${m.source}`} title={m.detail}>
                <strong>{m.name}</strong>
                <span className="muted">
                  {m.source === "pulls" ? "PRs" : "Git"}: {m.reason}
                </span>
                {m.reason.includes("login") && (
                  <button type="button" className="ghost" onClick={onOpenSettings}>
                    Configurar
                  </button>
                )}
              </li>
            ))}
          </ul>
        </details>
      )}

      {digest && (
        <div className="dg-grid">
          <div className="dg-col">
            <Block title="Precisa de você" data={needed} none="Nenhuma revisão, PR travado, tarefa vencendo ou aprovação esperando." fetches={fetches} onOpen={onOpen} />
            <Yesterday data={digest.yesterday} onOpenStandup={onOpenStandup} />
          </div>
          <div className="dg-col">
            <Block title="Aconteceu desde ontem" data={digest.happened} none="Nada novo desde ontem." fetches={fetches} onOpen={onOpen} />
            <Block title="Não esqueça" data={digest.remember} none="Tudo commitado, enviado e em dia." fetches={fetches} onOpen={onOpen} />
            {digest.fetched.length > 0 && (
              <details className="dg-fetch">
                <summary>Até onde o Git enxerga</summary>
                <p className="muted small">
                  Branches atrasadas e commits de outras pessoas valem até o último fetch de cada projeto. O resumo não busca nada da rede.
                </p>
                <ul>
                  {[...digest.fetched]
                    .sort((a, b) => (a.at ?? 0) - (b.at ?? 0))
                    .map((f) => (
                      <li key={f.project}>
                        <span className="ellipsis">{f.name}</span>
                        <span className="muted small">{f.at ? moment(f.at) : "sem fetch desde o clone"}</span>
                      </li>
                    ))}
                </ul>
              </details>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function Block(props: { title: string; data: Section; none: string; fetches: Map<number, number | null>; onOpen: (item: DigestItem) => void }) {
  const [all, setAll] = useState(false);
  const { items, total } = props.data;
  const shown = all ? items : items.slice(0, SHORT);
  return (
    <section className="dg-block">
      <h2>
        {props.title} <span className="muted">{total}</span>
      </h2>
      {!items.length ? (
        <p className="muted">{props.none}</p>
      ) : (
        <div className="dg-list">
          {shown.map((item, n) => {
            const kind = KINDS[item.kind];
            const Icon = kind.icon;
            // Estes dois só enxergam até o último fetch: o item diz de quando ele é.
            const fetch = item.kind === "commits" || item.kind === "behind" ? props.fetches.get(item.project) : undefined;
            const detail = item.kind === "approval" && item.target.type === "project" ? "Pedido feito pelo celular: responda por lá" : item.detail;
            return (
              <button type="button" key={n} className="dg-item" onClick={() => props.onOpen(item)}>
                <span className={`dg-ic ${kind.tone}`}>
                  <Icon size={15} />
                </span>
                <span className="dg-text">
                  <span className="dg-kind">
                    <b className={kind.tone}>{kind.label}</b>
                    <span className="ellipsis">{item.name}</span>
                  </span>
                  <span className="dg-title">{item.title}</span>
                  {detail && <span className="dg-detail">{detail}</span>}
                  {item.lines.slice(0, 3).map((line, i) => (
                    <span key={i} className="dg-detail ellipsis">
                      {line}
                    </span>
                  ))}
                  {fetch !== undefined && <span className="dg-detail faint">{fetch ? `Último fetch: ${moment(fetch)}` : "Sem fetch desde o clone"}</span>}
                </span>
                <IconChevronRight size={15} className="dg-go" />
              </button>
            );
          })}
          {items.length > SHORT && (
            <button type="button" className="dg-more" aria-expanded={all} onClick={() => setAll(!all)}>
              {all ? "Mostrar menos" : `Ver mais ${items.length - SHORT}`}
            </button>
          )}
        </div>
      )}
      {all && total > items.length && (
        <p className="muted small">
          Mostrando {items.length} de {total}.
        </p>
      )}
    </section>
  );
}

function Yesterday({ data, onOpenStandup }: { data: Digest["yesterday"]; onOpenStandup: () => void }) {
  const commits = data.commits.reduce((n, c) => n + c.count, 0);
  return (
    <section className="dg-block">
      <div className="row between">
        <h2>O que você fez ontem</h2>
        <button type="button" className="ghost" onClick={onOpenStandup}>
          Abrir o Daily
        </button>
      </div>
      {!commits && !data.tasks.length ? (
        <p className="muted">Nenhum commit ou tarefa registrados ontem.</p>
      ) : (
        <div className="dg-list dg-done">
          {data.tasks.map((t, i) => (
            <div key={`t${i}`}>
              <span>{t.title}</span>
              <span className="muted small">{[t.name, t.done ? "concluída" : "", t.seconds >= 60 ? spent(t.seconds) : ""].filter(Boolean).join(" · ")}</span>
            </div>
          ))}
          {data.commits.map((c) => (
            <div key={`c${c.project}`}>
              <span>
                {plural(c.count, "commit", "commits")} <span className="muted small">{c.name}</span>
              </span>
              {c.subjects.slice(0, 5).map((s, i) => (
                <span key={i} className="muted small ellipsis">
                  {s}
                </span>
              ))}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

function Adjust(props: { setup: Setup; save: (change: Partial<Prefs>) => void; openRemote: () => void; openSettings: () => void }) {
  const { prefs, phone } = props.setup;
  const [time, setTime] = useState(toTime(prefs.push_at));
  useEffect(() => setTime(toTime(prefs.push_at)), [prefs.push_at]);
  const blocked = !phone.connected
    ? "Para receber, conecte o celular em Acesso remoto."
    : phone.ready === false
      ? "O banco do seu Supabase precisa da atualização: copie o SQL em Acesso remoto."
      : !phone.push
        ? "Para receber, ligue também “Avisos no celular” em Acesso remoto."
        : phone.devices === 0
          ? "Nenhum aparelho ativou os avisos ainda."
          : "";

  function commit() {
    const m = time.match(/^(\d{2}):(\d{2})/);
    if (!m) return setTime(toTime(prefs.push_at));
    const at = Number(m[1]) * 60 + Number(m[2]);
    if (at !== prefs.push_at) props.save({ push_at: at });
  }

  return (
    <section className="dg-adjust" aria-label="Ajustes do resumo do dia">
      <div>
        <label className="check">
          <input type="checkbox" checked={prefs.auto_open} onChange={(e) => props.save({ auto_open: e.target.checked })} />
          Abrir na primeira vez que eu usar o app no dia
        </label>
      </div>
      <div>
        <div className="dg-when">
          <label className="check">
            <input type="checkbox" checked={prefs.push} onChange={(e) => props.save({ push: e.target.checked })} />
            Avisar no celular às
          </label>
          <input type="time" aria-label="Horário do aviso" value={time} disabled={!prefs.push} onChange={(e) => setTime(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && commit()} />
        </div>
        <p className="muted small">
          O aviso leva só contagens. Com o computador desligado na hora, ele sai quando o app voltar a abrir, no mesmo dia.
        </p>
        {prefs.push && blocked && (
          <p className="small dg-blocked">
            {blocked}{" "}
            <button type="button" className="ghost" onClick={props.openRemote}>
              Abrir o Acesso remoto
            </button>
          </p>
        )}
      </div>
      <div>
        <label className="check">
          <input type="checkbox" checked={prefs.ai} onChange={(e) => props.save({ ai: e.target.checked })} />
          Escrever “por onde começar” com IA
        </label>
        <p className="muted small">
          Usa o provedor de resumos das suas configurações e envia só títulos, nomes de projeto e contagens: nada de código, notas ou branches.{" "}
          <button type="button" className="ghost" onClick={props.openSettings}>
            Ver o provedor
          </button>
        </p>
      </div>
    </section>
  );
}
