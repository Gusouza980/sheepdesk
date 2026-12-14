import { useCallback, useEffect, useState } from "react";
import { api, Profile, Project } from "./api";
import { sessionsOf } from "./terminals";

/** O que ativar um perfil vai fazer: o que é desligado e o que sobe. */
export function plan(profile: Profile, projects: Project[]) {
  const active = (p: Project) => p.services.some((s) => s.state === "running") || sessionsOf(p.id).some((s) => !s.exited);
  return {
    stop: projects.filter((p) => !profile.projects.includes(p.id) && active(p)),
    start: projects.filter((p) => profile.projects.includes(p.id)),
  };
}

type Props = {
  projects: Project[];
  busy: boolean;
  activate: (profile: Profile) => void;
  onError: (message: string) => void;
};

export default function Profiles({ projects, busy, activate, onError }: Props) {
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [editing, setEditing] = useState<Profile | "new" | null>(null);
  const [confirming, setConfirming] = useState<Profile | null>(null);

  const reload = useCallback(() => {
    api.listProfiles().then(setProfiles, (e) => onError(String(e)));
  }, [onError]);
  useEffect(reload, [reload, projects.length]);

  const nameOf = (id: number) => projects.find((p) => p.id === id)?.name;
  const next = confirming && plan(confirming, projects);

  return (
    <>
      <div className="row">
        <h2 className="grow">Perfis de trabalho</h2>
        <button className="dashed" onClick={() => setEditing("new")}>
          + Novo perfil
        </button>
      </div>
      {!profiles.length && (
        <div className="muted small">Agrupe os projetos que você usa juntos para subir todos, e derrubar o resto, com um clique.</div>
      )}
      <div className="cards">
        {profiles.map((profile) => (
          <section key={profile.id} className="card profile">
            <strong>{profile.name}</strong>
            <div className="muted small wrap">{profile.projects.map(nameOf).filter(Boolean).join(", ") || "Nenhum projeto"}</div>
            <div className="row">
              <button className="primary" disabled={busy || !profile.projects.length} onClick={() => setConfirming(profile)}>
                {busy ? "Aguarde..." : "Ativar"}
              </button>
              <button onClick={() => setEditing(profile)}>Editar</button>
            </div>
          </section>
        ))}
      </div>

      {confirming && next && (
        <div className="overlay">
          <div className="modal" role="dialog" aria-label="Ativar perfil" onKeyDown={(e) => e.key === "Escape" && setConfirming(null)}>
            <h2>Ativar {confirming.name}</h2>
            <div>
              <b>Sobe:</b> {next.start.map((p) => p.name).join(", ") || "nada"}
            </div>
            <div>
              <b>Derruba e fecha os terminais de:</b> {next.stop.map((p) => p.name).join(", ") || "nada"}
            </div>
            <div className="row end">
              <button onClick={() => setConfirming(null)}>Cancelar</button>
              <button
                className="primary"
                autoFocus
                onClick={() => {
                  setConfirming(null);
                  activate(confirming);
                }}
              >
                Ativar perfil
              </button>
            </div>
          </div>
        </div>
      )}

      {editing && (
        <EditProfile
          profile={editing === "new" ? null : editing}
          projects={projects}
          close={() => {
            setEditing(null);
            reload();
          }}
        />
      )}
    </>
  );
}

function EditProfile({ profile, projects, close }: { profile: Profile | null; projects: Project[]; close: () => void }) {
  const [name, setName] = useState(profile?.name ?? "");
  const [chosen, setChosen] = useState(new Set(profile?.projects ?? []));
  const [error, setError] = useState("");
  const [confirming, setConfirming] = useState(false);

  const toggle = (id: number) =>
    setChosen((current) => {
      const next = new Set(current);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  async function run(work: () => Promise<unknown>) {
    try {
      await work();
      close();
    } catch (e) {
      setError(String(e));
    }
  }

  return (
    <div className="overlay">
      <form
        className="modal"
        onKeyDown={(e) => e.key === "Escape" && close()}
        onSubmit={(e) => {
          e.preventDefault();
          run(() => api.saveProfile(profile?.id ?? null, name, [...chosen]));
        }}
      >
        <h2>{profile ? "Editar perfil" : "Novo perfil"}</h2>
        <label>
          Nome
          <input value={name} onChange={(e) => setName(e.target.value)} autoFocus placeholder="Cliente X" />
        </label>
        <fieldset>
          <legend>Projetos</legend>
          {projects.map((p) => (
            <label key={p.id} className="check">
              <input type="checkbox" checked={chosen.has(p.id)} onChange={() => toggle(p.id)} />
              {p.name}
            </label>
          ))}
        </fieldset>
        {error && <div className="error">{error}</div>}
        <div className="row">
          {profile &&
            (confirming ? (
              <button type="button" className="stop" onClick={() => run(() => api.deleteProfile(profile.id))}>
                Confirmar exclusão
              </button>
            ) : (
              <button type="button" onClick={() => setConfirming(true)}>
                Excluir
              </button>
            ))}
          <span className="grow" />
          <button type="button" onClick={close}>
            Cancelar
          </button>
          <button className="primary">Salvar</button>
        </div>
      </form>
    </div>
  );
}
