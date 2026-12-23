import { createRoot } from "react-dom/client";
import App from "./App";
import { loadLanguage, useLanguage } from "./i18n";
import "./styles.css";

/** Trocar o idioma redesenha a árvore inteira sem remontar: terminais e telas abertas continuam. */
function Root() {
  useLanguage();
  return <App />;
}

loadLanguage().catch(() => {});
createRoot(document.getElementById("root")!).render(<Root />);
