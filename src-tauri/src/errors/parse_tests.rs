use super::*;

fn lines(text: &str) -> Vec<Line> {
    text.lines().map(|l| Line { at: Some(1), text: l.into() }).collect()
}

fn found(text: &str) -> Vec<Event> {
    events(&lines(text), "web")
}

fn one(text: &str) -> Event {
    let all = found(text);
    assert_eq!(all.len(), 1, "{:#?}", all.iter().map(|e| (&e.kind, &e.message)).collect::<Vec<_>>());
    all.into_iter().next().unwrap()
}

fn laravel(id: u32, at: &str) -> String {
    format!(
        r#"[{at}] production.ERROR: SQLSTATE[42S02]: Base table or view not found: 1146 Table 'loja.pedidos' doesn't exist (Connection: mysql, SQL: select * from `pedidos` where `id` = {id} limit 1) {{"userId":{id},"exception":"[object] (Illuminate\\Database\\QueryException(code: 42S02): SQLSTATE[42S02]: Base table or view not found: 1146 Table 'loja.pedidos' doesn't exist (Connection: mysql, SQL: select * from `pedidos` where `id` = {id} limit 1) at /var/www/html/vendor/laravel/framework/src/Illuminate/Database/Connection.php:829)
[stacktrace]
#0 /var/www/html/vendor/laravel/framework/src/Illuminate/Database/Connection.php(783): Illuminate\\Database\\Connection->runQueryCallback('select * from `...', Array, Object(Closure))
#1 /var/www/html/app/Http/Controllers/PedidoController.php(42): Illuminate\\Database\\Eloquent\\Builder->first()
#2 /var/www/html/vendor/laravel/framework/src/Illuminate/Routing/Controller.php(54): App\\Http\\Controllers\\PedidoController->show('{id}')
#3 {{main}}

[previous exception] [object] (PDOException(code: 42S02): SQLSTATE[42S02]: Base table or view not found: 1146 Table 'loja.pedidos' doesn't exist at /var/www/html/vendor/laravel/framework/src/Illuminate/Database/Connection.php:423)
[stacktrace]
#0 /var/www/html/vendor/laravel/framework/src/Illuminate/Database/Connection.php(423): PDO->prepare('select * from `...')
#1 {{main}}
"}} 
"#
    )
}

#[test]
fn laravel_com_stack_trace_vira_um_erro_so() {
    let text = format!("[2026-01-10 09:59:59] production.INFO: login  \n{}{}[2026-01-10 10:00:09] production.INFO: fim error  \n", laravel(7, "2026-01-10 10:00:00"), laravel(9312, "2026-01-10 10:00:04"));
    let all = found(&text);
    assert_eq!(all.len(), 2);
    let e = &all[0];
    assert_eq!(e.kind, r"Illuminate\Database\QueryException");
    assert_eq!(e.message, "SQLSTATE[42S02]: Base table or view not found: 1146 Table 'loja.pedidos' doesn't exist");
    assert_eq!(e.place, "/var/www/html/app/Http/Controllers/PedidoController.php:42");
    assert!(e.sample.contains("[previous exception]") && e.sample.contains("#3 {main}"));
    assert_eq!(e.signature, all[1].signature, "só o id muda");
}

#[test]
fn laravel_outra_tabela_ou_outra_linha_do_app_e_outro_erro() {
    let a = one(&laravel(1, "2026-01-10 10:00:00"));
    let b = one(&laravel(1, "2026-01-10 10:00:00").replace("loja.pedidos", "loja.clientes"));
    let c = one(&laravel(1, "2026-01-10 10:00:00").replace("PedidoController", "RelatorioController"));
    assert!(a.signature != b.signature && a.signature != c.signature);
    // A mesma função em outra linha (o arquivo mudou acima dela) é o mesmo erro.
    let d = one(&laravel(1, "2026-01-10 10:00:00").replace("PedidoController.php(42)", "PedidoController.php(57)"));
    assert_eq!(a.signature, d.signature);
}

#[test]
fn node_com_e_sem_nivel() {
    let text = "Servidor na porta 3000\nTypeError: Cannot read properties of undefined (reading 'email')\n    at enviar (/app/src/mail/enviar.js:18:27)\n    at process.processTicksAndRejections (node:internal/process/task_queues:95:5)\n    at async /app/src/rotas.js:40:3 {\n  code: 'EMAIL'\n}\nGET / 200 12ms\n";
    let e = one(text);
    assert_eq!((e.kind.as_str(), e.place.as_str()), ("TypeError", "/app/src/mail/enviar.js:18"));
    assert!(e.message.starts_with("Cannot read"));
    assert!(e.sample.contains("task_queues") && !e.sample.contains("GET /"));

    let e = one("/app/node_modules/x/index.js:12\n    throw err;\n    ^\n\nError: connect ECONNREFUSED 127.0.0.1:5432\n    at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1555:16) {\n  errno: -111,\n  code: 'ECONNREFUSED'\n}\n\nNode.js v20.1.0");
    assert_eq!(e.kind, "Error");
    // A porta e o IP mudam de máquina para máquina; o resto é igual.
    let f = one("Error: connect ECONNREFUSED 172.18.0.4:5433\n    at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1555:16)\n");
    assert_eq!(e.signature, f.signature);

    // Nest: recuado e com o nível no meio.
    let e = one("[Nest] 41  - 01/10/2026, 10:00:00 AM   ERROR [ExceptionsHandler] Falha ao salvar\nQueryFailedError: duplicate key value\n    at PostgresQueryRunner.query (/app/node_modules/typeorm/driver/x.js:219:19)\n    at PedidoService.salvar (/app/dist/pedido.service.js:31:9)\n");
    assert_eq!((e.kind.as_str(), e.place.as_str()), ("QueryFailedError", "/app/dist/pedido.service.js:31"));
}

#[test]
fn python_o_tipo_vem_na_ultima_linha() {
    let text = "[2026-01-10 10:00:00,123] ERROR in app: Exception on /pedidos/7 [GET]\nTraceback (most recent call last):\n  File \"/usr/local/lib/python3.12/site-packages/flask/app.py\", line 1511, in wsgi_app\n    response = self.full_dispatch_request()\n  File \"/app/pedidos/views.py\", line 27, in mostrar\n    return pedidos[id]\nKeyError: 7\n172.18.0.1 - - [10/Jan/2026 10:00:00] \"GET /pedidos/7 HTTP/1.1\" 500 -\n";
    let e = one(text);
    assert_eq!((e.kind.as_str(), e.message.as_str(), e.place.as_str()), ("KeyError", "7", "/app/pedidos/views.py:27"));
    assert!(!e.sample.contains("HTTP/1.1"));

    // Encadeado: vale a última exceção, e continua sendo um erro só.
    let e = one("Traceback (most recent call last):\n  File \"/app/a.py\", line 3, in ler\n    1/0\nZeroDivisionError: division by zero\n\nDuring handling of the above exception, another exception occurred:\n\nTraceback (most recent call last):\n  File \"/app/b.py\", line 9, in rodar\n    ler()\nloja.erros.LeituraError: falhou\nINFO:root:segue\n");
    assert_eq!((e.kind.as_str(), e.place.as_str()), ("loja.erros.LeituraError", "/app/b.py:9"));

    // Celery e o logging padrão.
    assert_eq!(one("[2026-01-10 10:00:00,000: ERROR/ForkPoolWorker-1] Task loja.enviar[0b1c2d3e-1111-2222-3333-444455556666] raised unexpected: ValueError('x')").message.split('[').next().unwrap(), "Task loja.enviar");
    assert_eq!(one("ERROR:root:deu ruim\nINFO:root:0 errors").message, "deu ruim");
}

#[test]
fn php_fpm_e_nginx() {
    let e = one("[10-Jan-2026 10:00:00] WARNING: [pool www] child 12 said into stderr: \"NOTICE: PHP message: PHP Fatal error:  Uncaught RuntimeException: Sem estoque do item 88 in /app/src/Estoque.php:51\"\n[10-Jan-2026 10:00:00] WARNING: [pool www] child 12 said into stderr: \"Stack trace:\"\n[10-Jan-2026 10:00:00] WARNING: [pool www] child 12 said into stderr: \"#0 /app/public/index.php(9): Estoque->baixar(88)\"\n[10-Jan-2026 10:00:00] WARNING: [pool www] child 12 said into stderr: \"#1 {main}\"\n[10-Jan-2026 10:00:00] WARNING: [pool www] child 12 said into stderr: \"  thrown in /app/src/Estoque.php on line 51\"\n172.18.0.1 -  10/Jan/2026:10:00:00 +0000 \"GET /index.php\" 500\n");
    assert_eq!((e.kind.as_str(), e.message.as_str(), e.place.as_str()), ("RuntimeException", "Sem estoque do item 88", "/app/src/Estoque.php:51"));

    let a = one("2026/01/10 10:00:00 [error] 29#29: *120 connect() failed (111: Connection refused) while connecting to upstream, client: 10.0.0.7, server: _, request: \"GET / HTTP/1.1\", upstream: \"fastcgi://172.18.0.3:9000\"");
    let b = one("2026/01/10 11:30:00 [error] 31#31: *9871 connect() failed (111: Connection refused) while connecting to upstream, client: 10.0.0.9, server: _, request: \"GET /b HTTP/1.1\"");
    assert_eq!(a.message, "connect() failed (111: Connection refused) while connecting to upstream");
    assert_eq!(a.signature, b.signature);
    let e = one("2026/01/10 10:00:00 [error] 29#29: *3 FastCGI sent in stderr: \"PHP message: PHP Fatal error:  Uncaught TypeError: soma(): Argument #1 must be of type int in /app/soma.php:3\nStack trace:\n#0 {main}\n  thrown in /app/soma.php on line 3\" while reading response header from upstream, client: 10.0.0.1");
    assert_eq!((e.kind.as_str(), e.place.as_str()), ("TypeError", "/app/soma.php:3"));
}

#[test]
fn bancos() {
    let text = "2026-01-10 10:00:00.000 UTC [71] LOG:  checkpoint starting: time\n2026-01-10 10:00:01.123 UTC [90] ERROR:  duplicate key value violates unique constraint \"users_email_key\"\n2026-01-10 10:00:01.123 UTC [90] DETAIL:  Key (id)=(12) already exists.\n2026-01-10 10:00:01.123 UTC [90] STATEMENT:  insert into users values (12)\n2026-01-10 10:00:05.000 UTC [91] FATAL:  password authentication failed for user \"loja\"\n";
    let all = found(text);
    assert_eq!(all.len(), 2, "{all:#?}");
    assert_eq!(all[0].message, "duplicate key value violates unique constraint \"users_email_key\"");
    assert!(all[0].sample.contains("STATEMENT:"));
    let e = one("2026-01-10T10:00:00.000000Z 0 [System] [MY-010116] [Server] mysqld starting\n2026-01-10T10:00:01.000000Z 0 [ERROR] [MY-010119] [Server] Aborting\n2026-01-10T10:00:01.000000Z 0 [Warning] [MY-010068] [Server] CA certificate error is self signed");
    assert_eq!(e.message, "Aborting");
    let e = one(r#"{"t":{"$date":"2026-01-10T10:00:00.000Z"},"s":"E","c":"NETWORK","id":1,"ctx":"main","msg":"Failed to bind"}"#);
    assert_eq!(e.message, "Failed to bind");
}

#[test]
fn java_com_causa() {
    let text = "2026-01-10T10:00:00.123Z ERROR 1 --- [nio-8080-exec-3] o.a.c.c.C.[dispatcherServlet] : Servlet.service() threw exception\n\njava.lang.IllegalStateException: Pedido 31 sem cliente\n\tat org.springframework.util.Assert.state(Assert.java:76)\n\tat com.acme.loja.PedidoService.fechar(PedidoService.java:88)\n\tat java.base/java.lang.Thread.run(Thread.java:1583)\nCaused by: java.sql.SQLException: closed\n\tat com.acme.loja.Repo.ler(Repo.java:12)\n\t... 23 more\n2026-01-10T10:00:01.000Z  INFO 1 --- [main] c.a.L : errors: 0\n";
    let e = one(text);
    assert_eq!((e.kind.as_str(), e.message.as_str(), e.place.as_str()), ("java.lang.IllegalStateException", "Pedido 31 sem cliente", "PedidoService.java:88"));
    let other = one(&text.replace("java.sql.SQLException", "java.io.IOException"));
    assert_ne!(e.signature, other.signature, "a causa conta");
    assert_eq!(e.signature, one(&text.replace("Pedido 31", "Pedido 99812")).signature);
    let e = one("Exception in thread \"main\" java.lang.NullPointerException\n\tat com.acme.App.main(App.java:5)\n");
    assert_eq!(e.kind, "java.lang.NullPointerException");
}

#[test]
fn json_por_linha() {
    let text = r#"{"level":30,"time":1,"msg":"request error handler ok"}
{"level":50,"time":1767000000000,"pid":18,"err":{"type":"TypeError","message":"x is not a function","stack":"TypeError: x is not a function\n    at pagar (/app/src/pagar.ts:9:3)"},"msg":"falhou"}
{"level":"info","message":"error count is 3"}
{"severity":"ERROR","message":"Timeout no gateway 503"}
{"level":200,"level_name":"INFO","message":"x"}
{"message":"Falha","level":400,"level_name":"ERROR","context":{"exception":{"class":"RuntimeException","message":"Sem saldo","file":"/app/Saldo.php:7"}}}"#;
    let all = found(text);
    assert_eq!(all.len(), 3, "{all:#?}");
    assert_eq!((all[0].kind.as_str(), all[0].place.as_str()), ("TypeError", "/app/src/pagar.ts:9"));
    assert_eq!(all[1].message, "Timeout no gateway 503");
    assert_eq!((all[2].kind.as_str(), all[2].message.as_str(), all[2].place.as_str()), ("RuntimeException", "Sem saldo", "/app/Saldo.php:7"));
}

#[test]
fn go_e_rust() {
    let e = one("2026/01/10 10:00:00 servidor no ar\npanic: runtime error: index out of range [5] with length 3\n\ngoroutine 1 [running]:\nmain.ler(...)\n\t/app/main.go:12\nmain.main()\n\t/app/main.go:7 +0x1d\nexit status 2\n");
    assert_eq!((e.kind.as_str(), e.place.as_str()), ("panic", "/app/main.go:12"));
    let e = one("thread 'main' panicked at src/main.rs:4:5:\nnada aqui\nnote: run with `RUST_BACKTRACE=1`\nok\n");
    assert_eq!((e.kind.as_str(), e.message.as_str(), e.place.as_str()), ("panic", "nada aqui", "src/main.rs:4"));
    assert_eq!(one("time=\"2026-01-10T10:00:00Z\" level=error msg=\"falhou ao abrir\" file=a").message, "falhou ao abrir");
}

#[test]
fn o_que_parece_erro_e_nao_e() {
    let text = r#"0 errors
Found 0 errors. Watching for file changes.
error_log = /var/log/php/error.log
GET /errors 200 3ms
172.18.0.1 - - [10/Jan/2026:10:00:00 +0000] "GET /api/error HTTP/1.1" 500 12
[2026-01-10 10:00:00] local.INFO: tratou o error do cliente
[2026-01-10 10:00:00] local.DEBUG: TypeError: só um texto
2026-01-10 10:00:00 INFO  c.a.X - ERROR handler registered
2026-01-10 10:00:00,000 WARNING exited: worker (exit status 1; not expected)
DEBUG error: x
error: 0
errors: none
Error: 0
level=info msg="error rate ok"
{"level":"warn","msg":"TypeError"}
{"errors":[],"msg":"ok"}
PHP Warning:  Undefined variable $x in /app/a.php on line 3
[10-Jan-2026 10:00:00] NOTICE: fpm is running, pid 1
webpack compiled with 2 warnings and no errors
ErrorBoundary montado
ErrorHandler: registrado
npm warn deprecated erro
"#;
    let all = found(text);
    assert!(all.is_empty(), "{:#?}", all.iter().map(|e| &e.sample).collect::<Vec<_>>());
}

#[test]
fn segredos_emails_e_controles_saem() {
    let key = concat!("sk_", "live_", "51HabcdefGHIJKLmnopQRSTuv");
    let text = format!("ERROR falha ao cobrar maria.silva@loja.com.br password=Trocar123! com {key}\u{1b}[31m vermelho\u{202e}\u{7}\n    token: \"{key}\"\n");
    let e = one(&text);
    let all = format!("{e:?}");
    for s in ["Trocar123", key, "maria.silva", "\\u{1b}", "\\u{202e}", "\\u{7}"] {
        assert!(!all.contains(s), "{s}: {all}");
    }
    // Um segredo no ponto do corte também sai inteiro.
    let long = format!("ERROR {} password={}", "a ".repeat(2990), "Z".repeat(400));
    assert!(!one(&long).sample.contains("ZZZ"));
    // O grupo não depende do idioma em que o segredo foi escondido.
    let en = crate::i18n::with(crate::i18n::Lang::En, crate::i18n::Lang::En, || one(&text));
    assert_eq!(e.signature, en.signature);
}

#[test]
fn o_resto_de_um_erro_ja_contado_nao_vira_outro() {
    let text = "    at enviar (/app/a.js:1:2)\n    at outro (/app/b.js:1:2)\nINFO ok\n#4 /app/x.php(3): y()\n[2026-01-10 10:00:00] local.ERROR: novo\n";
    assert_eq!(one(text).message, "novo");
}

#[test]
fn numeros_somem_e_codigos_ficam() {
    let n = normalize;
    assert_eq!(n("Request 8812 from 10.0.0.1:443 took 35ms"), "Request # from # took #ms");
    assert_eq!(n("HTTP status 404 em 3 itens"), "HTTP status 404 em # itens");
    assert_eq!(n("order 0b1c2d3e-1111-2222-3333-444455556666 not found"), "order # not found");
    assert_eq!(n("Undefined array key \"total\""), "Undefined array key \"total\"");
    assert_eq!(n("open() \"/app/public/fotos/12.png\" failed"), "open() \"#\" failed");
    assert_ne!(n("Undefined array key \"total\""), n("Undefined array key \"nome\""));
    assert_eq!(n("in (1, 2, 3)"), n("in (4, 5)"));
}

#[test]
fn horarios() {
    fn t(s: &str) -> (time::Stamp, &str) {
        time::leading(s, 1_770_000_000).unwrap()
    }
    assert_eq!(t("2026-01-10T10:00:00.5Z x").0, time::Stamp { secs: 1_768_039_200, nanos: 500_000_000, zoned: true });
    assert_eq!(t("[2026-01-10T10:00:00-03:00] x"), (time::Stamp { secs: 1_768_050_000, nanos: 0, zoned: true }, "x"));
    assert_eq!(t("[2026-01-10 10:00:00] x").0.secs, 1_768_039_200);
    assert!(!t("2026/01/10 10:00:00 x").0.zoned);
    assert_eq!(t("Dec 31 10:00:00 host x").0.secs, time::epoch(2025, 12, 31, 10, 0, 0));
    assert_eq!(t("[Sat Jan 10 10:00:00.123456 2026] [error] x").1, "[error] x");
    assert!(time::leading("texto comum", 0).is_none() && time::leading("çã 10", 0).is_none());
}
