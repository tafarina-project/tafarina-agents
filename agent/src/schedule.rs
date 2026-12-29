use std::time::{Duration, Instant, SystemTime};

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);
pub const FIRST_RETRY: Duration = Duration::from_secs(5 * 60);
pub const MAX_RETRY: Duration = HOUR;
pub const DEFAULT_INTERVAL_HOURS: u32 = 24;
const JITTER: f64 = 0.10;

/// Rythme d'envoi (CFG-61) : un rapport au démarrage, puis à l'intervalle rendu par l'API
/// (24 heures par défaut, de 1 à 168) avec un aléa de 10 % ; sans réseau, de nouvelles
/// tentatives à délai croissant — 5 minutes, doublé jusqu'à 1 heure. Aucun relevé n'est mis en
/// file : chaque tentative envoie un relevé du moment, le seul gardé.
pub struct Schedule {
    interval_hours: u32,
    failures: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { interval_hours: DEFAULT_INTERVAL_HOURS, failures: 0 }
    }
}

impl Schedule {
    /// L'intervalle courant, sans aléa.
    pub fn interval(&self) -> Duration {
        HOUR * self.interval_hours
    }

    /// Après un rapport accepté : l'intervalle de l'API, à 10 % près ; hors de 1 à 168, le précédent est gardé.
    pub fn after_success(&mut self, interval_hours: Option<i64>) -> Duration {
        self.failures = 0;
        if let Some(hours @ 1..=168) = interval_hours {
            self.interval_hours = hours as u32;
        }
        self.interval().mul_f64(1.0 + JITTER * (2.0 * fastrand::f64() - 1.0))
    }

    /// Après un échec réseau ou serveur : 5, 10, 20, 40 minutes, puis 1 heure.
    pub fn after_failure(&mut self) -> Duration {
        let delay = FIRST_RETRY * 2u32.pow(self.failures.min(10));
        self.failures = self.failures.saturating_add(1);
        delay.min(MAX_RETRY)
    }

    /// 429 : le délai indiqué par l'API (`Retry-After`), une minute au moins ; sans indication, comme un échec.
    pub fn after_too_many(&mut self, retry_after: Option<Duration>) -> Duration {
        match retry_after {
            Some(delay) => delay.max(MINUTE),
            None => self.after_failure(),
        }
    }
}

/// Échéance qui court aussi pendant la veille du poste : l'horloge monotone s'y arrête, celle du
/// système non. Un portable mis en veille chaque soir rapporte ainsi à l'intervalle prévu.
pub struct Deadline {
    started: Instant,
    started_at: SystemTime,
    delay: Duration,
}

impl Deadline {
    pub fn after(delay: Duration) -> Self {
        Self { started: Instant::now(), started_at: SystemTime::now(), delay }
    }

    /// Prochaine attente, une minute au plus ; rien si l'échéance est passée.
    pub fn next_wait(&self) -> Option<Duration> {
        self.wait_given(self.started.elapsed(), self.started_at.elapsed().ok())
    }

    fn wait_given(&self, monotonic: Duration, wall: Option<Duration>) -> Option<Duration> {
        // Horloge du système reculée : l'horloge monotone suffit.
        let elapsed = wall.map_or(monotonic, |w| w.max(monotonic));
        let left = self.delay.checked_sub(elapsed).filter(|left| !left.is_zero())?;
        Some(left.min(MINUTE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hours(delay: Duration) -> f64 {
        delay.as_secs_f64() / 3600.0
    }

    #[test]
    fn cfg_61_intervalle_de_l_api_a_dix_pour_cent_pres() {
        let mut schedule = Schedule::default();
        let delays: Vec<f64> = (0..500).map(|_| hours(schedule.after_success(Some(24)))).collect();
        assert!(delays.iter().all(|d| (21.6..=26.4).contains(d)));
        let spread = delays.iter().cloned().fold(f64::MIN, f64::max) - delays.iter().cloned().fold(f64::MAX, f64::min);
        assert!(spread > 3.0, "l'aléa étale les envois");

        assert!((5.4..=6.6).contains(&hours(schedule.after_success(Some(6)))));
        // Hors de 1 à 168 : la valeur précédente est gardée.
        for refused in [Some(0), Some(-1), Some(500), None] {
            assert!((5.4..=6.6).contains(&hours(schedule.after_success(refused))));
        }
    }

    #[test]
    fn cfg_61_sans_reseau_delai_croissant_de_5_minutes_a_1_heure() {
        let mut schedule = Schedule::default();
        let minutes: Vec<u64> = (0..7).map(|_| schedule.after_failure().as_secs() / 60).collect();
        assert_eq!(minutes, [5, 10, 20, 40, 60, 60, 60]);
        // Un rapport accepté remet le compteur à zéro.
        schedule.after_success(Some(24));
        assert_eq!(schedule.after_failure(), FIRST_RETRY);

        // 429 : le délai de l'API, une minute au moins ; sans délai, comme un échec.
        assert_eq!(schedule.after_too_many(Some(Duration::from_secs(20))), MINUTE);
        assert_eq!(schedule.after_too_many(Some(25 * MINUTE)), 25 * MINUTE);
        assert_eq!(schedule.after_too_many(None), 10 * MINUTE);
    }

    #[test]
    fn cfg_61_l_echeance_court_pendant_la_veille() {
        let deadline = Deadline::after(HOUR);
        assert_eq!(deadline.wait_given(Duration::ZERO, Some(Duration::ZERO)), Some(MINUTE));
        assert_eq!(deadline.wait_given(59 * MINUTE + MINUTE / 2, None), Some(MINUTE / 2));
        // Deux minutes éveillé, deux heures à l'horloge : le poste a dormi, l'échéance est passée.
        assert_eq!(deadline.wait_given(2 * MINUTE, Some(2 * HOUR)), None);
        assert_eq!(deadline.wait_given(HOUR, None), None);
        assert_eq!(Deadline::after(Duration::ZERO).next_wait(), None);
    }
}
