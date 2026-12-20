//! A trial starts when the newcomer dials its seeds. The other nodes already
//! know one another's sockets, so only referrals that reach or advertise the
//! newcomer can change the outcome. Residents keep independent referral timer
//! phases and send successive chunks of a pass to the same recipient.
//!
//! The newcomer checks a socket when it learns it from a referral or from a
//! direct publication. A check finishes when both dials complete. A later
//! hint can reveal a socket earlier while its original check stays in flight.
//!
//! The newcomer's hint dials pass a window for each referrer. The window starts
//! at `hint_window` and widens by one whenever a dial authenticates its peer.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::time::Duration;

use rand_mt::Mt64;

pub struct Network {
    pub validators: usize,
    pub tick_ms: u32,
    pub rtt_ms: u32,
    pub verification_ms: u32,
    // Hint dials the newcomer may have in flight for one referrer at the start.
    pub hint_window: usize,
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
}

fn choose_recipient(sender: usize, node_count: usize, rng: &mut Mt64) -> usize {
    let index = uniform_below(rng, (node_count - 1) as u64) as usize;
    if index < sender { index } else { index + 1 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Check {
    Unknown,
    // The newcomer holds a hint for the peer and waits for room in the dial window.
    Queued,
    Started,
}

// The newcomer's hint dials for one referrer.
struct DialWindow {
    size: usize,
    in_flight: usize,
    queue: VecDeque<usize>,
}

struct Checks {
    state: Vec<Check>,
    // Peers whose check has not started.
    remaining: usize,
    socket_known: Vec<Duration>,
    last_verified: Duration,
}

impl Checks {
    fn start(&mut self, peer: usize, socket_known: Duration, verified: Duration) {
        debug_assert!(self.state[peer] != Check::Started);
        self.state[peer] = Check::Started;
        self.remaining -= 1;
        self.socket_known[peer] = self.socket_known[peer].min(socket_known);
        self.last_verified = self.last_verified.max(verified);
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
        // A hint dial widens its referrer's window once the dialer has authenticated
        // the peer, which is when the accepting side's handshake flight arrives.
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
        };
        let mut windows: HashMap<usize, DialWindow> = HashMap::new();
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
            // Seeds are configured, so their dials do not pass a hint window.
            checks.start(seed, Duration::ZERO, check_time);
            events.push(first_delivery(check_time, seed, rng));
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

            // The referrer whose window may have room for another dial.
            let mut referrer = None;
            match event {
                Event::DialDone => {
                    let window = windows.get_mut(&node).unwrap();
                    window.in_flight -= 1;
                    window.size = window.size.saturating_add(1);
                    referrer = Some(node);
                }
                Event::StartPass | Event::FinishPass { .. } => {
                    let (recipient, first) = match event {
                        Event::FinishPass { recipient } => (recipient, false),
                        _ => (choose_recipient(node, self.validators, rng), true),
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
                        let window = windows.entry(node).or_insert_with(|| DialWindow {
                            size: self.hint_window,
                            in_flight: 0,
                            queue: VecDeque::new(),
                        });
                        for peer in chunk {
                            checks.socket_known[peer] = checks.socket_known[peer].min(now);
                            if checks.state[peer] == Check::Unknown {
                                checks.state[peer] = Check::Queued;
                                window.queue.push_back(peer);
                            }
                        }
                        all_sockets = None;
                        referrer = Some(node);
                    } else if first == newcomer_in_first
                        && checks.state[recipient] != Check::Started
                    {
                        // Only the chunk containing the newcomer's key can trigger this
                        // dial. The resident dials the newcomer, which then needs no hint
                        // dial of its own for this peer.
                        let verified = now + check_time;
                        checks.start(recipient, verified - return_dial_time, verified);
                        events.push(first_delivery(verified, recipient, rng));
                    }
                }
            }

            if let Some(referrer) = referrer {
                let window = windows.get_mut(&referrer).unwrap();
                while window.in_flight < window.size {
                    let Some(peer) = window.queue.pop_front() else {
                        break;
                    };
                    // A resident may have dialed the newcomer while its hint was queued.
                    if checks.state[peer] != Check::Queued {
                        continue;
                    }
                    let verified = now + check_time;
                    checks.start(peer, now, verified);
                    window.in_flight += 1;
                    events.push(Reverse((now + hint_dial_done, referrer, Event::DialDone)));
                    events.push(first_delivery(verified, peer, rng));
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
            hint_window: 16,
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
            hint_window: 16,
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
            hint_window: 16,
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
            hint_window: 16,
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
            hint_window: 16,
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
            hint_window: 16,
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
            hint_window: 16,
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
    fn a_narrow_hint_window_delays_verification_only() {
        let wide = Network {
            validators: 200,
            tick_ms: 250,
            rtt_ms: 100,
            verification_ms: 0,
            hint_window: usize::MAX,
        };
        let narrow = Network {
            hint_window: 1,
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
    fn zero_network_and_processing_delay_make_hints_immediately_usable() {
        let network = Network {
            validators: 50,
            tick_ms: 125,
            rtt_ms: 0,
            verification_ms: 0,
            hint_window: 16,
        };
        let mut rng = Mt64::new(42);
        for _ in 0..100 {
            let join = network.cold_join(2, &mut rng);
            assert_eq!(join.all_sockets, join.all_verified);
        }
    }
}
