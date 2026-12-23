//! O idioma do que o Rust mostra ou gera: português do Brasil ou inglês.
//!
//! Os dois textos ficam lado a lado, e faltar um é erro de compilação:
//! - `ts!("pt", "en")` devolve `&'static str`;
//! - `tr!("pt {x}", "en {x}", ...)` formata como `format!` e devolve `String`;
//! - `msg!("pt", "en")` é para `const` e para textos que o código compara (`Msg`);
//! - `trc!` é o `tr!` no idioma das mensagens de commit;
//! - `pt!("...")` marca o que fica em português de propósito (instruções à IA, texto de máquina).
//!
//! O idioma é um só no processo. Textos gravados (banco, registro, celular) ficam no idioma de
//! quando foram escritos: só se guarda como valor o que é identificador, nunca uma frase daqui.

macro_rules! ts {
    ($pt:literal, $en:literal $(,)?) => {
        $crate::i18n::pick($crate::i18n::lang(), $pt, $en)
    };
}

macro_rules! tr {
    ($pt:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::lang() == $crate::i18n::Lang::En {
            format!($en $(, $($arg)*)?)
        } else {
            format!($pt $(, $($arg)*)?)
        }
    };
}

macro_rules! trc {
    ($pt:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::i18n::commit_lang() == $crate::i18n::Lang::En {
            format!($en $(, $($arg)*)?)
        } else {
            format!($pt $(, $($arg)*)?)
        }
    };
}

macro_rules! msg {
    ($pt:expr, $en:expr $(,)?) => {
        $crate::i18n::Msg { pt: $pt, en: $en }
    };
}

/// Fica em português de propósito.
macro_rules! pt {
    ($text:literal) => {
        $text
    };
}

use crate::{blocking, App};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use tauri::State;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Lang {
    Pt = 0,
    En = 1,
}

impl Lang {
    fn from_u8(n: u8) -> Lang {
        if n == Lang::En as u8 { Lang::En } else { Lang::Pt }
    }

    /// Do código do sistema ("pt_BR.UTF-8", "pt-PT", "en_US"...): pt* é português, o resto é inglês.
    fn of_locale(code: &str) -> Lang {
        let primary = code.trim().split(['_', '-', '.', '@', ':']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("pt") || primary.eq_ignore_ascii_case("portuguese") { Lang::Pt } else { Lang::En }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Pt => "pt-BR",
            Lang::En => "en",
        }
    }
}

// O padrão é português: é o que vale nos testes, que não leem as configurações.
static CURRENT: AtomicU8 = AtomicU8::new(Lang::Pt as u8);
static COMMIT: AtomicU8 = AtomicU8::new(Lang::Pt as u8);
/// O usuário escolheu um idioma para os commits (em vez de seguir o app).
static COMMIT_CHOSEN: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    /// Troca de idioma de um teste: vale só na thread dele, para não atingir os outros.
    static FORCED: std::cell::Cell<Option<(Lang, Lang)>> = const { std::cell::Cell::new(None) };
}

/// Roda `f` em outro idioma (app e commit), só nesta thread.
#[cfg(test)]
pub fn with<T>(lang: Lang, commit: Lang, f: impl FnOnce() -> T) -> T {
    struct Back(Option<(Lang, Lang)>);
    impl Drop for Back {
        fn drop(&mut self) {
            FORCED.with(|c| c.set(self.0));
        }
    }
    let _back = Back(FORCED.with(|c| c.replace(Some((lang, commit)))));
    f()
}

/// O idioma atual do app.
pub fn lang() -> Lang {
    #[cfg(test)]
    if let Some((l, _)) = FORCED.with(|c| c.get()) {
        return l;
    }
    Lang::from_u8(CURRENT.load(Ordering::Relaxed))
}

/// O idioma das mensagens de commit.
pub fn commit_lang() -> Lang {
    #[cfg(test)]
    if let Some((_, l)) = FORCED.with(|c| c.get()) {
        return l;
    }
    Lang::from_u8(COMMIT.load(Ordering::Relaxed))
}

pub fn pick(lang: Lang, pt: &'static str, en: &'static str) -> &'static str {
    if lang == Lang::En { en } else { pt }
}

/// Um texto nos dois idiomas. Usado como `&str`, é o do idioma atual; comparado, vale qualquer um
/// dos dois (o idioma pode ter mudado entre gerar a mensagem e conferi-la).
#[derive(Clone, Copy, Debug)]
#[derive(Default)]
pub struct Msg {
    pub pt: &'static str,
    pub en: &'static str,
}

impl Msg {
    pub fn get(self) -> &'static str {
        pick(lang(), self.pt, self.en)
    }

    pub fn starts(self, text: &str) -> bool {
        text.starts_with(self.pt) || text.starts_with(self.en)
    }

    /// O que vem antes e depois deste texto, em qualquer idioma.
    pub fn split(self, text: &str) -> Option<(&str, &str)> {
        text.split_once(self.pt).or_else(|| text.split_once(self.en))
    }

    pub fn is_either(self, text: &str) -> bool {
        text.trim() == self.pt.trim() || text.trim() == self.en.trim()
    }
}

impl std::ops::Deref for Msg {
    type Target = str;
    fn deref(&self) -> &str {
        self.get()
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.get())
    }
}

impl From<Msg> for String {
    fn from(m: Msg) -> String {
        m.get().to_string()
    }
}

impl PartialEq<Msg> for String {
    fn eq(&self, m: &Msg) -> bool {
        self == m.pt || self == m.en
    }
}

impl PartialEq<Msg> for str {
    fn eq(&self, m: &Msg) -> bool {
        self == m.pt || self == m.en
    }
}

/// Ordem para a IA responder no idioma atual, para o fim das instruções que o usuário pode editar
/// ou que estão em outro idioma.
pub fn reply_note() -> &'static str {
    ts!(
        "Escreva a resposta em português do Brasil, mesmo que as instruções ou os dados estejam em outro idioma.",
        "Write the answer in English, even if the instructions or the data are in another language."
    )
}

/// O mesmo, quando as instruções são todas do usuário: se ele pediu outro idioma, vale o pedido.
pub fn reply_note_unless_told() -> &'static str {
    ts!(
        "Escreva a resposta em português do Brasil, a menos que as instruções acima peçam outro idioma.",
        "Write the answer in English, unless the instructions above ask for another language."
    )
}

/// O idioma da mensagem de commit. `custom`: a instrução é do usuário; se ele não escolheu um
/// idioma para os commits e a instrução pede um, vale a instrução.
pub fn commit_note(custom: bool) -> &'static str {
    if custom && !COMMIT_CHOSEN.load(Ordering::Relaxed) {
        return pick(
            commit_lang(),
            pt!("Escreva a mensagem de commit em português do Brasil, a menos que as instruções acima peçam outro idioma."),
            "Write the commit message in English, unless the instructions above ask for another language.",
        );
    }
    pick(
        commit_lang(),
        pt!("Escreva a mensagem de commit em português do Brasil, mesmo que as instruções estejam em outro idioma. O tipo do Conventional Commits fica em inglês."),
        "Write the commit message in English, even if the instructions are in another language.",
    )
}

/// O nome do idioma atual, para instruções escritas em inglês.
pub fn reply_language() -> &'static str {
    pick(lang(), "Brazilian Portuguese", "English")
}

// ---------------------------------------------------------------------------------------
// A escolha do usuário.

const KEY: &str = "language";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Choice {
    /// "system", "pt-BR" ou "en".
    preference: String,
    /// "app", "pt-BR" ou "en".
    commit: String,
}

impl Default for Choice {
    fn default() -> Self {
        Choice { preference: "system".into(), commit: "app".into() }
    }
}

impl Choice {
    fn valid(&self) -> bool {
        matches!(self.preference.as_str(), "system" | "pt-BR" | "en") && matches!(self.commit.as_str(), "app" | "pt-BR" | "en")
    }

    /// (idioma do app, idioma dos commits)
    fn resolve(&self, system: Lang) -> (Lang, Lang) {
        let of = |code: &str, other: Lang| match code {
            "pt-BR" => Lang::Pt,
            "en" => Lang::En,
            _ => other,
        };
        let app = of(&self.preference, system);
        (app, of(&self.commit, app))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Language {
    preference: String,
    effective: &'static str,
    commit: String,
}

fn view(choice: Choice, system: Lang) -> Language {
    let effective = choice.resolve(system).0.code();
    Language { preference: choice.preference, effective, commit: choice.commit }
}

/// Sem escolha gravada (ou com uma que não entendo), segue o sistema.
fn read(db: &Connection) -> Choice {
    crate::digest::load_key(db, KEY).and_then(|t| serde_json::from_str::<Choice>(&t).ok()).filter(Choice::valid).unwrap_or_default()
}

fn write(db: &Connection, choice: &Choice) -> Result<(), String> {
    if !choice.valid() {
        return Err(ts!("Idioma inválido", "Invalid language").into());
    }
    crate::digest::store_key(db, KEY, &serde_json::to_string(choice).map_err(|e| e.to_string())?)
}

fn apply(choice: &Choice) {
    let (app, commit) = choice.resolve(system());
    CURRENT.store(app as u8, Ordering::Relaxed);
    COMMIT.store(commit as u8, Ordering::Relaxed);
    COMMIT_CHOSEN.store(choice.commit != "app", Ordering::Relaxed);
}

/// Na abertura do app, antes de qualquer texto.
pub fn load(db: &Connection) {
    apply(&read(db));
}

/// O idioma do sistema operacional, lido uma vez.
fn system() -> Lang {
    static SYSTEM: std::sync::LazyLock<Lang> = std::sync::LazyLock::new(detect);
    *SYSTEM
}

/// A ordem do gettext: LANGUAGE só vale com um idioma configurado.
#[cfg_attr(windows, allow(dead_code))]
fn from_env(get: impl Fn(&str) -> Option<String>) -> Option<Lang> {
    let set = |name: &str| get(name).filter(|v| !v.trim().is_empty());
    let locale = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG"))?;
    if matches!(locale.split('.').next(), Some("C" | "POSIX")) {
        return Some(Lang::En);
    }
    Some(Lang::of_locale(&set("LANGUAGE").unwrap_or(locale)))
}

#[cfg(windows)]
fn detect() -> Lang {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // Os 10 bits de baixo são o idioma; 0x16 é português.
    let id = unsafe { GetUserDefaultUILanguage() };
    if id & 0x3ff == 0x16 { Lang::Pt } else { Lang::En }
}

#[cfg(target_os = "macos")]
fn detect() -> Lang {
    // Aberto pelo Finder, o app não recebe LANG.
    let languages = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    let first = languages.as_deref().and_then(|t| t.split('"').nth(1));
    first.map(Lang::of_locale).or_else(|| from_env(|k| std::env::var(k).ok())).unwrap_or(Lang::En)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn detect() -> Lang {
    from_env(|k| std::env::var(k).ok()).unwrap_or(Lang::En)
}

#[tauri::command]
pub async fn language_get(app: State<'_, App>) -> Result<Language, String> {
    blocking(app, |a| Ok(view(read(&a.db.lock().unwrap()), system()))).await
}

#[tauri::command]
pub async fn language_set(app: State<'_, App>, preference: String, commit: String) -> Result<Language, String> {
    blocking(app, move |a| {
        let choice = Choice { preference, commit };
        write(&a.db.lock().unwrap(), &choice)?;
        apply(&choice);
        crate::redraw_tray(&a.handle);
        crate::remote::redraw_tooltip(&a);
        Ok(view(choice, system()))
    })
    .await
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
