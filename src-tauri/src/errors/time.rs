//! Horário das linhas de log: os formatos comuns, lidos à mão.

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// Segundos desde 1970. Sem fuso na linha, é o horário como está escrito.
    pub secs: i64,
    pub nanos: u32,
    pub zoned: bool,
}

pub fn epoch(y: i64, m: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    days * 86_400 + h * 3600 + mi * 60 + s
}

struct Scan<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Scan<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }
    fn eat(&mut self, options: &[char]) -> bool {
        match self.rest().chars().next() {
            Some(c) if options.contains(&c) => {
                self.i += c.len_utf8();
                true
            }
            _ => false,
        }
    }
    fn num(&mut self, min: usize, max: usize) -> Option<i64> {
        let n = self.rest().bytes().take(max).take_while(u8::is_ascii_digit).count();
        let v = (n >= min).then(|| self.rest()[..n].parse().ok()).flatten();
        self.i += if v.is_some() { n } else { 0 };
        v
    }
    fn month(&mut self) -> Option<i64> {
        let word = self.rest().get(..3)?.to_ascii_lowercase();
        let m = MONTHS.iter().position(|x| *x == word)?;
        self.i += 3;
        Some(m as i64 + 1)
    }
    fn clock(&mut self) -> Option<(i64, i64, i64, u32)> {
        let h = self.num(1, 2)?;
        self.eat(&[':']).then_some(())?;
        let m = self.num(2, 2)?;
        self.eat(&[':']).then_some(())?;
        let s = self.num(2, 2)?;
        if h > 23 || m > 59 || s > 60 {
            return None;
        }
        let mut nanos = 0;
        let at = self.i;
        if self.eat(&['.', ',']) {
            let n = self.rest().bytes().take_while(u8::is_ascii_digit).count();
            if n == 0 {
                self.i = at;
            } else {
                nanos = format!("{:0<9}", &self.rest()[..n.min(9)]).parse().unwrap_or(0);
                self.i += n;
            }
        }
        Some((h, m, s, nanos))
    }
    /// `Z`, ` UTC`, `+0000`, `-03:00`. Outras siglas são puladas sem valer como fuso.
    fn zone(&mut self) -> Option<i64> {
        let r = self.rest();
        if r.starts_with('Z') {
            self.i += 1;
            return Some(0);
        }
        let t = r.trim_start_matches(' ');
        let pad = r.len() - t.len();
        if (t.starts_with("UTC") || t.starts_with("GMT")) && !t[3..].starts_with(|c: char| c.is_alphanumeric()) {
            self.i += pad + 3;
            return Some(0);
        }
        let b = t.as_bytes();
        if matches!(b.first(), Some(b'+' | b'-')) && b.len() >= 3 && b[1].is_ascii_digit() && b[2].is_ascii_digit() {
            let sign = if b[0] == b'-' { -1 } else { 1 };
            let h = i64::from(b[1] - b'0') * 10 + i64::from(b[2] - b'0');
            let m = usize::from(b.get(3) == Some(&b':')) + 3;
            let (minutes, len) = match (b.get(m), b.get(m + 1)) {
                (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => (i64::from(x - b'0') * 10 + i64::from(y - b'0'), m + 2),
                _ => (0, 3),
            };
            // "2026-01-01 10:00:00 -12 itens": sem minutos e com espaço não é fuso.
            if pad == 0 || len > 3 {
                self.i += pad + len;
                return Some(sign * (h * 3600 + minutes * 60));
            }
        }
        None
    }
}

/// O horário no começo da linha e o que vem depois. `now` completa o ano que o syslog não escreve.
pub fn leading(line: &str, now: i64) -> Option<(Stamp, &str)> {
    let mut p = Scan { s: line, i: 0 };
    let bracket = p.eat(&['[']);
    let start = p.i;
    let done = |mut p: Scan<'_>, (y, m, d): (i64, i64, i64), t: (i64, i64, i64, u32), zone: Option<i64>| -> Option<(Stamp, usize)> {
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1970..=2200).contains(&y) {
            return None;
        }
        if bracket {
            // "[2026-01-01 10:00:00 #1]": pula até o fim do colchete, se estiver perto. Se houver
            // mais texto dentro (o Celery põe o nível ali), fica para a leitura do nível.
            p.eat(&[']']);
        }
        Some((Stamp { secs: epoch(y, m, d, t.0, t.1, t.2) - zone.unwrap_or(0), nanos: t.3, zoned: zone.is_some() }, p.i))
    };
    let year_of = |m: i64, d: i64| {
        let y = 1970 + now / 31_556_952;
        // Em janeiro, uma linha de dezembro é do ano passado.
        if epoch(y, m, d, 0, 0, 0) > now + 2 * 86_400 { y - 1 } else { y }
    };
    let found = (|| {
        // 2026-01-31T10:00:00.123Z, 2026/01/31 10:00:00
        if let Some(y) = p.num(4, 4) {
            p.eat(&['-', '/']).then_some(())?;
            let m = p.num(2, 2)?;
            p.eat(&['-', '/']).then_some(())?;
            let d = p.num(2, 2)?;
            p.eat(&['T', ' ']).then_some(())?;
            let t = p.clock()?;
            let z = p.zone();
            return done(p, (y, m, d), t, z);
        }
        // 31-Jan-2026 10:00:00
        if let Some(d) = p.num(1, 2) {
            p.eat(&['-', '/', ' ']).then_some(())?;
            let m = p.month()?;
            p.eat(&['-', '/', ' ']).then_some(())?;
            let y = p.num(4, 4)?;
            p.eat(&[' ', ':']).then_some(())?;
            let t = p.clock()?;
            let z = p.zone();
            return done(p, (y, m, d), t, z);
        }
        // Jan 31 10:00:00 (syslog), Fri Jan 31 10:00:00.1 2026 (apache)
        if p.rest().get(..3).is_some_and(|w| ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].contains(&w.to_ascii_lowercase().as_str())) {
            p.i += 3;
            p.eat(&[' ']).then_some(())?;
        }
        let m = p.month()?;
        while p.eat(&[' ']) {}
        let d = p.num(1, 2)?;
        p.eat(&[' ']).then_some(())?;
        let t = p.clock()?;
        let at = p.i;
        let y = match p.eat(&[' ']).then(|| p.num(4, 4)).flatten() {
            Some(y) if (1970..2200).contains(&y) => y,
            _ => {
                p.i = at;
                year_of(m, d)
            }
        };
        done(p, (y, m, d), t, None)
    })();
    if let Some((stamp, end)) = found {
        return Some((stamp, line[end..].trim_start()));
    }
    // Só a hora: serve para achar o nível, não para datar.
    let mut p = Scan { s: line, i: start };
    p.clock()?;
    if bracket {
        p.eat(&[']']);
    }
    let rest = &line[p.i..];
    (rest.is_empty() || rest.starts_with([' ', '|', ']'])).then(|| (Stamp { secs: 0, nanos: 0, zoned: false }, rest.trim_start()))
}
