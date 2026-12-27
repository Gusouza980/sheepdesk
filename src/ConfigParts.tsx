// Peças das Configurações da equipe usadas ao publicar, liberar e puxar.
import { runsText } from "./configs";
import { tr } from "./i18n";

export function Code({ code }: { code: string }) {
  return <code className="cfg-code">{code}</code>;
}

/** O código que duas pessoas comparam por fora do app. */
export function CodeCheck({ code, text }: { code: string; text: string }) {
  return (
    <>
      <p className="org-p">{text}</p>
      <Code code={code} />
      <p className="muted small org-p">{tr.configs.compareWhy}</p>
    </>
  );
}

export function Runs({ runs }: { runs: string[] }) {
  return runs.length ? <span className="tag warn" title={runsText(runs)}>{tr.configs.runs}</span> : null;
}
