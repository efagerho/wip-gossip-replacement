//! A trial starts when the newcomer dials its seeds. The other nodes already
//! know one another's sockets, so only referrals that reach or advertise the
//! newcomer can change the outcome. Residents keep independent referral timer
//! phases and send successive chunks of a pass to the same recipient.
//!
//! The newcomer checks a socket when it learns it from a referral or from a
//! direct publication. A check finishes when both dials complete. A later
//! hint can reveal a socket earlier while its original check stays in flight.
//!
//! The newcomer's hint dials draw on one bucket of `hint_burst` tokens. A dial
//! takes a token when it starts and returns it when it authenticates its peer.
//! Each token goes to the referrer with the fewest dials in flight. A socket that
//! several referrers list waits in each of their queues and is dialed for
//! whichever is chosen first.
//!
//! The bucket's capacity shrinks with the share of stake the newcomer has still
//! to verify, down to `MIN_HINT_BURST`.
//!
//! Without an attack every dial succeeds, so the bucket's refill plays no part.
//! With `attack` set, a referrer that lists only dead sockets has emptied every
//! validator's bucket and always has another hint queued. Its dials keep their
//! tokens. A resident then waits for its next token before it dials the newcomer.
//!
//! A bucket refills in proportion to the share of stake its validator has not
//! verified, and never slower than the settled rate. Every resident holds equal
//! stake and the newcomer holds none, so a resident refills at the settled rate.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};
use std::time::Duration;

use rand_mt::Mt64;

pub struct Network {
    pub validators: usize,
    pub tick_ms: u32,
    pub rtt_ms: u32,
    pub verification_ms: u32,
    // Capacity of the newcomer's bucket for hint dials.
    pub hint_burst: usize,
    // Time for the bucket to gain one token while its validator has verified no stake.
    pub hint_refill_ms: u32,
    // Longest time for a bucket to gain one token.
    pub settled_refill_ms: u32,
    // A referrer of dead sockets keeps every validator's bucket empty.
    pub attack: bool,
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
enum Event {
    StartPass,
    FinishPass { recipient: usize },
    // A hint dial by the newcomer has authenticated its peer. The node is the referrer.
    DialDone,
    // A hint dial by the newcomer to a dead socket has been abandoned.
    DeadDialExpired,
    // The newcomer's bucket gains a token.
    Refill,
}

// The referrer of dead sockets. It sorts after every resident.
const ATTACKER: usize = usize::MAX;
// The smallest capacity of a bucket for hint dials.
const MIN_HINT_BURST: usize = 2;
// A hint dial is abandoned when no reply has arrived after this wait.
const FIRST_REPLY_WAIT: Duration = Duration::from_secs(1);

fn choose_recipient(sender: usize, node_count: usize, rng: &mut Mt64) -> usize {
    let index = uniform_below(rng, (node_count - 1) as u64) as usize;
    if index < sender { index } else { index + 1 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Unknown,
    // The newcomer holds a hint for the peer and waits for a token.
    Queued,
    Started,
}

// The newcomer's hint dials for one referrer.
#[derive(Default)]
struct Referrer {
    in_flight: usize,
    // The count of dials started when this referrer last got a token.
    last_served: u64,
    queue: VecDeque<usize>,
    // The referrer always has another hint, and each one names a dead socket.
    endless: bool,
}

struct Checks {
    state: Vec<Check>,
    // Peers whose check has not started.
    remaining: usize,
    socket_known: Vec<Duration>,
    last_verified: Duration,
    // When each started check completes.
    pending: BinaryHeap<Reverse<Duration>>,
    // Peers whose check has not completed.
    missing: usize,
}

impl Checks {
    fn start(&mut self, peer: usize, socket_known: Duration, verified: Duration) {
        debug_assert!(self.state[peer] != Check::Started);
        self.state[peer] = Check::Started;
        self.remaining -= 1;
        self.socket_known[peer] = self.socket_known[peer].min(socket_known);
        self.last_verified = self.last_verified.max(verified);
        self.pending.push(Reverse(verified));
    }

    // The number of peers whose check has not completed by `now`.
    fn missing_at(&mut self, now: Duration) -> usize {
        while self.pending.peek().is_some_and(|done| done.0 <= now) {
            self.pending.pop();
            self.missing -= 1;
        }
        self.missing
    }

    fn all_sockets(&self) -> Duration {
        self.socket_known.iter().copied().max().unwrap()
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
        // Every connection is set up with a QUIC handshake. A first dial takes one RTT
        // for the Retry, one RTT for the Initial and the accepting side's handshake
        // flight, and a one-way trip for the dialer's handshake flight. That flight
        // authenticates the dialer, which completes mutual authentication, and it
        // carries the dialer's first ContactInfo. The return dial presents the return
        // token from that publication and skips the Retry. Local delay applies once
        // per pair.
        let return_dial_time = rtt + one_way;
        let first_dial_time = rtt + return_dial_time;
        let check_time =
            Duration::from_millis(self.verification_ms.into()) + first_dial_time + return_dial_time;
        // A hint dial returns its token once the dialer has authenticated the peer,
        // which is when the accepting side's handshake flight arrives.
        let hint_dial_done = rtt * 2;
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
            state: vec![Check::Unknown; residents],
            remaining: residents,
            socket_known: vec![Duration::MAX; residents],
            last_verified: Duration::ZERO,
            pending: BinaryHeap::new(),
            missing: residents,
        };
        let mut referrers: BTreeMap<usize, Referrer> = BTreeMap::new();
        let refill_ns = u64::from(self.hint_refill_ms) * 1_000_000;
        let settled_ns =
            u64::from(self.settled_refill_ms).max(u64::from(self.hint_refill_ms)) * 1_000_000;
        let mut tokens = if self.attack { 0 } else { self.hint_burst };
        let mut dials_started = 0u64;
        // Hint dials in flight that will return their token.
        let mut returning = 0usize;
        if self.attack {
            referrers.insert(
                ATTACKER,
                Referrer {
                    endless: true,
                    ..Referrer::default()
                },
            );
        }
        let mut events = BinaryHeap::with_capacity(residents);
        let first_delivery = |ready: Duration, sender: usize, rng: &mut Mt64| {
            let at = ready + Duration::from_nanos(uniform_below(rng, tick_ns)) + one_way;
            // An established resident can be halfway through a pass when it verifies
            // the newcomer. The recipient of that pass was chosen before verification.
            let event = if residents > capacity && uniform_below(rng, 2) == 1 {
                Event::FinishPass {
                    recipient: choose_recipient(sender, residents, rng),
                }
            } else {
                Event::StartPass
            };
            Reverse((at, sender, event))
        };

        // For split passes, sample seeds without replacement so their key ranks are unbiased.
        let mut seed_pool: Vec<_> = (0..residents).collect();
        for index in 0..seeds {
            if split {
                let pick = index + uniform_below(rng, (residents - index) as u64) as usize;
                seed_pool.swap(index, pick);
            }
            let seed = seed_pool[index];
            // Seeds are configured, so their dials take no token.
            checks.start(seed, Duration::ZERO, check_time);
            events.push(first_delivery(check_time, seed, rng));
        }

        if self.attack {
            let first = Duration::from_nanos(uniform_below(rng, refill_ns.max(1)));
            events.push(Reverse((first, ATTACKER, Event::Refill)));
        }

        // The time by which the newcomer knows every socket, once every check has started.
        let mut all_sockets = None;
        while let Some(Reverse((now, node, event))) = events.pop() {
            if checks.remaining == 0 {
                let known = *all_sockets.get_or_insert_with(|| checks.all_sockets());
                if known <= now {
                    return JoinTime {
                        all_sockets: known,
                        all_verified: checks.last_verified,
                    };
                }
            }

            match event {
                Event::DialDone => {
                    referrers.get_mut(&node).unwrap().in_flight -= 1;
                    returning -= 1;
                    tokens += 1;
                }
                Event::DeadDialExpired => {
                    referrers.get_mut(&node).unwrap().in_flight -= 1;
                }
                Event::Refill => {
                    tokens += 1;
                    // The newcomer's refill slows as it verifies more of the stake.
                    let missing = checks.missing_at(now) as u64;
                    let wait_ns = (refill_ns * residents as u64)
                        .checked_div(missing)
                        .map_or(settled_ns, |wait| wait.min(settled_ns));
                    let next = now + Duration::from_nanos(wait_ns);
                    events.push(Reverse((next, node, Event::Refill)));
                }
                Event::StartPass | Event::FinishPass { .. } => {
                    let (recipient, first) = match event {
                        Event::FinishPass { recipient } => (recipient, false),
                        Event::StartPass => (choose_recipient(node, self.validators, rng), true),
                        _ => unreachable!(),
                    };
                    let next = if split && first {
                        Event::FinishPass { recipient }
                    } else {
                        Event::StartPass
                    };
                    events.push(Reverse((now + tick, node, next)));

                    if recipient == newcomer {
                        // The newcomer learns the sockets of this chunk and queues a hint
                        // dial for each one it has not started to check.
                        let chunk = match (split, first) {
                            (false, _) => 0..residents,
                            (true, true) => 0..first_chunk_residents,
                            (true, false) => first_chunk_residents..residents,
                        };
                        let referrer = referrers.entry(node).or_default();
                        for peer in chunk {
                            checks.socket_known[peer] = checks.socket_known[peer].min(now);
                            if checks.state[peer] != Check::Started {
                                checks.state[peer] = Check::Queued;
                                referrer.queue.push_back(peer);
                            }
                        }
                        all_sockets = None;
                    } else if first == newcomer_in_first
                        && checks.state[recipient] != Check::Started
                    {
                        // Only the chunk containing the newcomer's key can trigger this
                        // dial. The resident dials the newcomer, which then needs no hint
                        // dial of its own for this peer.
                        // Under attack the resident's bucket is empty, and its dial
                        // waits for the next token. The resident lacks no stake, so
                        // its bucket refills at the settled rate.
                        let wait = if self.attack {
                            Duration::from_nanos(uniform_below(rng, settled_ns))
                        } else {
                            Duration::ZERO
                        };
                        let verified = now + wait + check_time;
                        checks.start(recipient, verified - return_dial_time, verified);
                        events.push(first_delivery(verified, recipient, rng));
                    }
                }
            }

            // Spend the tokens. Each one goes to the referrer with the fewest dials in
            // flight, and among those to the one served least recently.
            // The capacity follows the share of stake left to verify. Tokens held by
            // dials in flight count toward it.
            let capacity = (self.hint_burst.saturating_mul(checks.missing_at(now)))
                .div_ceil(residents)
                .clamp(MIN_HINT_BURST.min(self.hint_burst), self.hint_burst);
            tokens = tokens.min(capacity.saturating_sub(returning));
            while tokens > 0 {
                let Some((&id, referrer)) = referrers
                    .iter_mut()
                    .filter(|(_, referrer)| referrer.endless || !referrer.queue.is_empty())
                    .min_by_key(|(_, referrer)| (referrer.in_flight, referrer.last_served))
                else {
                    break;
                };
                if referrer.endless {
                    // The dial fails and keeps its token.
                    tokens -= 1;
                    dials_started += 1;
                    referrer.in_flight += 1;
                    referrer.last_served = dials_started;
                    let expired = now + FIRST_REPLY_WAIT;
                    events.push(Reverse((expired, id, Event::DeadDialExpired)));
                    continue;
                }
                let peer = referrer.queue.pop_front().unwrap();
                // A resident may have dialed the newcomer while its hint was queued.
                if checks.state[peer] != Check::Queued {
                    continue;
                }
                tokens -= 1;
                returning += 1;
                dials_started += 1;
                referrer.in_flight += 1;
                referrer.last_served = dials_started;
                let verified = now + check_time;
                checks.start(peer, now, verified);
                events.push(Reverse((now + hint_dial_done, id, Event::DialDone)));
                events.push(first_delivery(verified, peer, rng));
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
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        let join = network.cold_join(3, &mut Mt64::new(1));
        assert_eq!(join.all_sockets, Duration::ZERO);
        assert_eq!(join.all_verified, Duration::from_millis(400));
    }

    #[test]
    fn first_full_push_starts_checks_for_unknown_peers() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            rtt_ms: 0,
            verification_ms: 500,
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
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

        // Same first tick and recipient. The seed exchange now takes 124 ms longer,
        // and the full Beacon socket list spends 15.5 ms in transit on the established stream.
        let with_rtt = Network {
            rtt_ms: 31,
            ..network
        }
        .cold_join(1, &mut Mt64::new(0));
        assert_eq!(
            with_rtt.all_sockets,
            join.all_sockets + Duration::from_micros(139_500)
        );
        assert_eq!(
            with_rtt.all_verified - with_rtt.all_sockets,
            Duration::from_millis(624)
        );
    }

    #[test]
    fn split_pass_delivers_the_remaining_sockets_one_tick_later() {
        let network = Network {
            validators: 6,
            tick_ms: 250,
            rtt_ms: 0,
            verification_ms: 500,
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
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
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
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
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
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
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        // The seed refers the newcomer to the other resident, then sends the
        // newcomer its full Beacon socket list one tick into the resident's 400 ms exchange.
        let join = network.cold_join(1, &mut Mt64::new(9));
        assert_eq!(
            join.all_verified - join.all_sockets,
            Duration::from_millis(150)
        );
    }

    #[test]
    fn incoming_publication_reveals_socket_before_return_dial_finishes() {
        let network = Network {
            validators: 3,
            tick_ms: 250,
            rtt_ms: 40,
            verification_ms: 0,
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        // The seed refers the newcomer to the only remaining resident.
        // Its first publication takes 2.5 RTT. The return publication takes 1.5 RTT
        // because the newcomer dials back with a return token.
        let join = network.cold_join(1, &mut Mt64::new(1));
        assert_eq!(
            join.all_verified - join.all_sockets,
            Duration::from_millis(60)
        );
    }

    #[test]
    fn a_small_hint_burst_delays_verification_only() {
        let wide = Network {
            validators: 200,
            tick_ms: 250,
            rtt_ms: 100,
            verification_ms: 0,
            hint_burst: usize::MAX,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        let narrow = Network {
            hint_burst: 1,
            ..wide
        };
        let mut slower = 0;
        for seed in 0..20 {
            let wide = wide.cold_join(1, &mut Mt64::new(seed));
            let narrow = narrow.cold_join(1, &mut Mt64::new(seed));
            // The pass that lists every socket arrives at the same time either way.
            assert!(narrow.all_sockets <= wide.all_sockets);
            assert!(narrow.all_verified >= wide.all_verified);
            slower += usize::from(narrow.all_verified > wide.all_verified);
        }
        assert!(slower > 0);
    }

    #[test]
    fn an_attack_on_the_hint_bucket_slows_the_join_with_the_refill() {
        let calm = Network {
            validators: 200,
            tick_ms: 250,
            rtt_ms: 100,
            verification_ms: 0,
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        let fast = Network {
            attack: true,
            ..calm
        };
        let fast = Network {
            settled_refill_ms: 1_000,
            ..fast
        };
        let slow = Network {
            settled_refill_ms: 8_000,
            ..fast
        };
        let total = |network: &Network| -> Duration {
            (0..20)
                .map(|seed| network.cold_join(1, &mut Mt64::new(seed)).all_verified)
                .sum()
        };
        assert!(total(&calm) < total(&fast));
        assert!(total(&fast) < total(&slow));
    }

    #[test]
    fn zero_network_and_processing_delay_make_hints_immediately_usable() {
        let network = Network {
            validators: 50,
            tick_ms: 125,
            rtt_ms: 0,
            verification_ms: 0,
            hint_burst: 256,
            hint_refill_ms: 1_000,
            settled_refill_ms: 60_000,
            attack: false,
        };
        let mut rng = Mt64::new(42);
        for _ in 0..100 {
            let join = network.cold_join(2, &mut rng);
            assert_eq!(join.all_sockets, join.all_verified);
        }
    }
}
