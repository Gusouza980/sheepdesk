/**
 * Textos do Rust que a tela precisa reconhecer, nos dois idiomas: a mensagem pode ter sido gerada
 * antes de o idioma mudar. Mantenha igual aos `msg!` de src-tauri.
 */
export const BACKEND_TEXT = {
  /** envfile.rs, CHANGED */
  fileChanged: ["O arquivo mudou fora do SheepDesk.", "The file changed outside SheepDesk."],
  /** compose_run.rs, CANCELLED */
  composeCanceled: ["Operação cancelada", "Operation canceled"],
  /** ai.rs, CANCELLED */
  aiCanceled: ["Cancelado.", "Canceled."],
  /** ssh.rs, DETAIL */
  technicalDetail: ["\n\nDetalhe técnico: ", "\n\nTechnical detail: "],
  /** sqlguard.rs e redação de segredos: marcas dentro das células */
  masked: ["[mascarado]", "[oculto]", "[masked]", "[hidden]", "[e-mail mascarado]", "[masked email]"],
} as const;

export const isBackendMessage = (error: unknown, name: keyof typeof BACKEND_TEXT) =>
  (BACKEND_TEXT[name] as readonly string[]).includes(String(error));
