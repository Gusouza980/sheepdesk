import { useState } from "react";
import { IconGlobe } from "./Icons";
import { saveLanguage, tr, useLanguage, type CommitLanguage, type LanguagePreference } from "./i18n";

/** Os nomes dos idiomas ficam sempre no próprio idioma, para quem abriu o app no errado. */
export const LANGUAGE_NAME = { "pt-BR": "Português", en: "English" } as const;

/** Idioma do app e das mensagens de commit. `changed` busca de novo o que veio do Rust. */
export default function LanguageSettings({ changed }: { changed: () => void }) {
  const info = useLanguage();
  const [error, setError] = useState("");

  const save = (preference: LanguagePreference, commit: CommitLanguage) => {
    setError("");
    saveLanguage(preference, commit).then(changed, (e) => setError(String(e)));
  };

  return (
    <section className="settings-section" id="language">
      <div className="section-head">
        <div className="section-title">
          <IconGlobe size={17} />
          <h2>{tr.system.language}</h2>
        </div>
      </div>
      <div className="card">
        <div className="language-fields">
          <label>
            {tr.system.appLanguage}
            <select value={info.preference} onChange={(e) => save(e.target.value as LanguagePreference, info.commit)}>
              <option value="system">{tr.system.followSystem}</option>
              <option value="pt-BR">{LANGUAGE_NAME["pt-BR"]}</option>
              <option value="en">{LANGUAGE_NAME.en}</option>
            </select>
          </label>
          <label>
            {tr.system.commitLanguage}
            <select value={info.commit} onChange={(e) => save(info.preference, e.target.value as CommitLanguage)}>
              <option value="app">{tr.system.sameAsApp}</option>
              <option value="pt-BR">{LANGUAGE_NAME["pt-BR"]}</option>
              <option value="en">{LANGUAGE_NAME.en}</option>
            </select>
          </label>
        </div>
        <div className="muted small">{tr.system.languageHint}</div>
        {error && <div role="alert" className="error small wrap">{error}</div>}
      </div>
    </section>
  );
}
