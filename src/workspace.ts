import { tr } from "./i18n";

/** Nome gravado no banco para o workspace padrão. Só o rótulo na tela muda com o idioma. */
export const DEFAULT_WORKSPACE = "Pessoal";

export const workspaceLabel = (name = DEFAULT_WORKSPACE) => (name === DEFAULT_WORKSPACE ? tr.app.personal : name);
