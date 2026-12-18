use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::ops::Bound::{Excluded, Unbounded};

const TICK_MS: u64 = 250;
const RENEWAL_MS: u64 = 120_000;
const LEASE_MS: u64 = 900_000;
const MAX_MESSAGE_BYTES: usize = 16 * 1024;
const MAX_PEERS: usize = 1999;
const PUBLICATIONS_PER_TICK: usize = 250;
const MESSAGE_TAG_BYTES: usize = 1;
const REFERRAL_OVERHEAD: usize = MESSAGE_TAG_BYTES + 4; // Two socket counts.
const REFERRAL_COPY_RATE: u64 = 500; // Bytes per second.
const LOCAL: char = 'B';

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    contents_id: u8, // Stands for the encoded ContactInfo in this fixture.
    size: usize,
    beacon_socket: SocketAddr,
}

struct CachedEntry {
    record: Entry,
    stored_at_ms: u64,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Side {
    Incoming(u64), // Connection ID supplied by the transport.
    Outgoing,
}
use Side::{Incoming, Outgoing};

#[derive(Default)]
struct OutgoingPeer {
    last_sent: Option<(u8, u64)>, // Contents ID and local send time.
    checked_socket: Option<SocketAddr>,
    blocked: bool,
}

#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Direct, // Publications and snapshot updates.
    Referral,
}
use Kind::{Direct, Referral};

impl Kind {
    // Bytes per second and burst in bytes.
    fn limit(self) -> (u64, u64) {
        match self {
            Direct => (16, 2_048),
            Referral => (512, 262_144),
        }
    }
}

struct ReadBudget {
    last_ms: u64,
    // Measure credit in thousandths of a byte so short refills retain their fraction.
    credit: u64,
}

#[derive(Default)]
struct Sender {
    // Each key is a staked validator's identity.
    slots: BTreeMap<char, Option<CachedEntry>>,
    incoming: BTreeMap<char, u64>,
    outgoing: BTreeMap<char, OutgoingPeer>,
    read_budgets: BTreeMap<(char, Kind), ReadBudget>,
    // Our copy of each recipient's referral budget. It survives reconnects.
    referral_sent: BTreeMap<char, ReadBudget>,
    next_tick: u64,
    // Recipient and last visited key of a pass spanning multiple ticks.
    pass: Option<(char, Option<char>)>,
    last_direct_peer: Option<char>,
    direct_writes: BTreeMap<char, Entry>,
    referral_write: Option<(char, Vec<u8>)>,
}

impl Sender {
    fn permitted_read(
        &mut self,
        peer: char,
        side: Side,
        kind: Kind,
        now_ms: u64,
        requested: usize,
    ) -> usize {
        if !self.connected(peer, side) {
            return 0;
        }
        let (rate, burst) = kind.limit();
        let capacity = burst * 1000;
        // The budget belongs to the identity, so it survives reconnects.
        let budget = self.read_budgets.entry((peer, kind)).or_insert(ReadBudget {
            last_ms: now_ms,
            credit: capacity,
        });
        // One byte per second adds one thousandth of a byte per millisecond.
        let elapsed = now_ms - budget.last_ms;
        budget.credit = capacity.min(budget.credit + elapsed * rate);
        budget.last_ms = now_ms;
        let allowed = requested.min((budget.credit / 1000) as usize);
        budget.credit -= allowed as u64 * 1000;
        allowed
    }

    fn connected(&self, peer: char, side: Side) -> bool {
        match side {
            Incoming(id) => self.incoming.get(&peer) == Some(&id),
            Outgoing => self.outgoing.contains_key(&peer),
        }
    }

    fn admit(&mut self, peer: char, side: Side) {
        if peer == LOCAL || !self.slots.contains_key(&peer) {
            return;
        }
        match side {
            Incoming(id) => {
                self.incoming.insert(peer, id);
            }
            Outgoing => {
                self.outgoing.entry(peer).or_default();
            }
        }
    }

    fn disconnect(&mut self, peer: char, side: Side) {
        match side {
            Incoming(id) => {
                if self.incoming.get(&peer) == Some(&id) {
                    self.incoming.remove(&peer);
                }
            }
            Outgoing => {
                self.outgoing.remove(&peer);
                if self.pass.is_some_and(|(id, _)| id == peer) {
                    self.pass = None;
                }
            }
        }
    }

    fn store(&mut self, owner: char, entry: Entry, now: u64) {
        let Some(slot) = self.slots.get_mut(&owner) else {
            return;
        };
        *slot = Some(CachedEntry {
            record: entry,
            stored_at_ms: now,
        });
    }

    fn receive_publication(&mut self, source: char, side: Side, entry: Entry, now: u64) {
        // The transport supplies the authenticated source and delivers messages in order.
        if matches!(side, Incoming(_)) && self.connected(source, side) {
            self.store(source, entry, now);
        }
    }

    // The socket that a referral pass may list for this key.
    fn eligible(&self, key: char, now: u64) -> Option<SocketAddr> {
        let cached = self.slots.get(&key)?.as_ref()?;
        let socket = cached.record.beacon_socket;
        let checked = key == LOCAL
            || (now - cached.stored_at_ms < LEASE_MS
                && self
                    .outgoing
                    .get(&key)
                    .is_some_and(|path| path.checked_socket == Some(socket)));
        checked.then_some(socket)
    }

    // An upper bound on the bytes of one complete pass.
    fn pass_bytes(&self, now: u64) -> usize {
        let sockets: usize = self
            .slots
            .keys()
            .filter_map(|&key| self.eligible(key, now))
            .map(|socket| if socket.is_ipv4() { 6 } else { 18 })
            .sum();
        let per_message = MAX_MESSAGE_BYTES - REFERRAL_OVERHEAD - 18;
        sockets + REFERRAL_OVERHEAD * (sockets / per_message + 1)
    }

    // Bytes of referral that the recipient's budget still covers, by our count.
    fn referral_credit(&mut self, peer: char, now_ms: u64) -> &mut ReadBudget {
        let capacity = Referral.limit().1 * 1000;
        let budget = self.referral_sent.entry(peer).or_insert(ReadBudget {
            last_ms: now_ms,
            credit: capacity,
        });
        // Refill a little slower than the recipient does.
        let elapsed = now_ms - budget.last_ms;
        budget.credit = capacity.min(budget.credit + elapsed * REFERRAL_COPY_RATE);
        budget.last_ms = now_ms;
        budget
    }

    fn send_tick(&mut self, now: u64, sampled_peer: Option<char>) {
        if now < self.next_tick {
            return;
        }
        self.next_tick = now + TICK_MS;
        self.send_publications(now);
        // The caller supplies the outcome of the sender's random choice.
        let Some((id, last_key)) = self
            .pass
            .take()
            .or_else(|| sampled_peer.map(|id| (id, None)))
        else {
            return;
        };
        let Some(peer) = self.outgoing.get(&id) else {
            return;
        };
        if peer.blocked || peer.last_sent.is_none() {
            return;
        }
        // A real sender samples only among recipients that can afford the pass.
        let needed = if last_key.is_none() {
            self.pass_bytes(now)
        } else {
            0
        };
        if self.referral_credit(id, now).credit < needed as u64 * 1000 {
            return;
        }
        let direct_bytes = self
            .direct_writes
            .get(&id)
            .map_or(0, |entry| MESSAGE_TAG_BYTES + entry.size);
        let mut size = REFERRAL_OVERHEAD;
        let mut sockets = Vec::new();
        let lower_bound = last_key.map_or(Unbounded, Excluded);
        let mut last_visited = last_key;
        let keys: Vec<char> = self
            .slots
            .range((lower_bound, Unbounded))
            .map(|(&key, _)| key)
            .collect();
        for key in keys {
            if let Some(socket) = self.eligible(key, now) {
                let bytes = if socket.is_ipv4() { 6 } else { 18 };
                if direct_bytes + size + bytes > MAX_MESSAGE_BYTES {
                    self.pass = Some((id, last_visited));
                    break;
                }
                size += bytes;
                sockets.push(socket);
            }
            last_visited = Some(key);
        }
        // Abandon the pass if our copy cannot cover this message.
        let copy = self.referral_credit(id, now);
        if copy.credit < size as u64 * 1000 {
            self.pass = None;
            return;
        }
        copy.credit -= size as u64 * 1000;
        if !sockets.is_empty() {
            assert!(
                self.referral_write
                    .replace((id, referral_message(&sockets)))
                    .is_none()
            );
        }
    }

    fn send_publications(&mut self, now: u64) {
        let Some(local) = self.slots.get(&LOCAL).and_then(Option::as_ref) else {
            return;
        };
        let entry = &local.record;
        let mut peers: Vec<_> = self.outgoing.keys().copied().collect();
        if let Some(last) = self.last_direct_peer {
            let start = peers.partition_point(|&id| id <= last);
            peers.rotate_left(start);
        }
        let mut sent = 0;
        for id in peers {
            self.last_direct_peer = Some(id);
            let peer = self.outgoing.get_mut(&id).unwrap();
            let current = peer.last_sent.is_some_and(|(contents, sent_at)| {
                contents == entry.contents_id && now - sent_at < RENEWAL_MS
            });
            if peer.blocked || current {
                continue;
            }
            assert!(self.direct_writes.insert(id, entry.clone()).is_none());
            peer.last_sent = Some((entry.contents_id, now));
            sent += 1;
            if sent == PUBLICATIONS_PER_TICK {
                break;
            }
        }
    }
}

fn referral_message(sockets: &[SocketAddr]) -> Vec<u8> {
    let v4 = sockets.iter().filter(|s| s.is_ipv4()).count();
    let v6 = sockets.len() - v4;
    let size = REFERRAL_OVERHEAD + 6 * v4 + 18 * v6;
    assert!(sockets.len() <= MAX_PEERS + 1 && size <= MAX_MESSAGE_BYTES);
    let mut message = Vec::with_capacity(size);
    message.push(2);
    for (ipv4, count) in [(true, v4), (false, v6)] {
        message.extend_from_slice(&(count as u16).to_le_bytes());
        for socket in sockets.iter().filter(|s| s.is_ipv4() == ipv4) {
            match socket.ip() {
                IpAddr::V4(ip) => message.extend_from_slice(&ip.octets()),
                IpAddr::V6(ip) => message.extend_from_slice(&ip.octets()),
            }
            message.extend_from_slice(&socket.port().to_le_bytes());
        }
    }
    message
}

fn contact(owner: char, contents_id: u8) -> Entry {
    Entry {
        contents_id,
        size: 1 + 2 * 8,
        beacon_socket: SocketAddr::from((Ipv4Addr::LOCALHOST, owner as u16)),
    }
}

fn check_referral() {
    let ipv4 = "192.0.2.1:8000".parse().unwrap();
    let ipv6 = "[2001:db8::1]:8001".parse().unwrap();
    assert_eq!(
        referral_message(&[ipv6, ipv4]),
        [
            2, 1, 0, 192, 0, 2, 1, 0x40, 0x1f, 1, 0, 0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 1, 0x41, 0x1f,
        ]
    );
    let full_v4: Vec<_> = (1..=2000)
        .map(|port| SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .collect();
    let message = referral_message(&full_v4);
    assert_eq!(message.len(), 12_005);
    assert_eq!(&message[..3], &[2, 0xd0, 0x07]);
    assert_eq!(&message[message.len() - 2..], &[0, 0]);

    let mut b = Sender::default();
    for owner in [LOCAL, 'A', 'C'] {
        b.slots.insert(owner, None);
    }
    let mut local = contact(LOCAL, 1);
    local.beacon_socket = ipv4;
    b.store(LOCAL, local, 0);
    for owner in ['A', 'C'] {
        b.admit(owner, Incoming(1));
        b.admit(owner, Outgoing);
    }
    let mut a = contact('A', 1);
    a.beacon_socket = ipv6;
    // Even identical payloads update only the authenticated sender's slot.
    b.receive_publication('C', Incoming(1), a.clone(), 0);
    assert!(b.slots[&'A'].is_none());
    assert_eq!(b.slots[&'C'].as_ref().unwrap().record, a);
    b.receive_publication('A', Incoming(1), a, 0);

    // ANCHOR: example
    // B received A's ContactInfo directly. So far only B's own IPv4 socket is eligible.
    b.send_tick(0, Some('C'));
    assert_eq!(
        b.referral_write.take(),
        Some(('C', referral_message(&[ipv4])))
    );
    b.direct_writes.clear();
    b.outgoing.get_mut(&'A').unwrap().checked_socket = Some(ipv6);
    b.send_tick(125, Some('A'));
    assert!(b.referral_write.is_none());
    b.send_tick(250, Some('C'));
    assert_eq!(
        b.referral_write.take(),
        Some(('C', referral_message(&[ipv4, ipv6])))
    );
    // ANCHOR_END: example
    b.disconnect('A', Outgoing);
    b.send_tick(500, Some('C'));
    assert_eq!(
        b.referral_write.take(),
        Some(('C', referral_message(&[ipv4])))
    );
}

fn check_renewal() {
    let mut node = Sender::default();
    let local = contact(LOCAL, 1);
    let peer = contact('A', 1);
    for owner in [LOCAL, 'A'] {
        node.slots.insert(owner, None);
    }
    node.store(LOCAL, local.clone(), 0);
    node.admit('A', Outgoing);
    node.admit('A', Incoming(1));
    node.outgoing.get_mut(&'A').unwrap().checked_socket = Some(peer.beacon_socket);
    node.receive_publication('A', Incoming(1), peer.clone(), 0);

    node.send_tick(0, None);
    assert_eq!(node.direct_writes.remove(&'A'), Some(local.clone()));
    node.send_tick(RENEWAL_MS - TICK_MS, None);
    assert!(node.direct_writes.is_empty());
    node.send_tick(RENEWAL_MS, None);
    assert_eq!(node.direct_writes.remove(&'A'), Some(local.clone()));
    node.receive_publication('A', Incoming(1), peer.clone(), RENEWAL_MS);

    node.admit('A', Incoming(2));
    node.receive_publication('A', Incoming(1), peer.clone(), LEASE_MS);
    let deadline = RENEWAL_MS + LEASE_MS;
    node.send_tick(deadline - TICK_MS, Some('A'));
    assert_eq!(
        node.referral_write.take(),
        Some((
            'A',
            referral_message(&[peer.beacon_socket, local.beacon_socket])
        ))
    );
    assert_eq!(node.direct_writes.remove(&'A'), Some(local.clone()));
    node.send_tick(deadline, Some('A'));
    assert_eq!(
        node.referral_write.take(),
        Some(('A', referral_message(&[local.beacon_socket])))
    );

    // The active connection can restore the same record after expiry.
    node.receive_publication('A', Incoming(2), peer.clone(), deadline);
    node.send_tick(deadline + TICK_MS, Some('A'));
    assert_eq!(
        node.referral_write.take(),
        Some((
            'A',
            referral_message(&[peer.beacon_socket, local.beacon_socket])
        ))
    );
}

fn check_pass_limits() {
    let mut node = Sender::default();
    node.slots.insert(LOCAL, None);
    node.store(LOCAL, contact(LOCAL, 1), 0);
    let mut sockets = vec![node.slots[&LOCAL].as_ref().unwrap().record.beacon_socket];
    for code in 1000..1000 + MAX_PEERS as u32 {
        let id = char::from_u32(code).unwrap();
        let mut entry = contact(id, 1);
        entry.beacon_socket = SocketAddr::new("2001:db8::1".parse().unwrap(), code as u16);
        sockets.push(entry.beacon_socket);
        node.slots.insert(id, None);
        node.store(id, entry.clone(), 0);
        node.admit(id, Outgoing);
        node.outgoing.get_mut(&id).unwrap().checked_socket = Some(entry.beacon_socket);
    }
    let first = char::from_u32(1000).unwrap();
    let other = char::from_u32(1001).unwrap();
    node.outgoing.get_mut(&first).unwrap().last_sent = Some((1, 0));
    let mut offset = 0;
    for (tick, count) in [910, 909, 181].into_iter().enumerate() {
        let sample = if tick == 0 { first } else { other };
        node.send_tick(tick as u64 * TICK_MS, Some(sample));
        assert_eq!(
            node.referral_write.take(),
            Some((first, referral_message(&sockets[offset..offset + count])))
        );
        node.direct_writes.clear();
        offset += count;
    }
    assert!(node.pass.is_none());
    node.send_tick(750, Some(other));
    assert_eq!(node.referral_write.take().unwrap().0, other);
}

fn check_referral_copy() {
    let mut node = Sender::default();
    for owner in [LOCAL, 'A'] {
        node.slots.insert(owner, None);
        node.store(owner, contact(owner, 1), 0);
    }
    let connect = |node: &mut Sender| {
        node.admit('A', Outgoing);
        let peer = node.outgoing.get_mut(&'A').unwrap();
        peer.last_sent = Some((1, 0));
        peer.checked_socket = Some(contact('A', 1).beacon_socket);
    };
    connect(&mut node);
    // A pass over two IPv4 sockets takes 17 bytes from a full copy.
    node.send_tick(0, Some('A'));
    assert_eq!(node.referral_write.take().unwrap().1.len(), 17);
    assert_eq!(node.referral_sent[&'A'].credit, (262_144 - 17) * 1000);

    // An empty copy rules the recipient out, also after a reconnect.
    node.referral_sent.get_mut(&'A').unwrap().credit = 0;
    node.disconnect('A', Outgoing);
    connect(&mut node);
    node.next_tick = 0;
    node.send_tick(0, Some('A'));
    assert!(node.referral_write.is_none());

    // 250 ms refill 125 bytes, enough for the 17-byte pass.
    node.send_tick(250, Some('A'));
    assert_eq!(node.referral_write.take().unwrap().1.len(), 17);
    assert_eq!(node.referral_sent[&'A'].credit, 125_000 - 17_000);
}

fn check_full_mesh_publication() {
    let mut node = Sender::default();
    node.slots.insert(LOCAL, None);
    node.store(LOCAL, contact(LOCAL, 1), 0);
    for code in 1000..1000 + MAX_PEERS as u32 {
        let id = char::from_u32(code).unwrap();
        node.slots.insert(id, None);
        node.admit(id, Outgoing);
        node.admit(id, Incoming(1));
    }
    assert_eq!(node.outgoing.len(), MAX_PEERS);
    assert_eq!(node.incoming.len(), MAX_PEERS);
    let mut reached = BTreeSet::new();
    for tick in 1..=8 {
        node.send_tick(tick * TICK_MS, None);
        assert!(node.direct_writes.len() <= PUBLICATIONS_PER_TICK);
        reached.extend(node.direct_writes.keys().copied());
        node.direct_writes.clear();
        // Keep changing our version. The direct-send cursor must still reach every peer.
        node.store(LOCAL, contact(LOCAL, tick as u8 + 1), tick * TICK_MS);
    }
    assert_eq!(reached.len(), MAX_PEERS);
}

fn main() {
    check_referral();
    check_renewal();
    check_pass_limits();
    check_referral_copy();
    check_full_mesh_publication();

    let mut node = Sender::default();
    for peer in ['A', 'C'] {
        node.slots.insert(peer, None);
        node.admit(peer, Incoming(1));
        node.admit(peer, Outgoing);
    }
    let read = |node: &mut Sender, peer, side, kind, now| {
        node.permitted_read(peer, side, kind, now, 1 << 20)
    };
    // Each kind starts with its own full burst.
    assert_eq!(read(&mut node, 'A', Incoming(1), Direct, 0), 2_048);
    assert_eq!(read(&mut node, 'A', Incoming(1), Referral, 0), 262_144);
    // A reconnect keeps the spent budgets.
    node.disconnect('A', Incoming(1));
    node.admit('A', Incoming(1));
    assert_eq!(read(&mut node, 'A', Outgoing, Direct, 0), 0);
    assert_eq!(read(&mut node, 'A', Incoming(1), Direct, 125), 2);
    assert_eq!(read(&mut node, 'A', Incoming(1), Referral, 125), 64);
    assert_eq!(read(&mut node, 'A', Incoming(1), Direct, 125), 0);
    assert_eq!(read(&mut node, 'C', Incoming(1), Direct, 125), 2_048);
    assert_eq!(read(&mut node, 'U', Incoming(1), Direct, 125), 0);
    // Empty budgets refill in 128 and 512 seconds.
    assert_eq!(read(&mut node, 'A', Incoming(1), Direct, 10_125), 160);
    assert_eq!(read(&mut node, 'A', Incoming(1), Referral, 10_125), 5_120);
    assert_eq!(read(&mut node, 'A', Incoming(1), Direct, 138_125), 2_048);
    assert_eq!(
        read(&mut node, 'A', Incoming(1), Referral, 522_125),
        262_144
    );
}
