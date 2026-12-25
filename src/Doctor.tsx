// Diagnóstico do ambiente: mostra o que o app encontrou e como resolver. Não instala nem corrige nada.
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useCallback, useEffect, useRef, useState } from "react";
import { AI_INSTALL } from "./ai";
import { IconAlert, IconCheck, IconCopy, IconExternalLink, IconRefresh, IconShield, IconSun } from "./Icons";
import { language, tr } from "./i18n";

type Item = { id: string; group: "base" | "accounts" | "ai"; name: string };
export type Check = { id: string; state: "ok" | "optional" | "attention"; text: string; fix: string; command: string; link: string; detail: string };

/** Onde, em Configurações, se resolve cada item. */
const PLACE: Record<string, string> = {
  github: "github",
  enterprise: "github",
  gitlab: "gitlab",
  "claude-cli": "ai-accounts",
  "codex-cli": "ai-accounts",
  "cursor-cli": "ai-accounts",
};

const failure = (id: string, e: unknown): Check => ({ id, state: "attention", text: String(e), fix: "", command: "", link: "", detail: "" });

type Props = {
  /** Alguém pediu o diagnóstico: abre já verificando. */
  asked: boolean;
  goTo: (section: string) => void;
  openWelcome: () => void;
};

export default function Doctor({ asked, goTo, openWelcome }: Props) {
  const [open, setOpen] = useState(asked);
  const [items, setItems] = useState<Item[]>([]);
  const [checks, setChecks] = useState<Record<string, Check>>({});
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const round = useRef(0);

  useEffect(() => {
    if (asked) setOpen(true);
  }, [asked]);

  const run = useCallback(async () => {
    const mine = ++round.current;
    setChecks({});
    setError("");
    setCopied(false);
    try {
      const list = await invoke<Item[]>("doctor_items");
      if (mine !== round.current) return;
      setItems(list);
      // Cada item aparece quando fica pronto: um lento não segura os outros.
      for (const { id } of list) {
        void invoke<Check>("doctor_check", { id })
          .catch((e) => failure(id, e))
          .then((check) => mine === round.current && setChecks((c) => ({ ...c, [id]: check })));
      }
    } catch (e) {
      if (mine === round.current) setError(String(e));
    }
  }, []);
  useEffect(() => {
    if (open) void run();
    return () => void round.current++;
  }, [open, run, language()]);

  const done = items.length > 0 && items.every((i) => checks[i.id]);
  const problems = Object.values(checks).filter((c) => c.state === "attention").length;

  async function copy() {
    setError("");
    try {
      await navigator.clipboard.writeText(await invoke<string>("doctor_report", { checks: Object.values(checks) }));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 2500);
    } catch (e) {
      setError(String(e));
    }
  }

  const groups: [Item["group"], string][] = [["base", tr.start.groupBase], ["accounts", tr.start.groupAccounts], ["ai", tr.start.groupAi]];

  return (
    <section className="settings-section" id="doctor" tabIndex={-1} aria-label={tr.start.doctor}>
      <div className="section-head">
        <div className="section-title">
          <IconShield size={17} />
          <h2>{tr.start.doctor}</h2>
        </div>
        <button type="button" className="ghost" onClick={openWelcome}>
          <IconSun size={14} />
          {tr.start.reviewWelcome}
        </button>
      </div>
      <div className="card">
        <div className="row doctor-head">
          <div className="grow">
            <strong role="status">
              {!open ? tr.start.doctorIdle : !done ? tr.start.doctorRunning(Object.keys(checks).length, items.length) : problems ? tr.start.doctorProblems(problems) : tr.start.doctorFine}
            </strong>
            <div className="muted small">{tr.start.doctorText}</div>
          </div>
          {open && (
            <button type="button" disabled={!done} title={tr.start.copyReportHint} onClick={() => void copy()}>
              {copied ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
              {copied ? tr.common.copied : tr.start.copyReport}
            </button>
          )}
          <button type="button" className={open ? "" : "primary"} disabled={open && !done && !error} onClick={() => (open ? void run() : setOpen(true))}>
            <IconRefresh size={14} />
            {open ? tr.start.checkAgain : tr.start.checkNow}
          </button>
        </div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
        {open &&
          groups.map(([group, title]) => {
            const rows = items.filter((i) => i.group === group);
            return rows.length > 0 && (
              <div key={group} className="doctor-group">
                <h3>{title}</h3>
                <ul>{rows.map((i) => <Row key={i.id} item={i} check={checks[i.id]} goTo={goTo} />)}</ul>
              </div>
            );
          })}
      </div>
    </section>
  );
}

function Row({ item, check, goTo }: { item: Item; check?: Check; goTo: (section: string) => void }) {
  const install = AI_INSTALL[item.id]?.[navigator.userAgent.includes("Windows") ? "windows" : "linux"];
  // O Rust diz que a IA falta; o comando de cada uma é o mesmo dos cartões de login.
  const command = check?.command || (check?.state === "optional" ? install : "") || "";
  const place = check && check.state !== "ok" && !command ? PLACE[item.id] : undefined;
  const label = !check ? tr.common.checking2 : { ok: tr.start.stateOk, optional: tr.start.stateOptional, attention: tr.start.stateAttention }[check.state];
  const how = check?.fix && (
    <>
      <p className="small">{check.fix}</p>
      {command && <Command text={command} />}
      {(check.link || place) && (
        <div className="row">
          {place && <button type="button" onClick={() => goTo(place)}>{tr.start.setUp}</button>}
          {check.link && (
            <button type="button" className="link small" onClick={() => void openUrl(check.link)}>
              {tr.start.openGuide} <IconExternalLink size={12} />
            </button>
          )}
        </div>
      )}
    </>
  );
  return (
    <li className={"doctor-row is-" + (check?.state ?? "wait")}>
      <span className="doctor-icon" aria-hidden="true">
        {!check ? <span className="spinner" /> : check.state === "ok" ? <IconCheck size={15} /> : check.state === "attention" ? <IconAlert size={15} /> : <span className="dot none" />}
      </span>
      <div className="doctor-what">
        <div className="doctor-line">
          <strong>{item.name}</strong>
          {check && <span className="small muted wrap">{check.text}</span>}
          <span className="doctor-state small">{label}</span>
        </div>
        {/* O que falta e é opcional não ocupa a tela: fica a um clique. */}
        {how && (check?.state === "optional" ? <details><summary className="small muted">{tr.start.showHow}</summary>{how}</details> : how)}
        {check?.detail && <code className="doctor-detail">{check.detail}</code>}
      </div>
    </li>
  );
}

export function Command({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="doctor-command">
      <code className="command">{text}</code>
      <button
        type="button"
        className="ghost icon-btn"
        title={copied ? tr.common.copied : tr.start.copyCommand}
        aria-label={copied ? tr.common.copied : tr.start.copyCommand}
        onClick={() =>
          void navigator.clipboard.writeText(text).then(() => {
            setCopied(true);
            window.setTimeout(() => setCopied(false), 1800);
          }, () => {})
        }
      >
        {copied ? <IconCheck size={14} className="ok" /> : <IconCopy size={14} />}
      </button>
    </div>
  );
}
