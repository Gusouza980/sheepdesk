//! A cota da assinatura do Claude, como o Claude Code a informa em cada resposta (docs/plano-fila-de-tarefas.md).
//! O aviso vem uma vez por chamada, logo no começo: numa tarefa longa ele já está velho quando ela termina.

use crate::ai_usage::limits::LimitWindow;
use serde::Serialize;
use serde_json::Value;

/// Depois disto, vale consultar de novo se a leitura ainda deixava passar.
const FRESH: i64 = 5 * 60;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Window {
    /// five_hour ou seven_day. As de um modelo só ficam de fora: a tarefa pode usar outro.
    pub kind: &'static str,
    pub percent: f64,
    pub resets_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Quota {
    pub at: i64,
    pub windows: Vec<Window>,
    /// As respostas já saem dos créditos pagos além da assinatura.
    pub extra: bool,
    /// A chamada foi recusada pela cota.
    pub refused: bool,
    /// Quando renova a janela que decidiu esta resposta.
    resets_at: i64,
}

impl Quota {
    pub fn read(line: &str, now: i64) -> Option<Quota> {
        if !line.contains("rate_limit_event") {
            return None;
        }
        let e: Value = serde_json::from_str(line).ok()?;
        let info = &e["rate_limit_info"];
        if e["type"] != "rate_limit_event" || !info.is_object() {
            return None;
        }
        let window = |kind: &'static str| {
            let w = &info["unifiedWindows"][kind];
            Some(Window { kind, percent: w["utilization"].as_f64()? * 100.0, resets_at: w["resetsAt"].as_i64()? })
        };
        Some(Quota {
            at: now,
            windows: ["five_hour", "seven_day"].into_iter().filter_map(window).collect(),
            extra: info["isUsingOverage"] == true,
            refused: info["status"] == "rejected",
            resets_at: info["resetsAt"].as_i64().unwrap_or(0),
        })
    }

    /// A mesma cota, lida pela consulta de limites do app.
    pub fn asked(all: &[LimitWindow], at: i64, before: Option<&Quota>) -> Quota {
        let kinds = [("five_hour", ts!("5 horas", "5 hours")), ("seven_day", ts!("Semanal", "Weekly"))];
        let windows = kinds.into_iter().filter_map(|(kind, label)| {
            let w = all.iter().find(|w| w.label == label)?;
            Some(Window { kind, percent: w.used_percent, resets_at: w.resets_at? })
        });
        // A consulta não diz se o uso extra está valendo: continua o que a última resposta disse.
        let kept = before.filter(|q| q.on_extra(at));
        Quota { at, windows: windows.collect(), extra: kept.is_some(), refused: false, resets_at: kept.map_or(0, |q| q.resets_at) }
    }

    pub fn fresh(&self, now: i64) -> bool {
        (0..FRESH).contains(&(now - self.at))
    }

    /// Quando renova o que já passou de `percent`. O uso só cresce até renovar, então uma leitura velha ainda vale.
    pub fn over(&self, percent: f64, now: i64) -> Option<i64> {
        self.windows.iter().filter(|w| w.resets_at > now && w.percent + 0.05 >= percent).map(|w| w.resets_at).max()
    }

    /// Numa cota esgotada, quando dá para voltar. `None`: não se sabe, e o app não adivinha.
    pub fn back_at(&self, now: i64) -> Option<i64> {
        if self.refused && self.resets_at > now { Some(self.resets_at) } else { self.over(99.5, now) }
    }

    pub fn on_extra(&self, now: i64) -> bool {
        self.extra && self.resets_at > now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A linha é a que o Claude Code devolveu na prova, sem os identificadores.
    const LINE: &str = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1000,"rateLimitType":"five_hour","overageStatus":"rejected","isUsingOverage":false,"unifiedWindows":{"five_hour":{"utilization":0.91,"resetsAt":1000,"status":"allowed"},"seven_day":{"utilization":0.29,"resetsAt":9000,"status":"allowed"}}}}"#;

    #[test]
    fn le_a_cota_que_vem_na_resposta() {
        let q = Quota::read(LINE, 10).unwrap();
        assert_eq!((q.over(90.0, 10), q.over(95.0, 10), q.over(29.0, 10)), (Some(1000), None, Some(9000)));
        // Depois de renovar, a leitura antiga não segura mais nada.
        assert_eq!(q.over(90.0, 1000), None);
        assert!(!q.on_extra(10) && !q.refused && q.back_at(10).is_none());
        assert!(q.fresh(300) && !q.fresh(310) && !q.fresh(5));

        let refused = Quota::read(&LINE.replacen("allowed", "rejected", 1), 10).unwrap();
        assert_eq!((refused.back_at(10), refused.back_at(1000)), (Some(1000), None));
        let extra = Quota::read(&LINE.replace("Overage\":false", "Overage\":true"), 10).unwrap();
        assert!(extra.on_extra(10) && !extra.on_extra(1000));

        assert!(Quota::read(r#"{"type":"assistant","message":"rate_limit_event rejected"}"#, 1).is_none());
        // Quem usa chave de API não recebe as janelas.
        let bare = Quota::read(r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}"#, 1).unwrap();
        assert!(bare.refused && bare.windows.is_empty() && bare.back_at(1).is_none());
    }

    #[test]
    fn a_consulta_completa_a_leitura() {
        let w = |label: &str, used_percent, resets_at| LimitWindow { label: label.into(), used_percent, resets_at };
        let all = [w("5 horas", 95.0, Some(1000)), w("Semanal", 40.0, None), w("Semanal · Opus", 100.0, Some(9000))];
        let extra = Quota::read(&LINE.replace("Overage\":false", "Overage\":true"), 10).unwrap();
        let q = Quota::asked(&all, 500, Some(&extra));
        assert_eq!((q.windows.len(), q.over(90.0, 500), q.on_extra(500)), (1, Some(1000), true));
        assert!(!Quota::asked(&all, 500, None).extra);
    }
}
