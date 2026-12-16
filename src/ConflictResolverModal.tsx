// Modal de resolução assistida de conflitos Git (ours vs theirs, edição por bloco, prévia final e sugestão com IA).
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import { IconAlert, IconCheck, IconColumns, IconEdit, IconGitBranch, IconRefresh, IconSparkles, IconX } from "./Icons";

export type ConflictHunk = {
  index: number;
  ours_label: string;
  ours: string;
  theirs_label: string;
  theirs: string;
  start_line: number;
  end_line: number;
};

export type ConflictFile = {
  path: string;
  hunks: ConflictHunk[];
  raw: string;
};

type Props = {
  projectId: number;
  filePath: string;
  branch: string;
  close: () => void;
  resolved: () => void;
  openSettings: () => void;
};

type HunkChoice = "ours" | "theirs" | "both" | "ai" | "custom";

type HunkResolution = {
  choice: HunkChoice;
  content: string;
};

type MarkerBlock = {
  startIdx: number;
  endIdx: number;
};

function findConflictBlocks(lines: string[]): MarkerBlock[] {
  const blocks: MarkerBlock[] = [];
  let startIdx: number | null = null;
  let sawSeparator = false;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (line.startsWith("<<<<<<<")) {
      startIdx = i;
      sawSeparator = false;
    } else if (startIdx !== null && line.startsWith("=======")) {
      sawSeparator = true;
    } else if (startIdx !== null && sawSeparator && line.startsWith(">>>>>>>")) {
      blocks.push({ startIdx, endIdx: i });
      startIdx = null;
      sawSeparator = false;
    }
  }

  return blocks;
}

function resolveHunkBlockRange(lines: string[], hunk: ConflictHunk): MarkerBlock | null {
  if (lines.length === 0) return null;

  // Tenta interpretar start_line / end_line como 1-indexed inclusivo primeiro, depois 0-indexed.
  const oneStart = hunk.start_line - 1;
  const oneEnd = hunk.end_line - 1;
  if (
    oneStart >= 0 &&
    oneStart < lines.length &&
    oneEnd >= oneStart &&
    oneEnd < lines.length &&
    lines[oneStart].startsWith("<<<<<<<")
  ) {
    return { startIdx: oneStart, endIdx: oneEnd };
  }

  const zeroStart = hunk.start_line;
  const zeroEnd = hunk.end_line;
  if (
    zeroStart >= 0 &&
    zeroStart < lines.length &&
    zeroEnd >= zeroStart &&
    zeroEnd < lines.length &&
    lines[zeroStart].startsWith("<<<<<<<")
  ) {
    return { startIdx: zeroStart, endIdx: zeroEnd };
  }

  // Fallback seguro por proximidade se os marcadores não estiverem no início exato.
  const clampedStart = Math.max(0, Math.min(lines.length - 1, oneStart >= 0 ? oneStart : 0));
  const clampedEnd = Math.max(clampedStart, Math.min(lines.length - 1, oneEnd >= clampedStart ? oneEnd : clampedStart));
  return { startIdx: clampedStart, endIdx: clampedEnd };
}

function reconstructFile(
  raw: string,
  hunks: ConflictHunk[],
  resolutions: Record<number, HunkResolution>,
): string {
  const eol = raw.includes("\r\n") ? "\r\n" : "\n";
  const lines = raw.split(/\r?\n/);
  const orderedHunks = [...hunks].sort((a, b) => a.index - b.index);
  const markerBlocks = findConflictBlocks(lines);

  const blockByStart = new Map<number, { endIdx: number; hunkIndex: number }>();

  if (markerBlocks.length === orderedHunks.length && markerBlocks.length > 0) {
    for (let i = 0; i < orderedHunks.length; i++) {
      blockByStart.set(markerBlocks[i].startIdx, {
        endIdx: markerBlocks[i].endIdx,
        hunkIndex: orderedHunks[i].index,
      });
    }
  } else {
    for (const hunk of orderedHunks) {
      const range = resolveHunkBlockRange(lines, hunk);
      if (range && !blockByStart.has(range.startIdx)) {
        blockByStart.set(range.startIdx, {
          endIdx: range.endIdx,
          hunkIndex: hunk.index,
        });
      }
    }
  }

  const out: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const block = blockByStart.get(i);
    if (block) {
      const res = resolutions[block.hunkIndex];
      if (res !== undefined) {
        if (res.content !== "") {
          out.push(...res.content.split(/\r?\n/));
        }
        i = block.endIdx;
        continue;
      }
    }
    out.push(lines[i]);
  }

  return out.join(eol);
}

function combineBothSides(ours: string, theirs: string, eol: string): string {
  if (!ours) return theirs;
  if (!theirs) return ours;
  return `${ours.replace(/\r?\n$/, "")}${eol}${theirs.replace(/^\r?\n/, "")}`;
}

function hasRemainingConflictMarkers(content: string, allHunksChosen: boolean): boolean {
  if (/^(<{7}(?:\s|$)|>{7}(?:\s|$))/m.test(content)) return true;
  if (!allHunksChosen && /^={7}$/m.test(content)) return true;
  return false;
}

function choiceLabel(choice: HunkChoice): string {
  switch (choice) {
    case "ours":
      return "Atual (ours)";
    case "theirs":
      return "Recebida (theirs)";
    case "both":
      return "Ambas";
    case "ai":
      return "Sugestão IA";
    case "custom":
      return "Editado";
  }
}

function isAiConfigError(message: string): boolean {
  return /chave|key|api[_ -]?key|provedor|provider|configur|token|auth|login|modelo|model|ia\b/i.test(message);
}

export default function ConflictResolverModal({
  projectId,
  filePath,
  branch,
  close,
  resolved,
  openSettings,
}: Props) {
  const [conflictFile, setConflictFile] = useState<ConflictFile | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");

  const [resolutions, setResolutions] = useState<Record<number, HunkResolution>>({});
  const [aiDrafts, setAiDrafts] = useState<Record<number, string>>({});
  const [aiLoading, setAiLoading] = useState<Record<number, boolean>>({});
  const [aiErrors, setAiErrors] = useState<Record<number, string>>({});

  const [showFullPreview, setShowFullPreview] = useState(false);
  const [manualContent, setManualContent] = useState<string | null>(null);

  const loadConflict = useCallback(async () => {
    setLoading(true);
    setLoadError("");
    setSaveError("");
    setResolutions({});
    setAiDrafts({});
    setAiLoading({});
    setAiErrors({});
    setManualContent(null);
    try {
      const data = await invoke<ConflictFile>("git_read_conflict", {
        id: projectId,
        path: filePath,
      });
      setConflictFile(data);
    } catch (e) {
      setConflictFile(null);
      setLoadError(String(e));
    }
    setLoading(false);
  }, [projectId, filePath]);

  useEffect(() => {
    void loadConflict();
  }, [loadConflict]);

  useEffect(() => {
    function onKeyDown(e: KeyboardEvent) {
      if (e.key === "Escape" && !saving) {
        e.preventDefault();
        close();
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [saving, close]);

  const eol = useMemo(() => (conflictFile?.raw.includes("\r\n") ? "\r\n" : "\n"), [conflictFile]);

  const reconstructedContent = useMemo(() => {
    if (!conflictFile) return "";
    return reconstructFile(conflictFile.raw, conflictFile.hunks, resolutions);
  }, [conflictFile, resolutions]);

  const mergedContent = manualContent !== null ? manualContent : reconstructedContent;

  const hunks = conflictFile?.hunks ?? [];
  const resolvedCount = useMemo(
    () => hunks.filter((h) => resolutions[h.index] !== undefined).length,
    [hunks, resolutions],
  );
  const allHunksChosen = hunks.length > 0 ? resolvedCount === hunks.length : true;
  const markersRemaining = useMemo(
    () => hasRemainingConflictMarkers(mergedContent, allHunksChosen),
    [mergedContent, allHunksChosen],
  );

  const canSave =
    !loading &&
    !saving &&
    conflictFile !== null &&
    (allHunksChosen || !markersRemaining) &&
    !markersRemaining;

  function applyHunkChoice(hunkIndex: number, choice: HunkChoice, content: string) {
    setManualContent(null);
    setSaveError("");
    setResolutions((prev) => ({
      ...prev,
      [hunkIndex]: { choice, content },
    }));
  }

  function clearHunkChoice(hunkIndex: number) {
    setManualContent(null);
    setSaveError("");
    setResolutions((prev) => {
      const next = { ...prev };
      delete next[hunkIndex];
      return next;
    });
  }

  async function suggestWithAi(hunk: ConflictHunk) {
    if (aiLoading[hunk.index]) return;
    setAiLoading((prev) => ({ ...prev, [hunk.index]: true }));
    setAiErrors((prev) => {
      const next = { ...prev };
      delete next[hunk.index];
      return next;
    });
    try {
      const suggestion = await invoke<string>("ai_resolve_conflict", {
        id: projectId,
        path: filePath,
        ours: hunk.ours,
        theirs: hunk.theirs,
        context: filePath,
      });
      setAiDrafts((prev) => ({
        ...prev,
        [hunk.index]: suggestion.replace(/\r?\n$/, ""),
      }));
    } catch (e) {
      setAiErrors((prev) => ({ ...prev, [hunk.index]: String(e) }));
    }
    setAiLoading((prev) => ({ ...prev, [hunk.index]: false }));
  }

  async function saveResolved() {
    if (!canSave) return;
    setSaving(true);
    setSaveError("");
    try {
      await invoke("git_resolve_conflict", {
        id: projectId,
        path: filePath,
        content: mergedContent,
      });
      resolved();
      close();
    } catch (e) {
      setSaveError(String(e));
      setSaving(false);
    }
  }

  return (
    <div className="overlay" onClick={() => !saving && close()}>
      <div
        className="modal wide conflict-modal"
        role="dialog"
        aria-modal="true"
        aria-label={`Resolver conflitos em ${filePath}`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="row wrap">
          <IconColumns size={18} className="ok" />
          <div className="grow">
            <h2>Resolver conflito de merge</h2>
            <div className="row wrap small muted">
              <span className="mono">{filePath}</span>
              {branch && (
                <span className="tag">
                  <IconGitBranch size={11} />
                  {branch}
                </span>
              )}
            </div>
          </div>
          {conflictFile && (
            <span className={`pill ${allHunksChosen && !markersRemaining ? "ok-pill" : "stale"}`}>
              {resolvedCount} de {hunks.length} {hunks.length === 1 ? "bloco" : "blocos"} resolvidos
            </span>
          )}
          <button
            type="button"
            className="ghost icon-btn"
            onClick={() => !saving && close()}
            disabled={saving}
            aria-label="Fechar modal"
          >
            <IconX size={16} />
          </button>
        </div>

        {loading && (
          <div className="banner info" role="status">
            <div className="grow">
              Carregando blocos de conflito...
              <progress />
            </div>
          </div>
        )}

        {loadError && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{loadError}</pre>
            <button type="button" onClick={() => void loadConflict()}>
              <IconRefresh size={14} />
              Tentar novamente
            </button>
          </div>
        )}

        {!loading && conflictFile && (
          <>
            {hunks.length === 0 ? (
              <div className="banner warning" role="status">
                <IconAlert size={16} />
                <div className="grow small">
                  Nenhum marcador padrão de conflito foi detectado. Você pode revisar e editar o arquivo completo abaixo antes de marcar como resolvido.
                </div>
              </div>
            ) : (
              <div className="conflict-hunks-list">
                {hunks.map((hunk, pos) => {
                  const res = resolutions[hunk.index];
                  const isAiBusy = Boolean(aiLoading[hunk.index]);
                  const aiErr = aiErrors[hunk.index];
                  const aiDraft = aiDrafts[hunk.index];

                  return (
                    <div
                      key={hunk.index}
                      className={`card conflict-hunk${res ? " is-resolved" : ""}`}
                    >
                      <div className="row wrap">
                        <strong className="small">
                          Bloco #{pos + 1}
                        </strong>
                        <span className="tag mono">
                          Linhas {hunk.start_line}–{hunk.end_line}
                        </span>
                        <span className={`pill ${res ? "ok-pill" : "stale"}`}>
                          {res ? choiceLabel(res.choice) : "Pendente"}
                        </span>
                        <span className="grow" />
                        {res && (
                          <button
                            type="button"
                            className="ghost small"
                            disabled={saving}
                            onClick={() => clearHunkChoice(hunk.index)}
                          >
                            Limpar escolha
                          </button>
                        )}
                      </div>

                      <div className="conflict-sides">
                        <div className="conflict-side conflict-side-ours">
                          <div className="row wrap conflict-side-head">
                            <span className="small">
                              <strong>Atual (ours)</strong>
                            </span>
                            <span className="tag mono">
                              {hunk.ours_label || branch || "HEAD"}
                            </span>
                          </div>
                          <pre className="mono conflict-code">
                            {hunk.ours || "(bloco vazio)"}
                          </pre>
                        </div>

                        <div className="conflict-side conflict-side-theirs">
                          <div className="row wrap conflict-side-head">
                            <span className="small">
                              <strong>Recebida (theirs)</strong>
                            </span>
                            <span className="tag mono">
                              {hunk.theirs_label || "incoming"}
                            </span>
                          </div>
                          <pre className="mono conflict-code">
                            {hunk.theirs || "(bloco vazio)"}
                          </pre>
                        </div>
                      </div>

                      <div className="row wrap conflict-hunk-actions">
                        <button
                          type="button"
                          className={res?.choice === "ours" ? "start" : ""}
                          disabled={saving}
                          onClick={() => applyHunkChoice(hunk.index, "ours", hunk.ours)}
                        >
                          Aceitar atual
                        </button>
                        <button
                          type="button"
                          className={res?.choice === "theirs" ? "start" : ""}
                          disabled={saving}
                          onClick={() => applyHunkChoice(hunk.index, "theirs", hunk.theirs)}
                        >
                          Aceitar recebida
                        </button>
                        <button
                          type="button"
                          className={res?.choice === "both" ? "start" : ""}
                          disabled={saving}
                          onClick={() =>
                            applyHunkChoice(
                              hunk.index,
                              "both",
                              combineBothSides(hunk.ours, hunk.theirs, eol),
                            )
                          }
                        >
                          Aceitar ambas
                        </button>
                        <button
                          type="button"
                          className="primary"
                          disabled={saving || isAiBusy}
                          onClick={() => void suggestWithAi(hunk)}
                        >
                          <IconSparkles size={14} />
                          {isAiBusy ? "Gerando sugestão..." : "✦ Sugerir merge com IA"}
                        </button>
                      </div>

                      {aiErr && (
                        <div className="banner danger" role="alert">
                          <IconAlert size={16} />
                          <pre className="grow">{aiErr}</pre>
                          {isAiConfigError(aiErr) && (
                            <button
                              type="button"
                              onClick={() => {
                                close();
                                openSettings();
                              }}
                            >
                              Configurar IA
                            </button>
                          )}
                        </div>
                      )}

                      {aiDraft !== undefined && (
                        <div className="conflict-ai-box">
                          <div className="row wrap">
                            <IconSparkles size={14} className="ok" />
                            <span className="small grow">
                              <strong>Sugestão de merge da IA</strong> (edite antes de aceitar se desejar)
                            </span>
                            <button
                              type="button"
                              className="ghost small"
                              onClick={() =>
                                setAiDrafts((prev) => {
                                  const next = { ...prev };
                                  delete next[hunk.index];
                                  return next;
                                })
                              }
                            >
                              Descartar
                            </button>
                            <button
                              type="button"
                              className="start small"
                              onClick={() => applyHunkChoice(hunk.index, "ai", aiDraft)}
                            >
                              <IconCheck size={13} />
                              Aceitar sugestão
                            </button>
                          </div>
                          <textarea
                            className="mono conflict-hunk-editor"
                            rows={Math.min(12, Math.max(3, aiDraft.split(/\r?\n/).length))}
                            spellCheck={false}
                            aria-label={`Sugestão da IA para bloco ${pos + 1}`}
                            value={aiDraft}
                            onChange={(e) =>
                              setAiDrafts((prev) => ({
                                ...prev,
                                [hunk.index]: e.target.value,
                              }))
                            }
                          />
                        </div>
                      )}

                      <div className="conflict-result-editor">
                        <div className="row wrap">
                          <IconEdit size={13} className="muted" />
                          <span className="small muted grow">
                            {res
                              ? "Resultado escolhido para este bloco (editável):"
                              : "Ou edite manualmente o resultado deste bloco:"}
                          </span>
                        </div>
                        <textarea
                          className="mono conflict-hunk-editor"
                          rows={Math.min(
                            14,
                            Math.max(
                              3,
                              (res ? res.content : "").split(/\r?\n/).length,
                            ),
                          )}
                          spellCheck={false}
                          disabled={saving}
                          aria-label={`Resultado do bloco ${pos + 1}`}
                          placeholder="Escolha uma das opções acima ou digite aqui a resolução deste bloco..."
                          value={res ? res.content : ""}
                          onChange={(e) =>
                            applyHunkChoice(hunk.index, "custom", e.target.value)
                          }
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}

            {/* Prévia final e edição manual direta */}
            <div className="card conflict-preview-card">
              <div className="row wrap">
                <button
                  type="button"
                  className="ghost grow"
                  onClick={() => setShowFullPreview((v) => !v)}
                  aria-expanded={showFullPreview}
                >
                  <IconEdit size={14} />
                  <span>
                    {showFullPreview || hunks.length === 0
                      ? "Ocultar prévia completa do arquivo"
                      : "Prévia final e edição manual do arquivo"}
                  </span>
                </button>
                {manualContent !== null && (
                  <button
                    type="button"
                    className="ghost small"
                    onClick={() => setManualContent(null)}
                  >
                    Sincronizar com blocos
                  </button>
                )}
              </div>

              {(showFullPreview || hunks.length === 0) && (
                <textarea
                  className="mono conflict-preview-editor"
                  rows={14}
                  spellCheck={false}
                  disabled={saving}
                  aria-label="Prévia completa do arquivo resolvido"
                  value={mergedContent}
                  onChange={(e) => setManualContent(e.target.value)}
                />
              )}
            </div>
          </>
        )}

        {markersRemaining && conflictFile && !loading && (
          <div className="banner warning" role="status">
            <IconAlert size={16} />
            <span className="small grow">
              Ainda existem blocos pendentes ou marcadores de conflito (<code>&lt;&lt;&lt;&lt;&lt;&lt;&lt;</code> / <code>&gt;&gt;&gt;&gt;&gt;&gt;&gt;</code>) no arquivo final.
            </span>
          </div>
        )}

        {saveError && (
          <div className="banner danger" role="alert">
            <IconAlert size={16} />
            <pre className="grow">{saveError}</pre>
          </div>
        )}

        <div className="row wrap end">
          <button type="button" disabled={saving} onClick={close}>
            Cancelar
          </button>
          <button
            type="button"
            className="primary"
            disabled={!canSave}
            onClick={() => void saveResolved()}
          >
            <IconCheck size={14} />
            {saving ? "Salvando..." : "Salvar e marcar como resolvido (git add)"}
          </button>
        </div>
      </div>
    </div>
  );
}
