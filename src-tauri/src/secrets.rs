//! Chaves de API e tokens, no cofre do sistema (Gerenciador de Credenciais no
//! Windows, Secret Service no Linux). Nunca voltam para a interface.

use std::path::PathBuf;

#[derive(Clone)]
pub struct Secrets {
    /// Identificador do app: separa os segredos de cada instalação.
    service: String,
    /// Usado só no Linux sem cofre disponível.
    fallback: PathBuf,
}

impl Secrets {
    pub fn new(service: String, data_dir: PathBuf) -> Self {
        Secrets { service, fallback: data_dir.join("secrets.json") }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry, String> {
        // Testes que gravam segredos usam só o arquivo temporário, nunca o cofre de quem os roda.
        #[cfg(test)]
        if self.service.starts_with("dev.sheepdesk.test-arquivo") {
            return Err("sem cofre no teste".into());
        }
        keyring::Entry::new(&self.service, name).map_err(|e| tr!("Cofre de senhas indisponível: {e}", "Password keychain unavailable: {e}"))
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.entry(name)
            .ok()
            .and_then(|e| e.get_password().ok())
            .or_else(|| self.file().remove(name))
            .filter(|v| !v.is_empty())
    }

    pub fn set(&self, name: &str, value: &str) -> Result<(), String> {
        let stored = self.entry(name).and_then(|e| e.set_password(value).map_err(|e| e.to_string()));
        match stored {
            Ok(()) => self.write_file(name, None),
            // Linux sem cofre (sessão sem chaveiro): arquivo que só o dono lê.
            // Nos testes vale em qualquer sistema: eles nunca tocam no cofre de quem os roda.
            Err(_) if cfg!(any(unix, test)) => self.write_file(name, Some(value)),
            Err(e) => Err(tr!("Não foi possível guardar no cofre do sistema: {e}", "Could not store it in the system keychain: {e}")),
        }
    }

    /// Só o cofre do sistema, sem o arquivo de reserva: para senhas que não podem ficar em arquivo
    /// (a do banco de um servidor). Confere lendo de volta.
    pub fn set_vault(&self, name: &str, value: &str) -> Result<(), String> {
        const NO_VAULT: crate::i18n::Msg = msg!("O cofre de senhas do sistema não está disponível (Secret Service/chaveiro no Linux, Gerenciador de Credenciais no Windows). A senha do banco não é guardada fora dele: desbloqueie o chaveiro do sistema e tente de novo.", "The system password keychain is not available (Secret Service/keyring on Linux, Credential Manager on Windows). The database password is not stored anywhere else: unlock the system keychain and try again.");
        let entry = self.entry(name).map_err(|_| NO_VAULT.to_string())?;
        entry.set_password(value).map_err(|_| NO_VAULT.to_string())?;
        match entry.get_password() {
            Ok(v) if v == value => Ok(()),
            _ => Err(NO_VAULT.into()),
        }
    }

    /// Só do cofre do sistema.
    pub fn get_vault(&self, name: &str) -> Option<String> {
        self.entry(name).ok().and_then(|e| e.get_password().ok()).filter(|v| !v.is_empty())
    }

    /// Como `get_vault`, mas separa "não existe" de "o cofre não respondeu".
    pub fn find_vault(&self, name: &str) -> Result<Option<String>, String> {
        match self.entry(name)?.get_password() {
            Ok(v) => Ok(Some(v).filter(|v| !v.is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        if let Ok(entry) = self.entry(name) {
            match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => {}
                Err(e) if cfg!(windows) => return Err(e.to_string()),
                Err(_) => {}
            }
        }
        self.write_file(name, None)
    }

    fn file(&self) -> std::collections::HashMap<String, String> {
        std::fs::read_to_string(&self.fallback).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn write_file(&self, name: &str, value: Option<&str>) -> Result<(), String> {
        let mut all = self.file();
        match value {
            Some(v) => {
                all.insert(name.to_string(), v.to_string());
            }
            None if all.remove(name).is_none() => return Ok(()),
            None => {}
        }
        let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        options.open(&self.fallback).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())
    }
}
