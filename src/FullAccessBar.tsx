import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { IconShield } from "./Icons";

type Live = { project: number; kind: string };
type Status = { full: boolean; full_until: number; live: Live[] };

/** "7 h 52 min" até o fim do Acesso total, a partir de segundos desde 1970. */
export function remaining(until: number, now = Date.now()): string {
  if (!until) return "sem prazo";
  const minutes = Math.max(0, Math.ceil((until * 1000 - now) / 60000));
  if (minutes < 60) return `desliga em ${minutes} min`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return `desliga em ${h} h${m ? ` ${m} min` : ""}`;
}

/** Faixa no topo da janela enquanto o Acesso total estiver ligado ou a IA trabalhar pelo celular. */
export default function FullAccessBar({ onOpen }: { onOpen: () => void }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [, setNow] = useState(0);
  const [stopping, setStopping] = useState(false);

  useEffect(() => {
    const load = () => void invoke<Status>("remote_status").then(setStatus, () => {});
    load();
    const timer = window.setInterval(() => {
      load();
      setNow(Date.now());
    }, 5000);
    return () => window.clearInterval(timer);
  }, []);

  if (!status || (!status.full && !status.live.length)) return null;

  async function stopAll() {
    setStopping(true);
    try {
      setStatus(await invoke<Status>("remote_stop_all"));
    } finally {
      setStopping(false);
    }
  }

  const work = status.live.length;
  return (
    <div className="full-bar" role="status">
      <IconShield size={15} />
      <span className="grow">
        <b>Acesso total {status.full ? "ligado" : "desligado"}</b>
        {status.full && ` · ${remaining(status.full_until)}`}
        {work > 0 && ` · ${work} ${work === 1 ? "trabalho" : "trabalhos"} da IA em andamento`}
      </span>
      <button type="button" className="ghost" onClick={onOpen}>
        Ajustes
      </button>
      <button type="button" className="stop" disabled={stopping} onClick={() => void stopAll()}>
        {stopping ? "Parando..." : "Parar tudo"}
      </button>
    </div>
  );
}
