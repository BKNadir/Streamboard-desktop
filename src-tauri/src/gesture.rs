//! Moteur de gestes indépendant de la plateforme.
//!
//! Il reçoit des appuis/relâchements horodatés et des crans de molette, et
//! produit des gestes : clic simple, double, triple, appui long, rafale de
//! molette. Pas de thread ni d'horloge ici : l'appelant fournit `now` et
//! rappelle `tick()` à l'échéance donnée par `next_deadline()`. Ça le rend
//! entièrement testable.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

/// Ce que l'appelant sait des gestes liés à une entrée, pour savoir quand
/// trancher (attendre un double clic ou non, déclencher l'appui long ou non).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Profile {
    /// Nombre de clics maximum lié (1, 2 ou 3).
    pub max_clicks: u8,
    /// Un appui long est lié.
    pub has_long: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out<K> {
    /// `n` clics (1 = simple, 2 = double, 3 = triple).
    Clicks(K, u8),
    Long(K),
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub long_press: Duration,
    pub multi_click: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            long_press: Duration::from_millis(400),
            multi_click: Duration::from_millis(400),
        }
    }
}

#[derive(Debug, Default)]
struct KeyState {
    down_at: Option<Instant>,
    long_fired: bool,
    clicks: u8,
    /// Échéance pour clore une série de clics.
    resolve_at: Option<Instant>,
}

pub struct GestureEngine<K> {
    timing: Timing,
    keys: HashMap<K, KeyState>,
}

impl<K: Copy + Eq + Hash> GestureEngine<K> {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            keys: HashMap::new(),
        }
    }

    pub fn down(&mut self, key: K, now: Instant) {
        let st = self.keys.entry(key).or_default();
        if st.down_at.is_some() {
            return; // répétition automatique du clavier
        }
        st.down_at = Some(now);
        st.long_fired = false;
        st.resolve_at = None;
    }

    pub fn up(&mut self, key: K, profile: Profile, now: Instant) -> Vec<Out<K>> {
        let mut out = Vec::new();
        let multi = self.timing.multi_click;
        let Some(st) = self.keys.get_mut(&key) else {
            return out;
        };
        if st.down_at.take().is_none() {
            return out;
        }
        if st.long_fired {
            st.long_fired = false;
            st.clicks = 0;
            return out;
        }
        st.clicks += 1;
        let max = profile.max_clicks.max(1);
        if st.clicks >= max {
            out.push(Out::Clicks(key, st.clicks));
            st.clicks = 0;
            st.resolve_at = None;
        } else {
            st.resolve_at = Some(now + multi);
        }
        out
    }

    /// Fait avancer les minuteries : appui long atteint, série de clics close.
    pub fn tick(&mut self, now: Instant, profile_of: impl Fn(K) -> Profile) -> Vec<Out<K>> {
        let mut out = Vec::new();
        let long = self.timing.long_press;
        for (&key, st) in self.keys.iter_mut() {
            if let Some(down) = st.down_at {
                if !st.long_fired
                    && st.clicks == 0
                    && now >= down + long
                    && profile_of(key).has_long
                {
                    st.long_fired = true;
                    out.push(Out::Long(key));
                }
            }
            if let Some(at) = st.resolve_at {
                if st.down_at.is_none() && now >= at {
                    if st.clicks > 0 {
                        out.push(Out::Clicks(key, st.clicks));
                    }
                    st.clicks = 0;
                    st.resolve_at = None;
                }
            }
        }
        self.keys
            .retain(|_, st| st.down_at.is_some() || st.resolve_at.is_some());
        out
    }

    pub fn next_deadline(&self, profile_of: impl Fn(K) -> Profile) -> Option<Instant> {
        let long = self.timing.long_press;
        self.keys
            .iter()
            .filter_map(|(&k, st)| {
                let l = match st.down_at {
                    Some(d) if !st.long_fired && st.clicks == 0 && profile_of(k).has_long => {
                        Some(d + long)
                    }
                    _ => None,
                };
                match (l, st.resolve_at) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                }
            })
            .min()
    }
}

/// Compte les crans de molette en rafale : déclenche quand `notches` crans
/// arrivent en moins de `window`.
#[derive(Debug, Default)]
pub struct WheelBurst {
    start: Option<Instant>,
    count: u32,
}

impl WheelBurst {
    pub fn notch(&mut self, now: Instant, notches: u32, window: Duration) -> bool {
        match self.start {
            Some(s) if now.duration_since(s) <= window => self.count += 1,
            _ => {
                self.start = Some(now);
                self.count = 1;
            }
        }
        if self.count >= notches.max(1) {
            self.start = None;
            self.count = 0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: u8 = 1;
    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }
    fn single_long() -> Profile {
        Profile {
            max_clicks: 1,
            has_long: true,
        }
    }

    #[test]
    fn single_click_fires_on_release_without_delay() {
        let mut e = GestureEngine::new(Timing::default());
        let t = Instant::now();
        e.down(K, t);
        assert_eq!(e.up(K, single_long(), t + ms(100)), vec![Out::Clicks(K, 1)]);
    }

    #[test]
    fn long_press_fires_while_held_and_release_is_silent() {
        let mut e = GestureEngine::new(Timing::default());
        let t = Instant::now();
        e.down(K, t);
        assert_eq!(e.next_deadline(|_| single_long()), Some(t + ms(400)));
        assert!(e.tick(t + ms(399), |_| single_long()).is_empty());
        assert_eq!(e.tick(t + ms(400), |_| single_long()), vec![Out::Long(K)]);
        assert!(e.tick(t + ms(900), |_| single_long()).is_empty());
        assert!(e.up(K, single_long(), t + ms(1000)).is_empty());
    }

    #[test]
    fn holding_without_long_binding_is_a_click() {
        let mut e = GestureEngine::new(Timing::default());
        let p = Profile {
            max_clicks: 1,
            has_long: false,
        };
        let t = Instant::now();
        e.down(K, t);
        assert!(e.tick(t + ms(800), |_| p).is_empty());
        assert_eq!(e.up(K, p, t + ms(900)), vec![Out::Clicks(K, 1)]);
    }

    #[test]
    fn double_click_waits_for_window() {
        let mut e = GestureEngine::new(Timing::default());
        let p = Profile {
            max_clicks: 2,
            has_long: false,
        };
        let t = Instant::now();
        e.down(K, t);
        assert!(e.up(K, p, t + ms(50)).is_empty());
        e.down(K, t + ms(150));
        assert_eq!(e.up(K, p, t + ms(200)), vec![Out::Clicks(K, 2)]);
    }

    #[test]
    fn single_resolves_after_window_when_double_is_bound() {
        let mut e = GestureEngine::new(Timing::default());
        let p = Profile {
            max_clicks: 2,
            has_long: false,
        };
        let t = Instant::now();
        e.down(K, t);
        assert!(e.up(K, p, t + ms(50)).is_empty());
        assert_eq!(e.next_deadline(|_| p), Some(t + ms(450)));
        assert_eq!(e.tick(t + ms(450), |_| p), vec![Out::Clicks(K, 1)]);
    }

    #[test]
    fn triple_click() {
        let mut e = GestureEngine::new(Timing::default());
        let p = Profile {
            max_clicks: 3,
            has_long: false,
        };
        let t = Instant::now();
        for i in 0..2u64 {
            e.down(K, t + ms(i * 100));
            assert!(e.up(K, p, t + ms(i * 100 + 40)).is_empty());
        }
        e.down(K, t + ms(200));
        assert_eq!(e.up(K, p, t + ms(240)), vec![Out::Clicks(K, 3)]);
    }

    #[test]
    fn key_repeat_is_ignored() {
        let mut e = GestureEngine::new(Timing::default());
        let t = Instant::now();
        e.down(K, t);
        e.down(K, t + ms(30));
        e.down(K, t + ms(60));
        assert_eq!(e.up(K, single_long(), t + ms(90)), vec![Out::Clicks(K, 1)]);
    }

    #[test]
    fn wheel_burst() {
        let mut w = WheelBurst::default();
        let t = Instant::now();
        assert!(!w.notch(t, 3, ms(600)));
        assert!(!w.notch(t + ms(100), 3, ms(600)));
        assert!(w.notch(t + ms(200), 3, ms(600)));
        // une rafale trop lente recommence
        assert!(!w.notch(t + ms(1000), 2, ms(300)));
        assert!(!w.notch(t + ms(1400), 2, ms(300)));
        assert!(w.notch(t + ms(1500), 2, ms(300)));
    }
}
