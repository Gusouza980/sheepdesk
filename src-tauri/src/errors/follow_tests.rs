use super::*;
use std::cell::{Cell, RefCell};

const T0: i64 = 1_768_039_200; // 2026-01-10T10:00:00Z

/// Um container de mentira: (segundo, stderr?, texto).
#[derive(Default)]
struct Fake {
    log: Vec<(i64, i64, bool, String)>,
    asked: RefCell<Vec<Vec<String>>>,
    max_bytes: usize,
}

impl Fake {
    fn say(&mut self, sec: i64, err: bool, text: &str) {
        for l in text.lines() {
            let n = self.log.len() as i64;
            self.log.push((T0 + sec, n * 1000, err, l.into()));
        }
    }
    /// Várias linhas no mesmo instante.
    fn same(&mut self, sec: i64, text: &str, n: usize) {
        for _ in 0..n {
            self.log.push((T0 + sec, 5, false, text.into()));
        }
    }
    fn run(&self, args: &[&str]) -> Result<Output, String> {
        self.asked.borrow_mut().push(args.iter().map(|s| s.to_string()).collect());
        let tail: usize = args[args.iter().position(|a| *a == "--tail").unwrap() + 1].parse().unwrap();
        let since = args.iter().position(|a| *a == "--since").map_or(0, |p| {
            let (s, n) = args[p + 1].split_once('.').unwrap();
            s.parse::<i64>().unwrap() * NANOS + n.parse::<i64>().unwrap()
        });
        let skip = self.log.len().saturating_sub(tail);
        let mut out = [String::new(), String::new()];
        let mut cut = false;
        for (s, n, err, text) in self.log.iter().skip(skip).filter(|l| l.0 * NANOS + l.1 >= since) {
            let line = format!("{}.{n:09}Z {text}\n", iso(*s));
            let o = &mut out[usize::from(*err)];
            if self.max_bytes > 0 && o.len() + line.len() > self.max_bytes {
                cut = true;
                continue;
            }
            if !cut {
                o.push_str(&line);
            }
        }
        let [stdout, stderr] = out;
        Ok(Output { stdout, stderr, cut })
    }
}

fn iso(s: i64) -> String {
    let d = s - T0 + 36_000;
    format!("2026-01-{:02}T{:02}:{:02}:{:02}", 10 + d / 86_400, d % 86_400 / 3600, d % 3600 / 60, d % 60)
}

/// Lê e aplica os pontos de leitura, como o banco faria.
fn pass(id: &str, f: &Fake, cur: &mut HashMap<String, String>, sec: i64, known: bool) -> Piece {
    let p = container(id, "docker:web", known, true, cur, T0 + sec, &|a| f.run(a)).unwrap();
    cur.extend(p.cursors.iter().cloned());
    p
}

#[test]
fn reler_nao_soma_e_linhas_iguais_no_mesmo_horario_contam() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    f.same(0, "ERROR caiu", 3);
    assert_eq!(pass("a", &f, &mut cur, 60, false).events.len(), 3);
    assert_eq!(pass("a", &f, &mut cur, 90, true).events.len(), 0);
    // Mais duas idênticas, no mesmo nanossegundo das já contadas.
    f.same(0, "ERROR caiu", 2);
    let p = pass("a", &f, &mut cur, 120, true);
    assert_eq!((p.events.len(), p.gap), (2, false));
    f.say(125, false, "INFO segue");
    f.say(126, false, "ERROR caiu");
    let p = pass("a", &f, &mut cur, 150, true);
    assert_eq!((p.events.len(), p.gap), (1, false));
    assert_eq!(p.events[0].at, Some(T0 + 126));
    // O nome vai depois do `--`, nunca como opção.
    assert!(f.asked.borrow().iter().all(|a| a[a.len() - 2..] == ["--", "a"]));
}

#[test]
fn stdout_no_meio_nao_parte_o_stack_trace() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    f.say(0, true, "TypeError: x");
    f.say(0, false, "GET / 200");
    f.say(0, true, "    at a (/app/a.js:1:2)");
    f.say(0, false, "ERROR outro");
    f.say(0, true, "    at b (/app/b.js:1:2)");
    let p = pass("a", &f, &mut cur, 60, false);
    assert_eq!(p.events.len(), 2);
    assert!(p.events.iter().any(|e| e.sample == "TypeError: x\n    at a (/app/a.js:1:2)\n    at b (/app/b.js:1:2)"));
}

#[test]
fn stack_trace_ainda_sendo_escrito_espera_a_proxima_leitura() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    f.say(0, true, "INFO ok\nERROR velho");
    pass("a", &f, &mut cur, 60, false);
    f.say(100, true, "TypeError: x\n    at a (/app/a.js:1:2)");
    assert_eq!(pass("a", &f, &mut cur, 100, true).events.len(), 0);
    f.say(100, true, "    at b (/app/b.js:1:2)");
    let p = pass("a", &f, &mut cur, 130, true);
    assert_eq!((p.events.len(), p.gap), (1, false));
    assert!(p.events[0].sample.contains("b.js"));
    assert_eq!(pass("a", &f, &mut cur, 160, true).events.len(), 0);
}

#[test]
fn primeira_leitura_com_um_bloco_a_espera_nao_volta_ao_comeco() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    for i in 0..600 {
        f.say(i, false, "ERROR antigo");
    }
    f.say(1000, true, "ERROR agora");
    let first = pass("a", &f, &mut cur, 1000, false);
    assert_eq!(first.events.len(), 499);
    let p = pass("a", &f, &mut cur, 1030, true);
    assert_eq!(p.events.iter().map(|e| e.message.as_str()).collect::<Vec<_>>(), ["agora"]);
}

#[test]
fn leitura_cortada_e_log_girado_viram_buraco() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    f.say(0, false, "ERROR a");
    pass("a", &f, &mut cur, 60, false);
    for _ in 0..LINES + 10 {
        f.say(100, false, "ERROR b");
    }
    let p = pass("a", &f, &mut cur, 200, true);
    assert_eq!((p.events.len(), p.gap), (LINES, true));
    assert!(!pass("a", &f, &mut cur, 230, true).gap);
    // O Docker girou o próprio arquivo: a última linha contada não existe mais.
    f.log.clear();
    f.say(300, false, "ERROR c");
    let p = pass("a", &f, &mut cur, 400, true);
    assert_eq!((p.events.len(), p.gap), (1, true));

    // Teto de bytes: o que não coube fica para a próxima, sem perder nem repetir.
    let (mut f, mut cur) = (Fake { max_bytes: 400, ..Default::default() }, HashMap::new());
    f.say(0, false, "INFO x");
    pass("a", &f, &mut cur, 60, false);
    for i in 0..25 {
        f.say(100 + i, i % 5 == 0, "ERROR b");
    }
    let mut n = 0;
    for i in 0..12 {
        let p = pass("a", &f, &mut cur, 200 + i * 30, true);
        assert!(!p.gap);
        n += p.events.len();
    }
    assert_eq!(n, 25);
}

#[test]
fn container_recriado_e_lido_inteiro_e_parado_uma_vez_so() {
    let (mut f, mut cur) = (Fake::default(), HashMap::new());
    f.say(0, false, "ERROR a");
    pass("a", &f, &mut cur, 60, false);
    let mut novo = Fake::default();
    for _ in 0..700 {
        novo.say(100, false, "ERROR b");
    }
    let p = pass("b", &novo, &mut cur, 200, true);
    assert_eq!((p.events.len(), p.gap), (700, false));

    f.say(150, false, "ERROR fim");
    let stop = |cur: &mut HashMap<String, String>| {
        let p = container("a", "docker:web", true, false, cur, T0 + 300, &|a| f.run(a)).unwrap();
        cur.extend(p.cursors.iter().cloned());
        p.events.len()
    };
    assert_eq!(stop(&mut cur), 1);
    let asked = f.asked.borrow().len();
    assert_eq!(stop(&mut cur), 0);
    assert_eq!(f.asked.borrow().len(), asked, "parado e já lido: nem chama o docker");
}

#[test]
fn journal_conta_por_segundo() {
    let text = RefCell::new(String::from("2026-01-10T10:00:00+0000 vps app[12]: ERROR a\n2026-01-10T10:00:00+0000 vps app[12]: ERROR a\n"));
    let mut cur = HashMap::new();
    let mut read = |now: i64| {
        let p = journal("unit:app", &cur, T0 + now, &|_, _| Ok(Output { stdout: text.borrow().clone(), stderr: String::new(), cut: false })).unwrap();
        cur.extend(p.cursors.iter().cloned());
        (p.events.len(), p.gap)
    };
    assert_eq!(read(30), (2, false));
    text.borrow_mut().push_str("2026-01-10T10:00:00+0000 vps app[12]: ERROR a\n2026-01-10T10:00:09+0000 vps app[12]: TypeError: y\n");
    assert_eq!(read(60), (2, false));
    assert_eq!(read(90), (0, false));
}

// Arquivos -----------------------------------------------------------------------------------------

#[derive(Default)]
struct Disk {
    /// nome -> (número no disco, conteúdo, data)
    files: HashMap<String, (u32, Vec<u8>, i64)>,
    next: u32,
    /// Como no servidor: a identidade é só o nome.
    by_name: bool,
    reads: Cell<usize>,
}

impl Disk {
    fn write(&mut self, name: &str, text: &str, sec: i64) {
        let next = &mut self.next;
        let f = self.files.entry(name.into()).or_insert_with(|| {
            *next += 1;
            (*next, Vec::new(), 0)
        });
        f.1.extend(text.as_bytes());
        f.2 = T0 + sec;
    }
    fn rename(&mut self, from: &str, to: &str) {
        let f = self.files.remove(from).unwrap();
        self.files.insert(to.into(), f);
    }
    fn entries(&self) -> Vec<Entry> {
        let mut all: Vec<Entry> = self
            .files
            .iter()
            .map(|(n, f)| Entry { key: if self.by_name { n.clone() } else { f.0.to_string() }, name: n.clone(), size: f.1.len() as u64, modified: f.2 })
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }
    fn pass(&self, cur: &mut HashMap<String, String>, last: Option<i64>, now: i64) -> (Vec<String>, bool) {
        let read = |e: &Entry, from: u64, n: u64| {
            self.reads.set(self.reads.get() + 1);
            let b = &self.files[&e.name].1;
            Ok(b[(from as usize).min(b.len())..((from + n) as usize).min(b.len())].to_vec())
        };
        let r = Reader { read: &read, max_bytes: 2000, max_files: 8 };
        let p = files(&self.entries(), cur, "file:logs", last.map(|s| T0 + s), T0 + now, &r).unwrap();
        for g in &p.gone {
            cur.remove(g);
        }
        cur.extend(p.cursors.iter().cloned());
        (p.events.into_iter().map(|e| e.message).collect(), p.gap)
    }
}

fn erro(m: &str) -> String {
    format!("[2026-01-10 10:00:00] local.ERROR: {m}\n")
}

fn got(names: &[&str], gap: bool) -> (Vec<String>, bool) {
    (names.iter().map(|s| s.to_string()).collect(), gap)
}

#[test]
fn arquivo_que_cresce_conta_so_o_novo() {
    for by_name in [false, true] {
        let (mut d, mut cur) = (Disk { by_name, ..Default::default() }, HashMap::new());
        d.write("laravel.log", &erro("a"), 0);
        assert_eq!(d.pass(&mut cur, None, 30), got(&["a"], false));
        let n = d.reads.get();
        assert_eq!(d.pass(&mut cur, Some(30), 60), got(&[], false));
        assert_eq!(d.reads.get(), n, "sem mudança, nem abre o arquivo");
        // Linha pela metade: espera o resto.
        d.write("laravel.log", "[2026-01-10 10:00:00] local.ERROR: b", 70);
        assert_eq!(d.pass(&mut cur, Some(60), 75), got(&[], false));
        d.write("laravel.log", " inteiro\n", 80);
        assert_eq!(d.pass(&mut cur, Some(75), 100), got(&["b inteiro"], false));
    }
}

#[test]
fn rotacao_por_renomear_e_por_copiar() {
    for by_name in [false, true] {
        // app.log -> app.log.1, e um app.log novo.
        let (mut d, mut cur) = (Disk { by_name, ..Default::default() }, HashMap::new());
        d.write("app.log", &erro("a"), 0);
        d.pass(&mut cur, None, 30);
        d.write("app.log", &erro("fim do antigo"), 40);
        d.rename("app.log", "app.log.1");
        d.write("app.log", &erro("novo"), 50);
        let (mut all, gap) = d.pass(&mut cur, Some(30), 60);
        all.sort();
        assert_eq!((all, gap), got(&["fim do antigo", "novo"], false), "por nome: {by_name}");
        assert_eq!(d.pass(&mut cur, Some(60), 90), got(&[], false));

        // copytruncate: o conteúdo é copiado e o original zerado.
        d.write("app.log", &erro("resto"), 95);
        let copy = String::from_utf8(d.files["app.log"].1.clone()).unwrap();
        d.files.remove("app.log.1");
        d.write("app.log.1", &copy, 96);
        d.files.get_mut("app.log").unwrap().1.clear();
        d.write("app.log", &erro("z"), 100);
        let (mut all, gap) = d.pass(&mut cur, Some(90), 120);
        all.sort();
        assert_eq!((all, gap), got(&["resto", "z"], false), "por nome: {by_name}");
        assert_eq!(d.pass(&mut cur, Some(120), 150), got(&[], false));
    }
}

#[test]
fn truncado_sem_copia_vira_buraco() {
    let (mut d, mut cur) = (Disk::default(), HashMap::new());
    d.write("app.log", &(erro("a") + &erro("b")), 0);
    d.pass(&mut cur, None, 30);
    d.files.get_mut("app.log").unwrap().1.clear();
    d.write("app.log", &erro("c"), 40);
    assert_eq!(d.pass(&mut cur, Some(30), 60), got(&["c"], true));
    // Reescrito maior que antes: o tamanho não denuncia, a marca sim.
    d.files.get_mut("app.log").unwrap().1.clear();
    d.write("app.log", &(erro("d") + &erro("e") + &erro("f")), 70);
    assert_eq!(d.pass(&mut cur, Some(60), 90), got(&["d", "e", "f"], true));
}

#[test]
fn log_diario_vira_a_meia_noite() {
    for by_name in [false, true] {
        let (mut d, mut cur) = (Disk { by_name, ..Default::default() }, HashMap::new());
        for day in 1..=9 {
            d.write(&format!("laravel-2026-01-0{day}.log"), &erro("velho"), day * 86_400 - 864_000);
        }
        d.write("laravel-2026-01-10.log", &erro("a"), 0);
        // Só os três mais recentes entram; os outros contam como lidos.
        assert_eq!(d.pass(&mut cur, None, 30).0.len(), 3);
        d.write("laravel-2026-01-10.log", &erro("ultimo do dia"), 50);
        d.write("laravel-2026-01-11.log", &erro("primeiro do dia"), 55);
        let (mut all, gap) = d.pass(&mut cur, Some(30), 60);
        all.sort();
        assert_eq!((all, gap), got(&["primeiro do dia", "ultimo do dia"], false));
        // Um arquivo antigo que reapareceu não é novidade.
        d.write("laravel-2025-12-01.log", &erro("antiquissimo"), -9_000_000);
        assert_eq!(d.pass(&mut cur, Some(60), 90), got(&[], false));
    }
}

#[test]
fn arquivo_grande_binario_e_apagado() {
    let (mut d, mut cur) = (Disk::default(), HashMap::new());
    d.write("app.log", &erro("a"), 0);
    d.pass(&mut cur, None, 30);
    d.write("app.log", &erro("b").repeat(100), 40);
    let (all, gap) = d.pass(&mut cur, Some(30), 60);
    assert!(gap && all.len() > 30 && all.len() < 60, "só o fim: {}", all.len());
    assert_eq!(d.pass(&mut cur, Some(60), 90), got(&[], false));
    d.write("app.log", "ERROR x\0\0\0\n", 95);
    assert_eq!(d.pass(&mut cur, Some(90), 120), got(&[], false));
    // Uma linha sem fim maior que o teto não prende a leitura.
    d.write("app.log", &"x".repeat(5000), 125);
    d.pass(&mut cur, Some(120), 150);
    d.write("app.log", &format!("\n{}", erro("depois")), 155);
    assert_eq!(d.pass(&mut cur, Some(150), 180).0, ["depois"]);
    d.files.clear();
    assert_eq!(d.pass(&mut cur, Some(180), 210), got(&[], false));
    assert!(cur.is_empty());
}

#[test]
fn horario_sem_fuso_segue_a_data_do_arquivo() {
    // O app escreve no horário de Brasília; o arquivo foi alterado às 13:00:05 UTC.
    let mut lines = vec![Line { at: None, text: "[2026-01-10 10:00:00] a".into() }, Line { at: None, text: "  resto".into() }];
    date(&mut lines, T0 + 3 * 3600 + 5, None, T0 + 4 * 3600);
    assert_eq!(lines[0].at, Some(T0 + 3 * 3600));
    assert_eq!(lines[1].at, lines[0].at);
}
