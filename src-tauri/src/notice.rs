//! Uma notificação do sistema que sai mesmo com a janela na bandeja, e abre o app com um clique.
//!
//! Usa o que o Tauri já traz: D-Bus no Linux e a API de avisos do Windows. Sem servidor de
//! notificações, ou com elas desligadas no sistema, não acontece nada.

use tauri::{AppHandle, Manager};

type Click = Box<dyn Fn() + Send + Sync>;

pub fn show(title: &str, body: &str, click: impl Fn() + Send + Sync + 'static) {
    let (title, body, click): (String, String, Click) = (title.into(), body.into(), Box::new(click));
    // O serviço pode demorar a responder: não prende quem avisa.
    std::thread::spawn(move || {
        if let Err(e) = system::send(&title, &body, click) {
            eprintln!("notice: {e}");
        }
    });
}

/// A janela está na bandeja ou minimizada.
pub(crate) fn away(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window("main") else { return true };
    // O Wayland não conta ao app que a janela foi minimizada: sem foco, vale como escondida.
    let minimized = if std::env::var_os("WAYLAND_DISPLAY").is_some() { !window.is_focused().unwrap_or(true) } else { window.is_minimized().unwrap_or(false) };
    minimized || !window.is_visible().unwrap_or(true)
}

/// Um aviso da tela que também importa a quem não está vendo o app. Com a janela à vista, basta o
/// que já aparece no canto dela.
#[tauri::command]
pub fn notify_away(app: AppHandle, title: String, body: String) {
    if away(&app) {
        let handle = app.clone();
        show(&title, &body, move || crate::show_window(&handle));
    }
}

/// O corpo aceita marcação nos dois sistemas; o texto vem de outras pessoas.
#[cfg(any(windows, target_os = "linux", test))]
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(target_os = "linux")]
mod system {
    use super::Click;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::Value;

    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    /// Uma conexão só, que fica aberta para ouvir o clique, e as notificações ainda na tela.
    struct Open {
        bus: Connection,
        /// Cada uma com o seu clique: a da equipe abre a organização, as outras só o app.
        clicks: HashMap<u32, Click>,
    }
    static OPEN: Mutex<Option<Open>> = Mutex::new(None);

    pub fn send(title: &str, body: &str, click: Click) -> zbus::Result<()> {
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        if open.is_none() {
            let bus = Connection::session()?;
            let heard = bus.clone();
            // Assina antes de enviar, para não perder um clique rápido.
            let signals = Proxy::new(&heard, NAME, PATH, NAME)?.receive_all_signals()?;
            std::thread::spawn(move || {
                for signal in signals {
                    listen(&signal);
                }
                // O barramento caiu: a próxima notificação abre outra conexão.
                *OPEN.lock().unwrap_or_else(|e| e.into_inner()) = None;
            });
            *open = Some(Open { bus, clicks: HashMap::new() });
        }
        let Some(open) = open.as_mut() else { return Ok(()) };
        let proxy = Proxy::new(&open.bus, NAME, PATH, NAME)?;
        let can: Vec<String> = proxy.call("GetCapabilities", &())?;
        let body = if can.iter().any(|c| c == "body-markup") { super::escape(body) } else { body.into() };
        let actions: Vec<&str> = if can.iter().any(|c| c == "actions") { vec!["default", ts!("Abrir", "Open")] } else { Vec::new() };
        let hints: HashMap<&str, Value> = HashMap::from([("desktop-entry", Value::from("SheepDesk"))]);
        let id: u32 = proxy.call("Notify", &("SheepDesk", 0u32, "sheepdesk", title, body.as_str(), actions, hints, -1i32))?;
        open.clicks.insert(id, click);
        Ok(())
    }

    fn listen(signal: &zbus::Message) {
        let header = signal.header();
        let (id, clicked) = match header.member().map(|m| m.as_str()) {
            Some("ActionInvoked") => (signal.body().deserialize::<(u32, String)>().map(|(id, _)| id), true),
            Some("NotificationClosed") => (signal.body().deserialize::<(u32, u32)>().map(|(id, _)| id), false),
            _ => return,
        };
        let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
        // As notificações dos outros programas também passam por aqui.
        if let (Ok(id), Some(open)) = (id, open.as_mut()) {
            if let Some(click) = open.clicks.remove(&id).filter(|_| clicked) {
                click();
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{escape, Click};
    use std::sync::Mutex;
    use windows::core::{Result, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

    /// O mesmo identificador que o instalador grava no atalho do menu Iniciar.
    const APP: &str = "dev.sheepdesk.app";
    /// A última: solta da memória, ela deixaria de responder ao clique.
    static LAST: Mutex<Option<ToastNotification>> = Mutex::new(None);

    pub fn send(title: &str, body: &str, click: Click) -> Result<()> {
        let xml = XmlDocument::new()?;
        let text = format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>", escape(title), escape(body));
        xml.LoadXml(&HSTRING::from(text))?;
        let toast = ToastNotification::CreateToastNotification(&xml)?;
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            click();
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP))?.Show(&toast)?;
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(toast);
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    pub fn send(_: &str, _: &str, _: super::Click) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn o_texto_de_outra_pessoa_nao_vira_marcacao() {
        assert_eq!(super::escape("<a href=\"x\">A & B</a>"), "&lt;a href=&quot;x&quot;&gt;A &amp; B&lt;/a&gt;");
    }

    /// Faz o papel do servidor de notificações. Só num barramento próprio, para não aparecer na tela:
    /// dbus-run-session -- cargo test notice::tests::o_clique -- --ignored
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore]
    fn o_clique_abre_o_app_uma_vez() {
        use std::collections::HashMap;
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::Duration;
        use zbus::zvariant::OwnedValue;

        type Sent = Arc<Mutex<Vec<(String, String, Vec<String>)>>>;
        struct Server(Sent);
        #[zbus::interface(name = "org.freedesktop.Notifications")]
        impl Server {
            fn get_capabilities(&self) -> Vec<String> {
                vec!["body-markup".into(), "actions".into()]
            }
            #[allow(clippy::too_many_arguments)]
            fn notify(&self, _app: String, _old: u32, _icon: String, title: String, body: String, actions: Vec<String>, _hints: HashMap<String, OwnedValue>, _time: i32) -> u32 {
                let mut sent = self.0.lock().unwrap();
                sent.push((title, body, actions));
                sent.len() as u32
            }
        }
        const PATH: &str = "/org/freedesktop/Notifications";
        let sent: Sent = Default::default();
        // Se já houver um servidor neste barramento, o nome está ocupado e o teste para aqui.
        let bus = zbus::blocking::connection::Builder::session().unwrap().serve_at(PATH, Server(sent.clone())).unwrap().name("org.freedesktop.Notifications").unwrap().build().unwrap();
        let clicks = Arc::new(AtomicU32::new(0));
        for n in 1..=2 {
            let clicks = clicks.clone();
            super::show("PR para revisar", "API: <b>x</b>", move || {
                clicks.fetch_add(if n == 1 { 10 } else { 1 }, Ordering::SeqCst);
            });
            for _ in 0..100 {
                if sent.lock().unwrap().len() == n {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(sent.lock().unwrap()[0], ("PR para revisar".into(), "API: &lt;b&gt;x&lt;/b&gt;".into(), vec!["default".into(), "Abrir".into()]));
        let signal = |name: &str, id: u32| match name {
            "ActionInvoked" => bus.emit_signal(None::<&str>, PATH, "org.freedesktop.Notifications", name, &(id, "default")).unwrap(),
            _ => bus.emit_signal(None::<&str>, PATH, "org.freedesktop.Notifications", name, &(id, 2u32)).unwrap(),
        };
        // De outro programa, a primeira clicada (e o fim dela), e a segunda fechada sem clique.
        for (name, id) in [("ActionInvoked", 77), ("ActionInvoked", 1), ("NotificationClosed", 1), ("ActionInvoked", 1), ("NotificationClosed", 2), ("ActionInvoked", 2)] {
            signal(name, id);
        }
        std::thread::sleep(Duration::from_millis(500));
        // O clique da primeira, mesmo com outra enviada depois.
        assert_eq!(clicks.load(Ordering::SeqCst), 10);
    }
}
