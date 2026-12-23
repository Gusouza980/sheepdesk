//! A identidade de um repositório: o mesmo projeto para quem clonou por SSH ou HTTPS, com ou sem
//! `.git`, em qualquer porta ou combinação de maiúsculas. Vale para qualquer servidor Git.

#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    /// "gitlab.empresa.com/grupo/sub/projeto": minúsculas, sem protocolo, usuário, porta nem `.git`.
    pub key: String,
    /// Endereço para clonar, sem usuário e senha (menos o usuário do SSH, que faz parte dele).
    pub url: String,
    pub name: String,
    /// O servidor é um apelido do `~/.ssh/config` ("github-trabalho"): só existe neste computador.
    /// (Ou um nome curto da rede interna: pelo SSH não há como distinguir.)
    pub alias: bool,
}

impl Repo {
    pub fn host(&self) -> &str {
        self.key.split('/').next().unwrap_or("")
    }

    pub fn path(&self) -> &str {
        self.key.split_once('/').map_or("", |(_, p)| p)
    }
}

/// Endereços que levam ao mesmo servidor. As portas 443 do SSH usam outro nome.
fn canonical_host(host: &str) -> &str {
    match host {
        "www.github.com" | "ssh.github.com" => "github.com",
        "www.gitlab.com" | "altssh.gitlab.com" => "gitlab.com",
        "www.bitbucket.org" | "altssh.bitbucket.org" => "bitbucket.org",
        other => other,
    }
}

fn valid_host(host: &str) -> bool {
    host.len() <= 253 && host.split('.').all(|l| !l.is_empty() && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// `gitlab_base`: o endereço do GitLab configurado no app. Se ele mora numa subpasta
/// (`https://empresa.com/gitlab`), ela aparece no HTTPS e não no SSH, e sai da identidade.
pub fn parse(text: &str, gitlab_base: Option<&str>) -> Result<Repo, String> {
    let bad = || -> String {
        ts!(
            "Endereço de repositório não reconhecido. Use o endereço de clonar, por HTTPS (https://gitlab.empresa.com/grupo/projeto.git) ou SSH (git@gitlab.empresa.com:grupo/projeto.git).",
            "Repository address not recognized. Use the clone address, over HTTPS (https://gitlab.company.com/group/project.git) or SSH (git@gitlab.company.com:group/project.git)."
        )
        .into()
    };
    let text = text.trim();
    if text.is_empty() || text.len() > 500 || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(bad());
    }
    // (protocolo, usuário do SSH, servidor com porta, caminho)
    let (scheme, user, authority, path) = if let Some((scheme, rest)) = text.split_once("://") {
        let scheme = match scheme.to_ascii_lowercase().as_str() {
            "https" => "https",
            "http" => "http",
            "ssh" | "git+ssh" | "ssh+git" => "ssh",
            _ => return Err(bad()),
        };
        let (authority, path) = rest.split_once('/').ok_or_else(bad)?;
        let (user, authority) = authority.rsplit_once('@').map_or((None, authority), |(u, a)| (Some(u), a));
        // No HTTPS, antes do @ pode haver um token: nunca passa daqui.
        let user = user.filter(|_| scheme == "ssh").map(|u| u.split(':').next().unwrap_or(""));
        (scheme, user, authority, path)
    } else {
        // "git@servidor:caminho". Sem usuário, "C:\pasta" e caminhos locais seriam confundidos.
        let (left, path) = text.split_once(':').ok_or_else(bad)?;
        let (user, host) = left.split_once('@').ok_or_else(bad)?;
        ("scp", Some(user), host, path)
    };
    if user.is_some_and(|u| u.is_empty() || u.starts_with('-') || !u.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))) {
        return Err(bad());
    }
    let (host, port) = authority.split_once(':').map_or((authority, None), |(h, p)| (h, Some(p)));
    if !valid_host(host) || port.is_some_and(|p| p.parse::<u16>().map_or(true, |n| n == 0)) {
        return Err(bad());
    }
    let lower = host.to_ascii_lowercase();
    let known = canonical_host(&lower);

    // Colado do navegador: ".../tree/main?x=1#y".
    let path = if scheme.starts_with("http") { path.split(['?', '#']).next().unwrap_or("") } else { path };
    let path = if scheme.starts_with("http") { path.split("/-/").next().unwrap_or("") } else { path };
    let mut parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if known == "github.com" {
        parts.truncate(2);
    }
    let last = parts.pop().ok_or_else(bad)?;
    let last = last.strip_suffix(".git").unwrap_or(last);
    parts.push(last);
    let fine = |p: &&str| !matches!(*p, "" | "." | "..") && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~+-".contains(&b));
    if !parts.iter().all(fine) || (matches!(known, "github.com" | "gitlab.com" | "bitbucket.org") && parts.len() < 2) {
        return Err(bad());
    }

    let clone_path = parts.join("/");
    let git = if path.trim_end_matches('/').ends_with(".git") { ".git" } else { "" };
    let port = port.filter(|p| !matches!((scheme, *p), ("https", "443") | ("http", "80") | ("ssh", "22"))).map(|p| format!(":{p}")).unwrap_or_default();
    let url = match (scheme, user) {
        // A barra do começo tem sentido no SSH ("/srv/git/x" não é "srv/git/x").
        ("scp", Some(u)) => format!("{u}@{lower}:{}{clone_path}{git}", if path.starts_with('/') { "/" } else { "" }),
        ("ssh", Some(u)) => format!("ssh://{u}@{lower}{port}/{clone_path}{git}"),
        _ => format!("{scheme}://{lower}{port}/{clone_path}{git}"),
    };

    let mut key_path = clone_path.to_ascii_lowercase();
    if scheme.starts_with("http") {
        let base = gitlab_base.and_then(|b| tauri::Url::parse(b).ok());
        if let Some(sub) = base.filter(|b| b.host_str() == Some(known)).map(|b| b.path().trim_matches('/').to_ascii_lowercase()).filter(|s| !s.is_empty()) {
            if let Some(rest) = key_path.strip_prefix(&format!("{sub}/")) {
                key_path = rest.to_string();
            }
        }
    }
    let alias = !scheme.starts_with("http") && !known.contains('.') && known != "localhost";
    Ok(Repo { key: format!("{known}/{key_path}"), url, name: last.to_string(), alias })
}

/// Para cadastrar para a equipe: um apelido deste computador não serve aos outros.
pub fn parse_shared(text: &str, gitlab_base: Option<&str>) -> Result<Repo, String> {
    let repo = parse(text, gitlab_base)?;
    if repo.alias {
        return Err(tr!(
            "\"{}\" parece um apelido do SSH deste computador, que não existe para o resto da equipe. Digite o endereço completo do repositório (o HTTPS serve).",
            "\"{}\" looks like an SSH alias on this computer, which doesn't exist for the rest of the team. Enter the repository's full address (HTTPS works).",
            repo.host()
        ));
    }
    Ok(repo)
}

/// A pasta com o remoto `origin` é deste projeto? Com apelido do SSH, vale o caminho.
pub fn same(origin: &Repo, key: &str) -> bool {
    origin.key == key || (origin.alias && key.split_once('/').is_some_and(|(_, p)| p == origin.path()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> String {
        parse(text, None).unwrap_or_else(|e| panic!("{text}: {e}")).key
    }

    #[test]
    fn o_mesmo_repositorio_em_qualquer_formato() {
        for text in [
            "https://github.com/Ana/App", "https://github.com/Ana/App.git", "https://github.com/ana/app/", "http://www.github.com/ana/app",
            "git@github.com:Ana/App.git", "git@github.com:/ana/app", "ssh://git@github.com/ana/app.git", "ssh://git@ssh.github.com:443/ana/app.git",
            "https://TOKEN@github.com/ana/app.git", "https://ana:SENHA@GitHub.com/ana/app", "https://github.com:443/ana/app.git",
            "https://github.com/ana/app/tree/main/src?x=1#L3", "https://github.com/ana/app/pull/3", " git+ssh://git@github.com/ana/app ",
        ] {
            assert_eq!(key(text), "github.com/ana/app", "{text}");
        }
        for text in [
            "https://git.empresa.com.br/Grupo/Sub/Projeto.git", "https://git.empresa.com.br:8443/grupo/sub/projeto", "git@git.empresa.com.br:grupo/sub/projeto.git",
            "ssh://git@git.empresa.com.br:2222/grupo/sub/projeto.git", "https://git.empresa.com.br/grupo/sub/projeto/-/merge_requests/1",
        ] {
            assert_eq!(key(text), "git.empresa.com.br/grupo/sub/projeto", "{text}");
        }
        assert_eq!(key("git@altssh.gitlab.com:g/p"), key("https://gitlab.com/g/p.git"));
        assert_ne!(key("https://gitlab.com/g/p"), key("https://github.com/g/p"));
        assert_ne!(key("https://gitlab.com/g/sub/p"), key("https://gitlab.com/g/p"));
        assert_eq!(key("https://ghe.empresa.com/time/api"), "ghe.empresa.com/time/api");
    }

    #[test]
    fn gitlab_em_subpasta_tem_a_mesma_identidade_por_https_e_ssh() {
        let base = Some("https://empresa.com/gitlab");
        let https = parse("https://empresa.com/gitlab/time/api.git", base).unwrap();
        assert_eq!(https.key, "empresa.com/time/api");
        assert_eq!(https.url, "https://empresa.com/gitlab/time/api.git", "para clonar, a subpasta fica");
        assert_eq!(parse("git@empresa.com:time/api.git", base).unwrap().key, https.key);
        assert_eq!(parse("https://github.com/gitlab/api", base).unwrap().key, "github.com/gitlab/api");
    }

    #[test]
    fn o_endereco_de_clonar_sai_sem_credencial() {
        let url = |t: &str| parse(t, None).unwrap().url;
        assert_eq!(url("https://ana:SENHA@github.com/Ana/App.git"), "https://github.com/Ana/App.git");
        assert_eq!(url("git@GitHub.com:Ana/App.git"), "git@github.com:Ana/App.git");
        assert_eq!(url("ssh://git:SENHA@git.x.com:2222/a/b"), "ssh://git@git.x.com:2222/a/b");
        assert_eq!(url("https://git.x.com:8443/a/b.git"), "https://git.x.com:8443/a/b.git");
        assert_eq!(url("git@git.x.com:/srv/git/b.git"), "git@git.x.com:/srv/git/b.git");
        assert_eq!(url("https://gitlab.x.com/a/b/-/tree/main"), "https://gitlab.x.com/a/b");
        assert_eq!(parse("git@github.com:Ana/Meu-App.git", None).unwrap().name, "Meu-App");
    }

    #[test]
    fn recusa_o_que_nao_e_repositorio() {
        for bad in [
            "", "abc", "github.com", "https://github.com/", "https://github.com/ana", r"C:\projetos\app", "C:/projetos/app", "/home/ana/app", "../app", "file:///etc/passwd",
            "ext::sh -c id", "a@ext::sh/x", "-oProxyCommand=id@h:x/y", "git@-oProxyCommand=id:x/y", "ssh://-oX@h.com/a/b", "ssh://git@-h.com/a/b", "https://x.com/a/../b",
            "https://x.com/a b", "https://x.com/a/b\nc", "https://x.com:99999/a/b", "https://x.com:0/a/b", "https://x.com/a/$(id)", "git@h.com:a/`id`", "https:///a/b", "https://x.com/a/.git",
        ] {
            let e = parse(bad, None).expect_err(bad);
            assert!(bad.len() < 4 || !e.contains(bad), "{e}");
        }
    }

    #[test]
    fn apelido_do_ssh_casa_pelo_caminho_mas_nao_vai_para_a_equipe() {
        let mine = parse("git@github-trabalho:Time/Api.git", None).unwrap();
        assert!(mine.alias);
        assert!(same(&mine, "github.com/time/api") && !same(&mine, "github.com/time/outro"));
        assert!(!same(&parse("git@gitlab.com:time/api", None).unwrap(), "github.com/time/api"));
        assert!(parse_shared("git@github-trabalho:Time/Api.git", None).unwrap_err().contains("github-trabalho"));
        // Rede interna sem domínio: o HTTPS diz que o nome é de verdade.
        assert_eq!(parse_shared("http://gitlab/time/api", None).unwrap().key, "gitlab/time/api");
        assert_eq!(parse("git@gitlab:time/api", None).unwrap().key, "gitlab/time/api");
    }

    /// As mesmas regras do banco (supabase-org): o que passa aqui não pode ser recusado lá.
    #[test]
    fn a_chave_tem_o_formato_que_o_banco_aceita() {
        for text in ["https://github.com/a/b", "git@g.x.com:a/~b/c_d+e.f", "http://localhost:3000/a/b", "http://gitlab/a/b"] {
            let k = key(text);
            assert!(k.split('/').count() >= 2 && k.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._~+-/".contains(&b)), "{k}");
        }
    }
}
