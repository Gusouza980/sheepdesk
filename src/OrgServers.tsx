// O cadastro de servidores do time: quem lidera escreve o endereço, cada pessoa importa com o próprio usuário e chave.
import { useState } from "react";
import { flowApi, folderOf, placeName, projectName, type ServerPlace, type Shared, type TeamServer, useLoad, useWork } from "./flow";
import { IconEdit, IconLock, IconPlus, IconServer } from "./Icons";
import { Dialog } from "./LibraryDialogs";
import { notify } from "./notifications";
import { Failed, NeedsUpdate, ProjectPick } from "./OrgFlow";
import type { OrgProps } from "./OrgPeople";
import type { Local } from "./org";
import { canSetStandards } from "./team";
import { tr } from "./i18n";

type Props = OrgProps & { local: Local[]; openServers: () => void };
const PLACES: ServerPlace[] = ["producao", "homologacao", "teste"];
const ENGINES = { postgres: "PostgreSQL", mysql: "MySQL", mariadb: "MariaDB" };

export default function OrgServers(props: Props) {
  return props.view.delivery ? <Servers {...props} /> : <NeedsUpdate />;
}

function Servers(props: Props) {
  const { view, status, openServers } = props;
  const servers = view.delivery!.servers;
  const here = useLoad(`servers:${status.org}:${JSON.stringify(servers.map((s) => [s.id, s.host, s.port]))}`, flowApi.serversHere);
  const [only, setOnly] = useState("");
  const [edit, setEdit] = useState<TeamServer | "new" | null>(null);
  const [bring, setBring] = useState<TeamServer | null>(null);
  const can = (project: string | null) => canSetStandards(status, view, project);
  const lead = can(null) || view.projects.some((p) => can(p.id));
  const list = servers.filter((s) => !only || s.project_id === only || s.project_id === null);
  return (
    <div className="stack">
      <div className="row between team-bar">
        <p className="muted small org-p lib-help grow">{tr.flow.serverHelp}</p>
        <div className="row">
          {servers.length > 0 && <ProjectPick view={view} value={only} set={setOnly} all={tr.team.allProjects} />}
          {lead && <button type="button" className="primary" onClick={() => setEdit("new")}><IconPlus size={14} />{tr.flow.serverNew}</button>}
        </div>
      </div>
      <Failed text={here.error} />
      {servers.length === 0 && <div className="empty"><IconServer size={28} className="muted" /><h2>{tr.flow.serverEmpty}</h2><p className="muted">{lead ? tr.flow.serverEmptyLead : tr.flow.serverEmptyDev}</p></div>}
      {list.length > 0 && (
        <ul className="team-list">
          {list.map((s) => (
            <li key={s.id} className="flow-item">
              <div className="row between">
                <span className="grow">
                  <b>{s.name}</b> <span className={"tag" + (s.environment === "producao" ? " warn" : "")}>{placeName(s.environment)}</span>
                  <span className="flow-line small mono">{s.host}{s.port !== 22 && `:${s.port}`}</span>
                  <span className="flow-line muted small">
                    {s.project_id ? projectName(view, s.project_id) : tr.flow.wholeOrg}
                    {s.log_dirs.length > 0 && ` · ${tr.flow.logs} ${s.log_dirs.join(", ")}`}
                    {s.db_engine && ` · ${ENGINES[s.db_engine]} ${s.db_name}`}
                  </span>
                </span>
                <div className="row">
                  {here.data?.[s.id] !== undefined
                    ? <><span className="tag">{tr.flow.serverHere}</span><button type="button" onClick={openServers}>{tr.flow.serverOpen}</button></>
                    : <button type="button" onClick={() => setBring(s)}>{tr.flow.serverImport}</button>}
                  {can(s.project_id) && <button type="button" className="ghost" onClick={() => setEdit(s)}><IconEdit size={13} />{tr.common.edit}</button>}
                </div>
              </div>
            </li>
          ))}
        </ul>
      )}
      <p className="muted small org-p"><IconLock size={12} /> {tr.flow.serverNever}</p>
      {edit && <Form {...props} server={edit === "new" ? null : edit} can={can} close={() => setEdit(null)} />}
      {bring && <Import {...props} server={bring} close={(done) => { setBring(null); if (done) void here.load(); }} />}
    </div>
  );
}

function Import({ server: s, local, close }: Props & { server: TeamServer; close: (done?: boolean) => void }) {
  const [user, setUser] = useState("");
  const [keyPath, setKeyPath] = useState("");
  const [dbUser, setDbUser] = useState("");
  const { busy, error, run } = useWork();
  return (
    <Dialog title={tr.flow.serverImportTitle(s.name)} busy={busy} close={() => close()}>
      <div className="work-out">
        <dl className="org-facts small">
          <dt>{tr.flow.address}</dt><dd className="mono">{s.host}:{s.port}</dd>
          <dt>{tr.flow.environment}</dt><dd>{placeName(s.environment)}</dd>
          {s.log_dirs.length > 0 && <><dt>{tr.flow.logDirs}</dt><dd className="mono">{s.log_dirs.join(", ")}</dd></>}
          {s.db_engine && <><dt>{tr.flow.database}</dt><dd>{ENGINES[s.db_engine]} <span className="mono">{s.db_name}</span></dd></>}
        </dl>
      </div>
      <p className="small org-p">{tr.flow.serverCheck}</p>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void run(async () => { await flowApi.importServer({ id: s.id, user, keyPath, dbUser }); notify(tr.flow.serverImported, tr.flow.serverImportedText, "success"); close(true); }); }}>
        <div className="work-two">
          <label>{tr.flow.sshUser}<input required autoFocus className="mono" spellCheck={false} autoComplete="off" value={user} onChange={(e) => setUser(e.target.value)} /></label>
          <label>{tr.flow.sshKey}<input className="mono" spellCheck={false} autoComplete="off" placeholder="~/.ssh/id_ed25519" value={keyPath} onChange={(e) => setKeyPath(e.target.value)} /><span className="muted small">{tr.flow.sshKeyHint}</span></label>
          {s.db_engine && <label>{tr.flow.dbUser}<input className="mono" spellCheck={false} autoComplete="off" value={dbUser} onChange={(e) => setDbUser(e.target.value)} /><span className="muted small">{tr.flow.dbUserHint}</span></label>}
        </div>
        <div className="banner info small"><span className="grow">{tr.flow.serverSafe}{s.project_id && folderOf(local, s.project_id) !== null && ` ${tr.flow.serverLinks}`}</span></div>
        <Failed text={error} />
        <div className="row end">
          <button type="button" disabled={busy} onClick={() => close()}>{tr.common.cancel}</button>
          <button type="submit" className="primary" disabled={busy}>{tr.flow.serverImport}</button>
        </div>
      </form>
    </Dialog>
  );
}

function Form({ view, server, can, busy, attempt, close }: Props & { server: TeamServer | null; can: (project: string | null) => boolean; close: () => void }) {
  const [project, setProject] = useState<string | null>(server ? server.project_id : can(null) ? null : view.projects.find((p) => can(p.id))!.id);
  const [f, setF] = useState<Shared>(server ?? { name: "", host: "", port: 22, environment: "producao", log_dirs: [], db_engine: "", db_name: "" });
  const [dirs, setDirs] = useState(f.log_dirs.join("\n"));
  const [error, setError] = useState("");
  const done = (said: string) => (said ? setError(said) : close());
  const { name, host, port, environment, db_engine, db_name } = f;
  return (
    <Dialog title={server ? tr.flow.serverEdit : tr.flow.serverNew} busy={busy} close={close}>
      <form className="stack" onSubmit={(e) => { e.preventDefault(); void attempt({ kind: "save_server", server: server?.id ?? null, project, shared: { name, host, port, environment, log_dirs: dirs.split("\n").map((d) => d.trim()).filter(Boolean), db_engine, db_name: db_engine ? db_name : "" } }).then(done); }}>
        <div className="banner warning small"><IconLock size={14} /><span className="grow">{tr.flow.serverNever}</span></div>
        <div className="work-two">
          <label>{tr.common.name}<input required autoFocus maxLength={80} value={name} onChange={(e) => setF({ ...f, name: e.target.value })} /></label>
          <label>
            {tr.flow.whoSees}
            <select value={project ?? ""} onChange={(e) => setProject(e.target.value || null)}>
              {can(null) && <option value="">{tr.flow.wholeOrg}</option>}
              {view.projects.filter((p) => can(p.id)).map((p) => <option key={p.id} value={p.id}>{tr.flow.whoOf(p.name)}</option>)}
            </select>
          </label>
          <label>{tr.flow.address}<input required className="mono" spellCheck={false} maxLength={253} placeholder="app.example.com" value={host} onChange={(e) => setF({ ...f, host: e.target.value })} /></label>
          <label>{tr.flow.port}<input required type="number" min={1} max={65535} value={port || ""} onChange={(e) => setF({ ...f, port: Number(e.target.value) })} /></label>
          <label>
            {tr.flow.environment}
            <select value={environment} onChange={(e) => setF({ ...f, environment: e.target.value as ServerPlace })}>{PLACES.map((p) => <option key={p} value={p}>{placeName(p)}</option>)}</select>
          </label>
          <label>
            {tr.flow.database}
            <select value={db_engine} onChange={(e) => setF({ ...f, db_engine: e.target.value as Shared["db_engine"] })}>
              <option value="">{tr.common.none}</option>
              {Object.entries(ENGINES).map(([id, label]) => <option key={id} value={id}>{label}</option>)}
            </select>
          </label>
          {db_engine && <label>{tr.flow.dbName}<input required className="mono" spellCheck={false} maxLength={63} value={db_name} onChange={(e) => setF({ ...f, db_name: e.target.value })} /></label>}
        </div>
        <label>{tr.flow.logDirs}<textarea rows={3} className="mono" spellCheck={false} placeholder="/var/log/nginx" value={dirs} onChange={(e) => setDirs(e.target.value)} /><span className="muted small">{tr.flow.logDirsHint}</span></label>
        {server && <p className="muted small org-p">{tr.flow.serverEditHint}</p>}
        <Failed text={error} />
        <div className="row between">
          {server ? <button type="button" className="ghost danger-text" disabled={busy} onClick={() => window.confirm(tr.flow.serverDelete(server.name)) && void attempt({ kind: "delete_server", server: server.id }).then(done)}>{tr.common.delete}</button> : <span />}
          <div className="row"><button type="button" disabled={busy} onClick={close}>{tr.common.cancel}</button><button type="submit" className="primary" disabled={busy}>{tr.common.save}</button></div>
        </div>
      </form>
    </Dialog>
  );
}
