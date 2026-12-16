//! O AppImage injeta as bibliotecas dele no ambiente (LD_LIBRARY_PATH, PYTHONHOME...). Os programas
//! do sistema que o app abre herdariam isso e quebrariam (ex.: o curl.so do PHP).

/// Variáveis a ajustar nos processos filhos: `None` remove, `Some` troca o valor.
pub fn env_overrides() -> Vec<(String, Option<String>)> {
    let appdir = std::env::var("APPDIR").unwrap_or_default();
    if !cfg!(target_os = "linux") || appdir.is_empty() || std::env::var_os("APPIMAGE").is_none() {
        return Vec::new();
    }
    let vars = std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
    overrides(&appdir, vars)
}

pub fn clean(command: &mut std::process::Command) {
    for (name, value) in env_overrides() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
}

fn overrides(appdir: &str, vars: impl Iterator<Item = (String, String)>) -> Vec<(String, Option<String>)> {
    let root = appdir.trim_end_matches('/');
    let inside = |entry: &str| entry.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    vars.filter(|(name, value)| name != "APPDIR" && value.split(':').any(inside))
        .map(|(name, value)| {
            let kept: Vec<&str> = value.split(':').filter(|e| !e.is_empty() && !inside(e)).collect();
            let value = (!kept.is_empty()).then(|| kept.join(":"));
            (name, value)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn remove_so_o_que_aponta_para_o_appimage() {
        let vars = [
            ("APPDIR", "/tmp/.mount_X"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_X/usr/lib/:/tmp/.mount_X/lib/:"),
            ("PYTHONHOME", "/tmp/.mount_X/usr/"),
            ("PATH", "/tmp/.mount_X/usr/bin/:/usr/local/bin:/usr/bin"),
            ("OTHER", "/tmp/.mount_XY/lib"),
            ("HOME", "/home/a"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()));
        assert_eq!(
            super::overrides("/tmp/.mount_X", vars.into_iter()),
            vec![
                ("LD_LIBRARY_PATH".to_string(), None),
                ("PYTHONHOME".to_string(), None),
                ("PATH".to_string(), Some("/usr/local/bin:/usr/bin".to_string())),
            ]
        );
    }
}
