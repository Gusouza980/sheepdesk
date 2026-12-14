//! Impede o WSL de desligar por ociosidade enquanto há containers rodando.

use crate::runner;
use std::collections::HashMap;
use std::process::Child;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Awake(Arc<Mutex<HashMap<String, Child>>>);

impl Awake {
    pub fn set(&self, distro: &str, wanted: bool) {
        let mut held = self.0.lock().unwrap();
        let alive = held.get_mut(distro).is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if wanted && !alive {
            if let Ok(child) = runner::hold_distro(distro) {
                held.insert(distro.to_string(), child);
            }
        } else if !wanted {
            if let Some(child) = held.remove(distro) {
                release(child);
            }
        }
    }

    /// Solta as distros que não têm mais projeto cadastrado.
    pub fn retain(&self, used: &[&str]) {
        let mut held = self.0.lock().unwrap();
        let unused: Vec<String> = held.keys().filter(|d| !used.contains(&d.as_str())).cloned().collect();
        unused.iter().filter_map(|d| held.remove(d)).for_each(release);
    }

    pub fn active(&self) -> bool {
        !self.0.lock().unwrap().is_empty()
    }

    pub fn release_all(&self) {
        self.0.lock().unwrap().drain().for_each(|(_, child)| release(child));
    }
}

fn release(mut child: Child) {
    // Fechar a entrada encerra o `cat`; o kill cobre o caso de ele não responder.
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
}
