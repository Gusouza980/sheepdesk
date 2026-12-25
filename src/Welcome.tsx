// Boas-vindas: a primeira abertura, em passos curtos que podem ser pulados. Nada aqui é obrigatório,
// e o que precisa de um formulário leva às telas que já existem.
import { ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import AddProject from "./AddProject";
import { ai, type GitHubStatus, type Provider, type SettingsView } from "./ai";
import type { Project } from "./api";
import { IconArrowLeft, IconCheck, IconChevronRight, IconCommand, IconCpu, IconDownload, IconFolder, IconGitHub, IconGitLab, IconOverview, IconShield, IconSparkles, SheepLogo } from "./Icons";
import LanguageSettings from "./LanguageSettings";
import { tr } from "./i18n";

const KEY = "welcome";
const LAST = 4;

export type WelcomePlace = "repos" | "ai-hub" | "palette" | "doctor" | "github" | "gitlab" | "ai-accounts" | { project: number };

/** `open`: na tela. `paused`: a pessoa foi resolver um passo em outra tela e pode voltar. */
export function useWelcome(projects: Project[] | undefined) {
  const [state, setState] = useState<"open" | "paused" | null>(null);
  const [step, setStep] = useState(0);
  const decided = useRef(false);
  // Antes de desenhar: só com a lista de projetos lida, e uma vez por abertura do app.
  useLayoutEffect(() => {
    if (!projects || decided.current) return;
    decided.current = true;
    // Quem já tem projetos já conhece o app, mesmo que um dia remova todos.
    if (projects.length) localStorage.setItem(KEY, "done");
    else if (localStorage.getItem(KEY) !== "done") setState("open");
  }, [projects]);
  return {
    state,
    step,
    setStep,
    review: () => {
      setStep(0);
      setState("open");
    },
    pause: () => setState("paused"),
    resume: () => setState("open"),
    /** Concluir e pular gravam o mesmo: não aparece mais sozinha. */
    finish: () => {
      localStorage.setItem(KEY, "done");
      setState(null);
    },
  };
}

type Props = {
  step: number;
  setStep: (step: number) => void;
  projects: Project[];
  /** Busca de novo os projetos e o que veio do Rust. */
  reload: () => Promise<void>;
  /** Sai para resolver algo em outra tela, sem encerrar. */
  leave: (to: WelcomePlace) => void;
  finish: (to?: WelcomePlace) => void;
};

export default function Welcome({ step, setStep, projects, reload, leave, finish }: Props) {
  const [adding, setAdding] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);

  // O leitor de tela lê o passo novo, e o Tab segue dali.
  useEffect(() => {
    if (!adding) title.current?.focus();
  }, [step, adding]);
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    return () => before?.focus?.();
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (adding) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      if (ctrl && (key === "k" || (e.shiftKey && key === "f"))) {
        // O app está atrás desta tela: o atalho só vale no passo que o ensina.
        e.preventDefault();
        e.stopImmediatePropagation();
        if (key === "k" && step === LAST) finish("palette");
      } else if (e.key === "Escape" && !(e.target instanceof HTMLSelectElement)) finish();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  });

  const heads: [string, ReactNode][] = [
    [tr.start.helloTitle, tr.start.helloText],
    [tr.start.projectTitle, tr.start.projectText],
    [tr.start.forgeTitle, tr.start.forgeText],
    [tr.start.aiTitle, tr.start.aiText],
    [tr.start.endTitle, tr.start.endText],
  ];
  const newest = projects[projects.length - 1];

  return (
    <>
      <div className="welcome" role="dialog" aria-modal="true" aria-labelledby="welcome-title" inert={adding}>
        <div className="welcome-box">
          <header className="row">
            <SheepLogo size={30} />
            <span className="grow muted small">{tr.start.stepOf(step + 1, LAST + 1)}</span>
            {step < LAST && <button type="button" className="ghost" onClick={() => finish()}>{tr.start.skipAll}</button>}
          </header>
          <div className="welcome-bar" aria-hidden="true"><span style={{ width: `${((step + 1) / (LAST + 1)) * 100}%` }} /></div>

          <div className="welcome-body">
            <div>
              <h1 id="welcome-title" ref={title} tabIndex={-1}>{heads[step][0]}</h1>
              <p className="muted">{heads[step][1]}</p>
            </div>
            {step === 0 && <LanguageSettings changed={() => void reload()} />}
            {step === 1 && (
              <>
                {newest && (
                  <div className="banner success" role="status">
                    <IconCheck size={16} />
                    <span className="grow wrap">{projects.length === 1 ? tr.start.projectAdded(newest.name) : tr.start.projectsAdded(projects.length)}</span>
                  </div>
                )}
                <Choice icon={<IconFolder size={20} />} title={tr.start.pickFolder} text={tr.start.pickFolderText} onClick={() => setAdding(true)} />
                <Choice icon={<IconDownload size={20} />} title={tr.start.clone} text={tr.start.cloneText} onClick={() => leave("repos")} />
                <p className="muted small">{tr.start.dockerOptional}</p>
              </>
            )}
            {step === 2 && <Forges leave={leave} />}
            {step === 3 && <Ais leave={leave} />}
            {step === LAST && (
              <div className="welcome-next">
                {newest ? (
                  <Choice icon={<IconOverview size={20} />} title={tr.start.openProject(newest.name)} text={tr.start.openProjectText} onClick={() => finish({ project: newest.id })} />
                ) : (
                  <Choice icon={<IconFolder size={20} />} title={tr.app.addProject} text={tr.start.pickFolderText} onClick={() => setStep(1)} />
                )}
                <Choice icon={<IconCommand size={20} />} title={tr.start.palette} text={tr.start.paletteText} onClick={() => finish("palette")} />
                <Choice icon={<IconShield size={20} />} title={tr.start.checkup} text={tr.start.checkupText} onClick={() => finish("doctor")} />
                <Choice icon={<IconSparkles size={20} />} title={tr.common.aiHub} text={tr.start.hubText} onClick={() => finish("ai-hub")} />
              </div>
            )}
          </div>

          <footer className="row">
            {step > 0 && (
              <button type="button" className="ghost" onClick={() => setStep(step - 1)}>
                <IconArrowLeft size={14} />
                {tr.common.back}
              </button>
            )}
            <span className="grow" />
            {step === 1 && !newest ? (
              <button type="button" onClick={() => setStep(step + 1)}>{tr.start.skipStep}</button>
            ) : (
              <button type="button" className="primary" onClick={() => (step === LAST ? finish() : setStep(step + 1))}>
                {step === LAST ? tr.start.begin : tr.start.next}
                <IconChevronRight size={14} />
              </button>
            )}
          </footer>
        </div>
      </div>
      {adding && (
        <AddProject
          close={() => setAdding(false)}
          added={async () => {
            await reload();
            setAdding(false);
          }}
        />
      )}
    </>
  );
}

function Choice({ icon, title, text, onClick }: { icon: ReactNode; title: string; text: string; onClick: () => void }) {
  return (
    <button type="button" className="org-choice" onClick={onClick}>
      {icon}
      <span className="stack">
        <strong>{title}</strong>
        <span className="muted small">{text}</span>
      </span>
    </button>
  );
}

type Found = { on: boolean; text: string } | null;

/** Uma conta: o que já foi detectado e, se falta algo, o caminho em Configurações. */
function Account({ icon, name, found, action, onClick }: { icon: ReactNode; name: string; found: Found; action: string; onClick: () => void }) {
  return (
    <li className="welcome-account">
      {icon}
      <div className="grow">
        <strong>{name}</strong>
        <div className={"small " + (found?.on ? "ok" : "muted")} role="status">{found ? found.text : tr.common.checking2}</div>
      </div>
      {found?.on ? <IconCheck size={16} className="ok" /> : found ? <button type="button" aria-label={`${action}: ${name}`} onClick={onClick}>{action}</button> : <span className="spinner" aria-hidden="true" />}
    </li>
  );
}

function Forges({ leave }: { leave: Props["leave"] }) {
  const [github, setGithub] = useState<Found>(null);
  const [gitlab, setGitlab] = useState<Found>(null);
  useEffect(() => {
    let alive = true;
    const read = (status: Promise<GitHubStatus>, set: (f: Found) => void) =>
      status
        .then((s): Found => (s.login ? { on: true, text: tr.aiSettings.connectedAs(s.login) } : { on: false, text: s.error ? tr.start.couldNotCheck : tr.start.notConnected }))
        .catch((): Found => ({ on: false, text: tr.start.couldNotCheck }))
        .then((f) => alive && set(f));
    void read(ai.githubStatus(), setGithub);
    void read(ai.gitlabStatus(), setGitlab);
    return () => void (alive = false);
  }, []);
  return (
    <>
      <ul className="welcome-accounts">
        <Account icon={<IconGitHub size={20} />} name="GitHub" found={github} action={tr.start.connect} onClick={() => leave("github")} />
        <Account icon={<IconGitLab size={20} />} name="GitLab" found={gitlab} action={tr.start.connect} onClick={() => leave("gitlab")} />
      </ul>
      <p className="muted small">{tr.start.forgeHint}</p>
    </>
  );
}

function Ais({ leave }: { leave: Props["leave"] }) {
  const [view, setView] = useState<SettingsView | null>(null);
  const [error, setError] = useState("");
  useEffect(() => void ai.settings().then(setView, (e) => setError(String(e))), []);
  const keys = view?.providers.filter((p) => p.kind === "api" && p.has_key) ?? [];
  if (error) return <div role="alert" className="error small wrap">{error}</div>;
  return (
    <>
      <ul className="welcome-accounts">
        {view?.providers.filter((p) => p.kind === "cli").map((p) => <Ai key={p.id} provider={p} leave={leave} />)}
        {keys.map((p) => <Account key={p.id} icon={<IconCpu size={20} />} name={p.name} found={{ on: true, text: tr.aiSettings.keyStored }} action="" onClick={() => {}} />)}
      </ul>
      <p className="muted small">{tr.start.aiHint}</p>
    </>
  );
}

function Ai({ provider, leave }: { provider: Provider; leave: Props["leave"] }) {
  const [found, setFound] = useState<(Found & { installed?: boolean }) | null>(null);
  useEffect(() => {
    let alive = true;
    ai.cliStatus(provider.id)
      .then((s) => ({ on: !!s.logged_in, installed: s.installed, text: !s.installed ? tr.aiSettings.notInstalled : s.logged_in ? tr.start.connected : tr.aiSettings.installedNotLoggedIn }))
      .catch(() => ({ on: false, text: tr.start.couldNotCheck }))
      .then((f) => alive && setFound(f));
    return () => void (alive = false);
  }, [provider.id]);
  const name = provider.name.replace(/ \(.*\)$/, "");
  return <Account icon={<IconSparkles size={20} />} name={name} found={found} action={found?.installed === false ? tr.start.howToInstall : tr.start.connect} onClick={() => leave("ai-accounts")} />;
}
