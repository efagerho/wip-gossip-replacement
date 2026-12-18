//! A trial starts when the newcomer dials its seeds. The other nodes already
//! know one another's sockets, so only referrals that reach or advertise the
//! newcomer can change the outcome. Residents keep independent referral timer
//! phases and send successive chunks of a pass to the same recipient.
//!
//! The newcomer checks sockets concurrently as it learns them from referrals or
//! direct publications. A check finishes when both dials complete. A later
//! hint can reveal a socket earlier while its original check stays in flight.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Duration;

use rand_mt::Mt64;

pub struct Network {
    pub validators: usize,
    pub tick_ms: u32,
    pub rtt_ms: u32,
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

// One message tag, two u16 counts, and six bytes per IPv4 socket.
const IPV4_SOCKETS_PER_REFERRAL: usize = (16 * 1024 - 5) / 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Referral {
    StartPass,
    FinishPass { recipient: usize },
}

fn choose_recipient(sender: usize, node_count: usize, rng: &mut Mt64) -> usize {
    let index = uniform_below(rng, (node_count - 1) as u64) as usize;
    if index < sender { index } else { index + 1 }
}

struct Checks {
    started: Vec<bool>,
    remaining: usize,
    first_chunk_residents: usize,
    // By when the newcomer will know every socket referred so far in each chunk.
    last_socket: [Duration; 2],
    last_verified: Duration,
}

impl Checks {
    fn start(&mut self, peer: usize, socket_known: Duration, verified: Duration) {
        debug_assert!(!self.started[peer]);
        self.started[peer] = true;
        self.remaining -= 1;
        let chunk = usize::from(peer >= self.first_chunk_residents);
        self.last_socket[chunk] = self.last_socket[chunk].max(socket_known);
        self.last_verified = verified;
    }

    fn result_by(&self, now: Duration) -> Option<JoinTime> {
        let all_sockets = self.last_socket[0].max(self.last_socket[1]);
        (self.remaining == 0 && all_sockets <= now).then_some(JoinTime {
            all_sockets,
            all_verified: self.last_verified,
        })
    }
}

impl Network {
    pub fn cold_join(&self, seeds: usize, rng: &mut Mt64) -> JoinTime {
        self.simulate_join(seeds, IPV4_SOCKETS_PER_REFERRAL, rng)
    }

    fn simulate_join(&self, seeds: usize, capacity: usize, rng: &mut Mt64) -> JoinTime {
        let residents = self.validators - 1;
        // Resident indices are in node-key order. The newcomer has a separate ID.
        let newcomer = residents;
        let rtt = Duration::from_millis(self.rtt_ms.into());
        let one_way = rtt / 2;
        // Each dial takes one RTT for return-path validation, one for authentication,
        // and a one-way flight for the first ContactInfo. Local delay applies once per pair.
        let dial_time = rtt * 2 + one_way;
        let check_time = Duration::from_millis(self.verification_ms.into()) + dial_time * 2;
        let tick_ns = u64::from(self.tick_ms) * 1_000_000;
        let tick = Duration::from_nanos(tick_ns);

        if seeds == residents {
            return JoinTime {
                all_sockets: Duration::ZERO,
                all_verified: check_time,
            };
        }

        // All supported meshes fit in at most two IPv4 referral messages.
        assert!(self.validators <= 2 * capacity);
        let split = self.validators > capacity;
        let newcomer_in_first =
            !split || uniform_below(rng, self.validators as u64) < capacity as u64;
        let first_chunk_residents = residents.min(capacity - usize::from(newcomer_in_first));
        let mut checks = Checks {
            started: vec![false; residents],
            remaining: residents,
            first_chunk_residents,
            last_socket: [Duration::ZERO; 2],
            last_verified: Duration::ZERO,
        };
        let mut deliveries = BinaryHeap::with_capacity(residents);
        let first_delivery = |ready: Duration, sender: usize, rng: &mut Mt64| {
            let at = ready + Duration::from_nanos(uniform_below(rng, tick_ns)) + one_way;
            // An established resident can be halfway through a pass when it verifies
            // the newcomer. The recipient of that pass was chosen before verification.
            let referral = if residents > capacity && uniform_below(rng, 2) == 1 {
                Referral::FinishPass {
                    recipient: choose_recipient(sender, residents, rng),
                }
            } else {
                Referral::StartPass
            };
            Reverse((at, sender, referral))
        };

        // For split passes, sample seeds without replacement so their key ranks are unbiased.
        let mut seed_pool: Vec<_> = (0..residents).collect();
        for index in 0..seeds {
            if split {
                let pick = index + uniform_below(rng, (residents - index) as u64) as usize;
                seed_pool.swap(index, pick);
            }
            let seed = seed_pool[index];
            checks.start(seed, Duration::ZERO, check_time);
            deliveries.push(first_delivery(check_time, seed, rng));
        }

        let mut full_list_at = None;
        while let Some(Reverse((now, sender, referral))) = deliveries.pop() {
            if let Some(result) = checks.result_by(now) {
                return result;
            }

            let (recipient, first) = match referral {
                Referral::StartPass => (choose_recipient(sender, self.validators, rng), true),
                Referral::FinishPass { recipient } => (recipient, false),
            };
            let next_referral = if split && first {
                Referral::FinishPass { recipient }
            } else {
                Referral::StartPass
            };
            deliveries.push(Reverse((now + tick, sender, next_referral)));

            let verified = now + check_time;
            if recipient == newcomer {
                if !split || !first {
                    // A tail always follows a first chunk to this same newcomer.
                    return JoinTime {
                        all_sockets: now,
                        all_verified: if checks.remaining == 0 {
                            checks.last_verified
                        } else {
                            verified
                        },
                    };
                }
                if full_list_at.is_none() {
                    let tail_arrives = now + tick;
                    full_list_at = Some(tail_arrives);
                    for peer in 0..first_chunk_residents {
                        if !checks.started[peer] {
                            checks.start(peer, now, verified);
                            if verified < tail_arrives {
                                deliveries.push(first_delivery(verified, peer, rng));
                            }
                        }
                    }
                    // Hints also reveal sockets whose direct checks are still in flight.
                    checks.last_socket[0] = checks.last_socket[0].min(now);
                }
            } else if first == newcomer_in_first && !checks.started[recipient] {
                // Only the chunk containing the newcomer's key can trigger this dial.
                checks.start(recipient, verified - dial_time, verified);
                if full_list_at.is_none_or(|end| verified < end) {
                    deliveries.push(first_delivery(verified, recipient, rng));
                }
            }
        }
        unreachable!("each seed starts a periodic referral timer")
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
            rtt_ms: 100,
            verification_ms: 0,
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
            rtt_ms: 0,
            verification_ms: 500,
        };
        // The seed's first referral goes directly to the newcomer.
        let join = network.cold_join(1, &mut Mt64::new(0));
        assert!(
            (Duration::from_millis(500)..Duration::from_millis(750)).contains(&join.all_sockets)
        );
        assert_eq!(
            join.all_verified,
            join.all_sockets + Duration::from_millis(500)
        );

        // Same first tick and recipient. The seed exchange now takes 155 ms longer,
        // and the full Beacon socket list spends 15.5 ms in transit on the established stream.
        let with_rtt = Network {
            rtt_ms: 31,
            ..network
        }
        .cold_join(1, &mut Mt64::new(0));
        assert_eq!(
            with_rtt.all_sockets,
            join.all_sockets + Duration::from_micros(170_500)
        );
        assert_eq!(
            with_rtt.all_verified - with_rtt.all_sockets,
            Duration::from_millis(655)
        );
    }

    #[test]
    fn split_pass_delivers_the_remaining_sockets_one_tick_later() {
        let network = Network {
            validators: 6,
            tick_ms: 250,
            rtt_ms: 0,
            verification_ms: 500,
        };
        // With three sockets per message, this seed chooses the newcomer for
        // its first pass. No other resident finishes verification before its tail.
        let join = network.simulate_join(1, 3, &mut Mt64::new(16));
        let first = Duration::from_nanos(536_527_102);
        assert_eq!(join.all_sockets, first + Duration::from_millis(250));
        assert_eq!(
            join.all_verified,
            join.all_sockets + Duration::from_millis(500)
        );
    }

    #[test]
    fn checks_start_on_the_first_chunk_when_only_the_newcomer_is_in_the_tail() {
        let network = Network {
            validators: 4,
            tick_ms: 250,
            rtt_ms: 0,
            verification_ms: 500,
        };
        // The newcomer sorts last. The first three entries cover every resident.
        let join = network.simulate_join(1, 3, &mut Mt64::new(4));
        let first = Duration::from_nanos(511_479_706);
        assert_eq!(join.all_sockets, first);
        assert_eq!(join.all_verified, first + Duration::from_millis(500));
    }

    #[test]
    fn a_resident_dials_only_after_receiving_the_chunk_with_the_newcomer() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            rtt_ms: 0,
            verification_ms: 500,
        };
        // The seed's first pass goes to the other resident. Only its tail
        // contains the newcomer's key. The next pass goes to the newcomer.
        let join = network.simulate_join(1, 2, &mut Mt64::new(5));
        let first = Duration::from_nanos(517_579_112);
        assert_eq!(join.all_sockets, first + Duration::from_millis(500));
        assert_eq!(join.all_verified, first + Duration::from_millis(250 + 500));
    }

    #[test]
    fn full_push_keeps_a_pending_checks_deadline() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            rtt_ms: 100,
            verification_ms: 0,
        };
        // The seed refers the newcomer to the other resident, then sends the
        // newcomer its full Beacon socket list one tick into the resident's 500 ms exchange.
        let join = network.cold_join(1, &mut Mt64::new(9));
        assert_eq!(
            join.all_verified - join.all_sockets,
            Duration::from_millis(250)
        );
    }

    #[test]
    fn incoming_publication_reveals_socket_before_return_dial_finishes() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            rtt_ms: 40,
            verification_ms: 0,
        };
        // The seed refers the newcomer to the only remaining resident.
        // Its first publication and the return publication each take 2.5 RTT.
        let join = network.cold_join(1, &mut Mt64::new(1));
        assert_eq!(
            join.all_verified - join.all_sockets,
            Duration::from_millis(100)
        );
    }

    #[test]
    fn zero_network_and_processing_delay_make_hints_immediately_usable() {
        let network = Network {
            validators: 50,
            tick_ms: 125,
            rtt_ms: 0,
            verification_ms: 0,
        };
        let mut rng = Mt64::new(42);
        for _ in 0..100 {
            let join = network.cold_join(2, &mut rng);
            assert_eq!(join.all_sockets, join.all_verified);
        }
    }
}
