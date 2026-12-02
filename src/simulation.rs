use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Duration;

use rand_mt::Mt64;

pub struct Network {
    pub validators: usize,
    pub tick_ms: u32,
    pub verification_ms: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct JoinTime {
    pub all_sockets: Duration,
    pub all_verified: Duration,
}

// Mask and reject to sample uniformly, including when the range is not a power of two.
// This preserves the random draws of the experiment reported in the book.
fn uniform_below(rng: &mut Mt64, upper: u64) -> u64 {
    let mask = upper.next_power_of_two() - 1;
    loop {
        let sample = rng.next_u64() & mask;
        if sample < upper {
            return sample;
        }
    }
}

impl Network {
    pub fn cold_join(&self, seeds: usize, rng: &mut Mt64) -> JoinTime {
        let residents = self.validators - 1;
        let newcomer = residents;
        let delay = Duration::from_millis(self.verification_ms.into());
        let tick_ns = u64::from(self.tick_ms) * 1_000_000;
        let tick = Duration::from_nanos(tick_ns);

        if seeds == residents {
            // The newcomer already has every socket in its seed configuration.
            return JoinTime {
                all_sockets: Duration::ZERO,
                all_verified: delay,
            };
        }

        // Every resident already knows every other resident. Until it verifies the
        // newcomer, none of its repair sends can change either directory.
        let mut sends = BinaryHeap::with_capacity(residents);
        let mut checking_or_verified = vec![false; residents];
        let mut introduced = seeds;
        let mut last_check_finishes = delay;
        let first_tick = |ready: Duration, rng: &mut Mt64| {
            // Sampling the offset at activation is equivalent to sampling an
            // independent timer phase at startup. Later ticks use the same period.
            ready + Duration::from_nanos(uniform_below(rng, tick_ns))
        };
        for (seed, checking) in checking_or_verified.iter_mut().enumerate().take(seeds) {
            *checking = true;
            sends.push(Reverse((first_tick(delay, rng), seed)));
        }

        while let Some(Reverse((now, sender))) = sends.pop() {
            if introduced == residents && last_check_finishes <= now {
                return JoinTime {
                    all_sockets: last_check_finishes,
                    all_verified: last_check_finishes,
                };
            }

            // A verified resident has an outgoing connection to everyone except itself.
            let index = uniform_below(rng, residents as u64) as usize;
            let recipient = if index < sender { index } else { index + 1 };
            if recipient == newcomer {
                // One full IPv4 repair supplies all missing sockets. Checks already
                // in flight retain their completion times; new checks run concurrently.
                let all_verified = if introduced == residents {
                    last_check_finishes
                } else {
                    now + delay
                };
                return JoinTime {
                    all_sockets: now,
                    all_verified,
                };
            }

            if !checking_or_verified[recipient] {
                checking_or_verified[recipient] = true;
                introduced += 1;
                last_check_finishes = now + delay;
                sends.push(Reverse((first_tick(last_check_finishes, rng), recipient)));
            }
            sends.push(Reverse((now + tick, sender)));
        }
        unreachable!("each seed starts a periodic repair timer")
    }
}

pub struct Summary {
    pub median_sockets_s: f64,
    pub median_verified_s: f64,
    pub p95_verified_s: f64,
}

pub fn experiment(network: &Network, seeds: usize, trials: u32, rng: &mut Mt64) -> Summary {
    let mut sockets = Vec::new();
    let mut verified = Vec::new();
    for _ in 0..trials {
        let join = network.cold_join(seeds, rng);
        sockets.push(join.all_sockets);
        verified.push(join.all_verified);
    }
    sockets.sort_unstable();
    verified.sort_unstable();
    let median = |times: &[Duration]| {
        let left = times[(times.len() - 1) / 2].as_secs_f64();
        let right = times[times.len() / 2].as_secs_f64();
        (left + right) / 2.0
    };
    let p95_rank = (u64::from(trials) * 95).div_ceil(100) as usize;
    Summary {
        median_sockets_s: median(&sockets),
        median_verified_s: median(&verified),
        p95_verified_s: verified[p95_rank - 1].as_secs_f64(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_addresses_are_known_at_startup() {
        let network = Network {
            validators: 4,
            tick_ms: 250,
            verification_ms: 500,
        };
        let join = network.cold_join(3, &mut Mt64::new(1));
        assert_eq!(join.all_sockets, Duration::ZERO);
        assert_eq!(join.all_verified, Duration::from_millis(500));
    }

    #[test]
    fn first_full_push_starts_checks_for_unknown_peers() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            verification_ms: 500,
        };
        // The seed's first repair goes directly to the newcomer.
        let join = network.cold_join(1, &mut Mt64::new(0));
        assert!(
            (Duration::from_millis(500)..Duration::from_millis(750)).contains(&join.all_sockets)
        );
        assert_eq!(
            join.all_verified,
            join.all_sockets + Duration::from_millis(500)
        );
    }

    #[test]
    fn full_push_keeps_a_pending_checks_deadline() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            verification_ms: 500,
        };
        // The seed refers the newcomer to the other resident, then sends the
        // newcomer its full directory one tick into the resident's 500 ms check.
        let join = network.cold_join(1, &mut Mt64::new(9));
        assert_eq!(
            join.all_verified - join.all_sockets,
            Duration::from_millis(250)
        );
    }

    #[test]
    fn zero_verification_delay_makes_hints_immediately_usable() {
        let network = Network {
            validators: 50,
            tick_ms: 125,
            verification_ms: 0,
        };
        let mut rng = Mt64::new(42);
        for _ in 0..100 {
            let join = network.cold_join(2, &mut rng);
            assert_eq!(join.all_sockets, join.all_verified);
        }
    }
}
