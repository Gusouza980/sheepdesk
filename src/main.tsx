import { lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";
import { loadLanguage, useLanguage } from "./i18n";
import "./styles.css";

// As janelinhas de anotar e de voz são a mesma página: cada uma só carrega o que usa, para abrir rápido.
const Screen = location.hash === "#nota" ? lazy(() => import("./QuickNote")) : location.hash === "#voz" ? lazy(() => import("./VoiceWindow")) : lazy(() => import("./App"));

/** Trocar o idioma redesenha a árvore inteira sem remontar: terminais e telas abertas continuam. */
function Root() {
  useLanguage();
  return <Suspense fallback={null}><Screen /></Suspense>;
}

loadLanguage().catch(() => {});
createRoot(document.getElementById("root")!).render(<Root />);
