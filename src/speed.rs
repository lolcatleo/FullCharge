//! A short CPU test. Its number means nothing by itself, but the one from the
//! charger and the one from battery show whether the laptop slows itself down.

use std::hint::black_box;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const LENGTH: Duration = Duration::from_secs(10);
/// Not counted: every laptop is fast for a moment.
const WARM_UP: Duration = Duration::from_secs(2);

/// Work of a fixed size: whole numbers and fractions, no memory.
fn work(seed: u64) -> f64 {
    let (mut a, mut x) = (seed | 1, 1.0f64);
    for _ in 0..20_000 {
        a ^= a << 13;
        a ^= a >> 7;
        a ^= a << 17;
        x = x * 0.999_9 + (a & 0xff) as f64 * 1e-3;
    }
    x
}

/// Pieces of work per second, by all cores together.
fn measure() -> f64 {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let start = Instant::now();
    let total: u64 = std::thread::scope(|s| {
        let threads: Vec<_> = (0..cores as u64)
            .map(|i| {
                s.spawn(move || {
                    let mut done = 0u64;
                    while start.elapsed() < LENGTH {
                        black_box(work(black_box(i + 7)));
                        done += u64::from(start.elapsed() > WARM_UP);
                    }
                    done
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap_or(0)).sum()
    });
    total as f64 / (LENGTH - WARM_UP).as_secs_f64()
}

/// The last result from each power source, and a test that is under way.
#[derive(Default)]
pub struct Check {
    pub charger: Option<f64>,
    pub battery: Option<f64>,
    running: Option<(Receiver<f64>, Instant, bool)>,
}

impl Check {
    pub fn start(&mut self, plugged_in: bool, finished: impl FnOnce() + Send + 'static) {
        let (result, inbox) = channel();
        std::thread::spawn(move || {
            let _ = result.send(measure());
            finished();
        });
        self.running = Some((inbox, Instant::now(), plugged_in));
    }

    /// 0 to 1 while a test runs.
    pub fn progress(&self) -> Option<f32> {
        let (_, start, _) = self.running.as_ref()?;
        Some((start.elapsed().as_secs_f32() / LENGTH.as_secs_f32()).min(1.0))
    }

    /// Takes in a finished test. Returns a line for the log.
    pub fn poll(&mut self, plugged_in: bool) -> Option<String> {
        let (inbox, _, source) = self.running.as_ref()?;
        let (score, source) = (inbox.try_recv().ok()?, *source);
        self.running = None;
        if source != plugged_in {
            return Some("Speed check: the charger was moved during the test, so it doesn't count".into());
        }
        let name = if source { "charger" } else { "battery" };
        *(if source { &mut self.charger } else { &mut self.battery }) = Some(score);
        let share = self.share().map_or(String::new(), |p| format!(", battery reaches {p}% of the charger"));
        Some(format!("Speed check on {name}: {score:.0}{share}"))
    }

    /// Battery speed in percent of the speed on the charger.
    pub fn share(&self) -> Option<u32> {
        let (charger, battery) = (self.charger?, self.battery?);
        (charger > 0.0).then(|| (battery / charger * 100.0).round() as u32)
    }

    pub fn verdict(&self, maker: &str) -> String {
        match (self.share(), self.charger, self.battery) {
            (Some(p), ..) if p >= 90 => {
                format!("Your CPU keeps {}% of its speed on battery, so it isn't the cause. Look at graphics next.", p.min(100))
            }
            (Some(p), ..) => match tool(maker) {
                Some(tool) => format!("Your laptop cuts its CPU to {p}% on battery. Try the fastest mode in {tool}."),
                None => format!("Your laptop cuts its CPU to {p}% on battery. Look for a fast mode in its maker's app."),
            },
            (None, Some(_), None) => "Now unplug, turn full performance on, and run it again.".into(),
            (None, None, Some(_)) => "Now plug in and run it again.".into(),
            _ => "Shows if your laptop slows itself down. Run it on the charger first, then on battery.".into(),
        }
    }
}

/// The app or keys that switch a laptop maker's own power modes.
fn tool(maker: &str) -> Option<&'static str> {
    let maker = maker.to_lowercase();
    [
        ("asus", "Armoury Crate or MyASUS (Fn+F5)"),
        ("lenovo", "Lenovo Vantage (Fn+Q)"),
        ("alienware", "Alienware Command Center"),
        ("dell", "My Dell or Alienware Command Center"),
        ("hp", "OMEN Gaming Hub or myHP"),
        ("hewlett", "OMEN Gaming Hub or myHP"),
        ("micro-star", "MSI Center"),
        ("acer", "NitroSense, PredatorSense or AcerSense"),
        ("razer", "Razer Synapse"),
        ("samsung", "Samsung Settings"),
        ("gigabyte", "Gigabyte Control Center"),
    ]
    .into_iter()
    .find(|(name, _)| maker.starts_with(name))
    .map(|(_, tool)| tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_follows_the_numbers() {
        let both = |battery| Check { charger: Some(100.0), battery: Some(battery), running: None };
        assert_eq!(both(45.0).share(), Some(45));
        assert!(both(45.0).verdict("LENOVO").contains("45% on battery. Try the fastest mode in Lenovo Vantage"));
        assert!(both(45.0).verdict("Nobody").contains("maker's app"));
        assert!(both(97.0).verdict("LENOVO").contains("isn't the cause"));
        assert!(Check::default().verdict("").contains("charger first"));
    }
}
