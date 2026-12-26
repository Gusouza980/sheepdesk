// A escolha do modelo, sempre em uma lista: um nome digitado errado só falharia depois de a IA começar.
import { useEffect, useState } from "react";
import { ai } from "./ai";
import { tr } from "./i18n";

export const ALIASES: Record<string, string> = { opus: "Opus", sonnet: "Sonnet", haiku: "Haiku", fable: "Fable" };

/** "claude-opus-4-8" vira "Opus 4.8". */
export function modelLabel(id: string): string {
  const match = id.match(/^claude-([a-z]+)-(\d+)(?:-(\d+))?$/);
  if (!match) return id;
  const [, family, major, minor] = match;
  return `${family[0].toUpperCase()}${family.slice(1)} ${major}${minor ? `.${minor}` : ""}`;
}

/** De onde vem a lista de cada ferramenta que abre no terminal. */
const PROVIDER_OF: Record<string, string> = { claude: "claude-cli", codex: "codex-cli", cursor: "cursor-cli" };
/** O Gemini CLI não informa os modelos: estes nomes são os que ele documenta e resolve sozinho. */
const GEMINI = ["auto", "pro", "flash", "flash-lite"];

const lists = new Map<string, Promise<string[]>>();
function listOf(provider: string) {
  const known = lists.get(provider);
  if (known) return known;
  const list = ai.models(provider);
  lists.set(provider, list);
  // Uma falha não fica guardada: a pessoa pode ter acabado de entrar na conta.
  list.then((l) => l.length || lists.delete(provider), () => lists.delete(provider));
  return list;
}

type Source = { agent: string; provider?: undefined } | { provider: string; agent?: undefined };

/** `known`: a lista que a tela já tem, usada se a do serviço não vier. */
export default function ModelSelect({ agent, provider, value, change, disabled, label, known = [] }: Source & { value: string; change: (model: string) => void; disabled?: boolean; label?: string; known?: string[] }) {
  const source = provider ?? (agent === "gemini" ? "" : PROVIDER_OF[agent!] ?? "");
  const [found, setFound] = useState<{ source: string; models: string[]; failed: boolean } | null>(null);
  useEffect(() => {
    let live = true;
    const set = (models: string[], failed: boolean) => live && setFound({ source, models, failed });
    if (!source) set(agent === "gemini" ? GEMINI : [], false);
    else listOf(source).then((models) => set(models.length ? models : known, !models.length && !known.length), () => set(known, !known.length));
    return () => void (live = false);
  }, [source, agent]);
  const ready = found?.source === source ? found : null;

  // Uma escolha guardada que a ferramenta não oferece mais volta ao padrão.
  useEffect(() => {
    if (value && ready?.models.length && !ready.models.includes(value)) change("");
  }, [ready, value]);

  const models = ready?.models ?? [];
  const aliases = models.filter((m) => m in ALIASES);
  const versions = models.filter((m) => !(m in ALIASES));
  return (
    <>
      <select aria-label={label} value={value} disabled={disabled} onChange={(e) => change(e.target.value)}>
        <option value="">{agent || provider?.endsWith("-cli") ? tr.aiSettings.toolDefault : tr.common.defaultModel}</option>
        {value && !models.includes(value) && <option value={value}>{modelLabel(value)}</option>}
        {aliases.length > 0 && (
          <optgroup label={tr.aiSettings.alwaysTheLatestVersion}>
            {aliases.map((m) => <option key={m} value={m}>{tr.aiSettings.latest(ALIASES[m])}</option>)}
          </optgroup>
        )}
        {versions.length > 0 && (
          <optgroup label={aliases.length ? tr.aiSettings.pinnedVersion : tr.aiSettings.models}>
            {versions.map((m) => <option key={m} value={m}>{modelLabel(m)}</option>)}
          </optgroup>
        )}
      </select>
      {!ready && <span className="muted small">{tr.aiSettings.loadingModels}</span>}
      {ready?.failed && <span className="muted small">{tr.aiSettings.noModelList}</span>}
    </>
  );
}
