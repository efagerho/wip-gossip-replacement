# Beacon limits

This chapter lists the limits that keep a Beacon node safe. It gives the value
of each limit, what the limit means, and where the value comes from. The
[implementation chapter](beacon-implementation.md) states the rules that enforce
the limits.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A link to an "implementation section" leads to the [implementation chapter](beacon-implementation.md).

An honest validator sends every message on its own timers, and no peer can
make it send more. The protocol therefore fixes the largest load that an
honest validator puts on a peer, and [protocol section 5](gossip-replacement-design.md#5-traffic-per-validator) computes it. Each limit in this
chapter sits above that load. A receiver can then enforce the limits strictly.
An honest validator stays inside them without coordination, and a peer that
exceeds one has left the protocol.

The same holds for dials and handshakes. The roster bounds how many peers a
validator has, so it bounds how many dials and handshakes honest operation
needs. The [open issues](beacon-implementation.md#4-open-issues) list the cases where a limit can still catch an honest
validator.

The tables below state each limit once, first the rates and then the sizes.
The rules in the [implementation chapter](beacon-implementation.md) name a limit and leave its value to these tables. The
status column has three values.

- **Derived.** The value follows from other values. The list after the table
  shows how.
- **Chosen.** The value is a judgement, and nothing else fixes it. The list
  after the table says what the value buys where that needs saying.
- **Open.** The value waits for a benchmark or a decision.

`M` is the number of roster identities without a verified connection, as the
[Referral hints](beacon-implementation.md#referral-hints) rules define it. Deadlines and timeouts are listed in
[implementation sections 2](beacon-implementation.md#2-quic-implementation) and [3](beacon-implementation.md#3-implementation-traps) and [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh).

**Token buckets.** Honest traffic is bursty. A peer sends nothing for five
minutes and then a whole publication at once, so a plain rate in bytes per
second would describe no real message. Each budget in this chapter is
therefore a token bucket with two parameters.

- The **capacity** is the most the bucket holds. It is also the most a peer
  can send at once.
- The **refill rate** is how fast the bucket fills. It is also the peer's
  long-run average.

A bucket starts full and never holds more than its capacity. Accepting
traffic removes its cost from the bucket. When the bucket cannot cover the
cost, the traffic waits until the bucket has refilled enough.

Under each heading below, the first table lists the token buckets with their
capacity, their refill rate, and the time an empty bucket takes to fill. The
second table lists the limits that are not token buckets, such as backoffs,
fixed intervals, and counts over a time window.

## 1. Rate limits

These are the limits a validator enforces on what it receives. A limit applies
to one peer, to one source address, or to all peers together.

**For each peer.** A peer is an authenticated roster identity. Keep each of
these limits for the identity across connections and reconnects.

The limits are keyed by identity, not by address. A host that uses several
identities from one address needs a roster key for each, and it gets what
those identities would get from separate addresses. The roster caps the
total either way. Keys by address would be weaker, because an address costs
far less than a roster key, and they would make honest validators behind one
address share a budget.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Direct message bytes read | 4,096 bytes | 8 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Referral message bytes read | 262,144 bytes | 512 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| New Beacon sockets dialed for the peer | 2 dials | 1 dial per 5 minutes | 10 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Connections accepted from the peer | 4 connections | 1 connection per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Changed ContactInfo records applied | 4 records | 1 record per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| QUIC datagrams received on one connection | 512 datagrams | 4 datagrams per second | 128 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits), [Implementation 2](beacon-implementation.md#2-quic-implementation) |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Failed hint dials for the peer's hints | 16 in the first 60 s, then about 1 per 60 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Refusal of connections after a violation | 1 s, doubling to 5 minutes, reset after 15 minutes | Derived | [Implementation 3](beacon-implementation.md#3-implementation-traps) |
| Suppression of the peer's hints after a penalty | 5 minutes, doubling to 1 hour, reset after 3 hours | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits), [Implementation 3](beacon-implementation.md#3-implementation-traps) |
| Key updates on one connection | One at a time, and no more than the datagram bucket allows | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

What each limit means and where its value comes from:

- **Direct message bytes.** Counts the bytes of publications and snapshot
  updates that the validator reads from one peer.
  - *Refill rate.* The largest honest average is 772 / 300 + 82 / 80 = 3.60
    bytes per second, from a peer whose every publication carries a return
    token. 8 is a little more than twice that.
  - *Capacity.* A new connection opens with a 772-byte publication and an
    82-byte snapshot update, 854 bytes at once. The bucket for accepted
    connections lets a peer open 4 in a row, which is 3,416 bytes. 4,096
    holds them, so the direct budget never stalls a connection that the
    connection bucket admits. After that the peer may open one connection
    per 5 minutes, in which this bucket refills 2,400 bytes.
- **Referral message bytes.** Counts the bytes of referral messages that the
  validator reads from one peer.
  - *Refill rate.* The largest honest average is 164 bytes per second, from a
    sender with one peer, as the table below shows. The rate is about three
    times that.
  - *Capacity.* The roster holds at most 8,000 identities. One IPv6 pass over
    8,000 sockets is 8 × 16,367 + 13,109 = 144,045 bytes. 256 KiB holds it
    with 82% to spare.
- **New Beacon sockets.** Counts the dials that the validator makes because
  the peer published a Beacon socket it has not verified. Each dial sends
  packets to an address of the peer's choosing. The capacity covers the first
  dial and one change. An identity that keeps changing its socket draws
  4,800 / 300 = 16 bytes per second from each validator. One socket change
  draws at most 3,999 × 4,800 = 19.2 MB from the whole mesh.
- **Connections accepted.** Counts the incoming connections on which the peer
  authenticates. A peer needs one, and each further one replaces the last. An
  honest peer reconnects only after a restart, a lost path, or a change of
  this validator's Beacon socket.
  - *Refill rate.* One connection per 5 minutes matches the cap of the redial
    backoff, so a dialer whose connections keep failing stays inside it. It is
    a third of the 15-minute lease, so a peer can be refused twice before its
    record expires.
  - *Capacity.* 4 covers the first connection, a restart, and two quick
    retries.
  - *Worst case.* If all 3,999 peers reconnect as fast as the bucket allows,
    a validator accepts 3,999 / 300 = 13 connections per second.
- **Changed ContactInfo records.** Counts the publications from the peer that
  differ from its stored record and that the validator applies. A renewal
  with the same contents is not counted. Only the Beacon socket is verified,
  so each change to another service redirects that service's traffic from
  every validator. An honest validator changes its record when it restarts or
  when its operator reconfigures it. A restart is also a new connection, so
  the bucket matches the one for accepted connections.
- **QUIC datagrams.** Counts every UDP datagram that arrives on one
  connection, whatever it carries. It bounds traffic that holds no message
  bytes, such as PINGs, acknowledgements, padding, and re-sent stream data.
  - *Refill rate.* The read budgets sustain at most (512 + 8) / 1,200 = 0.43
    full-size datagrams per second, and a keepalive adds 0.02. The rate is
    nearly nine times that.
  - *Capacity.* Two full read buckets are 262,144 + 4,096 = 266,240 bytes,
    about 222 datagrams. Doubled for retransmissions, that is 444, and 512
    leaves room for the handshake.
- **Failed hint dials.** Bounds how many dials to sockets from one peer's
  referral messages can fail. The peer is the referrer of those hints. The value
  follows from the dial window in [Referral hints](beacon-implementation.md#referral-hints).
- **Refusal after a violation.** After the validator closes a peer's
  connection for a protocol violation, it refuses that identity's new
  connections for this period. The period doubles on each further violation.
  The schedule matches the redial backoff of an honest dialer, so it does not lock an
  honest peer out. The reset is three times the cap.
- **Suppression of hints.** After the referrer penalty in [implementation section 3](beacon-implementation.md#3-implementation-traps), the
  validator drops every hint from that peer for this period. The peer's
  publications are not affected. The schedule is that of a
  failed hinted socket, which is not dialed again sooner anyway. The 3-hour
  reset is three times the cap. An honest referrer whose hints failed during
  a partition is back after 5 minutes.
- **Key updates.** Bounds how often a peer can make the validator derive new
  packet keys for a connection. QUIC allows a peer one key update at a time,
  and each update takes a datagram, so the datagram bucket bounds them. An
  honest connection carries too little traffic to need one.

**Referral load on one recipient.** A sender sends each pass to one recipient,
chosen uniformly from its `k` writable outgoing connections. A pass
lists the sender's own socket and at most one socket for each verified peer,
so it holds at most `k + 1` sockets. The load on one recipient is the pass
size times the pass rate, divided by `k`.

| Sender's verified peers | Address family | Bytes per pass | Passes per second | Bytes per second to one recipient |
| ---: | --- | ---: | ---: | ---: |
| 1 | IPv4 | 5 + 2 × 6 = 17 | 4 | 68.00 |
| 1 | IPv6 | 5 + 2 × 18 = 41 | 4 | 164.00 |
| 3,999 | IPv4 | 16,379 + 7,631 = 24,010 | 2 | 12.01 |
| 3,999 | IPv6 | 4 × 16,367 + 6,557 = 72,025 | 0.8 | 14.41 |

The load falls as `k` grows, so a sender with a single peer sets the largest
honest average, 164 bytes per second. The first row pair describes a newcomer
that knows only its seed. The second describes the full mesh.

**For each source address.** These apply before the peer is authenticated, to
a source that a token has validated.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Handshakes for a known source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for an unknown source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Block of an unknown source that fails | 1 s, doubling to 5 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Ban of a source whose proof of possession fails | 5 minutes, doubling to 1 hour | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Reset of the doubling for blocks and bans | Blocks after 15 minutes without a failure, bans after 3 hours | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

What each limit means and where its value comes from:

- **Handshakes for one source.** Counts the TLS handshakes that the validator
  starts for one validated source address, one bucket for an address it knows
  and another for an address it does not. Open until the benchmark in [Handshakes](beacon-implementation.md#handshakes). The value must admit a primary and its backup behind one
  address, with retries, and no more. A dial with a valid return token
  uses the bucket for a known source. One roster identity makes its whole
  address known, and a known source is never blocked. Any host at that
  address can then fail handshakes at this rate without end.
- **Block.** After a handshake from an unknown source ends without
  authenticating a roster key, the validator drops that source's packets for
  this period. At the cap, a source that never authenticates gets one
  handshake every 5 minutes.
- **Ban.** After a source presents a certificate and its proof of possession
  fails, the validator drops that source's packets for this period. No honest
  implementation fails this way, so the ban starts at 5 minutes.
- **Reset of the doubling.** The time without a further failure after which a
  block or a ban starts again from its first period. It is three times the cap
  of each schedule, as for the refusal after a violation.

**Across all peers.** These limits are global to the validator.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Initials without a token admitted | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Closes for an invalid token | 1 close | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Stateless resets | 1 reset | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Version Negotiation replies | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Handshakes for all unknown sources | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for all sources | Not set | At least 500 per second | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Retry replies | 1 for each admitted Initial | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Age of a Retry token it accepts | At most 10 s | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Age of a return token it accepts | At most 1 hour, accepted once | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Rotation of the token keys | Every hour, and the previous key stays valid | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Failed hint dials | At most 64 in any 60 s | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Retry of a failed hinted socket | After 5 minutes, doubling to 1 hour | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

What each limit means and where its value comes from:

- **Initials without a token.** Counts the first packets from unvalidated
  sources that the validator answers with a Retry. It drops the rest. Open
  until the benchmark. Each admitted packet costs one derivation of Initial
  keys and one Retry.
- **Closes, resets, and Version Negotiation.** Count the three other replies
  that the validator sends to an unvalidated source. Open. Each needs only a
  rate low enough that the replies are no use to an attacker.
- **Handshakes for all unknown sources.** Counts the handshakes that the
  validator starts for all unknown sources together. Open until the
  benchmark. It must be a small share of the total, so that unknown sources
  cannot crowd out known ones. It also sets the pace of a cold join, because
  a newcomer knows no source yet and admits every resident that dials it
  through this pool.
- **Handshakes for all sources.** Counts every handshake that the validator
  starts, for known and unknown sources together. Open until the benchmark,
  with a floor. The total must admit the honest peak. When all 3,999 peers
  reconnect over 8 seconds, as in a cold join, 3,999 / 8 = 500 handshakes
  arrive per second.
- **Retry replies.** The number of Retry packets that the validator sends in
  reply to one Initial. A Retry is smaller than the 1,200-byte Initial that
  causes it. One reply for each admitted Initial therefore cannot amplify.
- **Token ages.** The time for which the validator accepts a token that it
  issued. A Retry token must outlive one round trip. A return token is
  replaced with every publication while it is needed, so its lifetime
  matters only when both connections to a peer are lost. One hour then
  covers the early redials.
- **Rotation of the token keys.** How often the validator replaces the keys
  that authenticate its Retry tokens and return tokens. A token must stay
  valid for its whole lifetime, so the interval cannot be shorter than the
  1-hour lifetime of a return token while one previous key stays valid. One
  hour is that minimum. A key then lives for 2 hours, which bounds what a
  leaked key is worth. The same interval serves the Retry token key.
- **Failed hint dials.** Bounds the hint dials from all referrers that fail
  in any 60 seconds. At the limit the validator starts no new hint dial. An
  unanswered dial costs 4,800 bytes, so the limit caps a validator at 64 ×
  4,800 / 60 = 5,120 bytes per second of failed hint dials, and the mesh at
  20,474,880.

The two read budgets have no global counterpart. With 3,999 peers they add up
to at most 31,992 bytes of direct messages and 2,047,488 bytes of referral
messages per second. The honest referral load in the full IPv4 mesh is two
passes per second, 48,020 bytes.

**The validator's own pace.** A receiver does not enforce these directly.
They are the rates at which an honest validator sends and dials, and the
limits above are derived from them. [Protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) lists the protocol's
own timers, and [implementation section 2](beacon-implementation.md#2-quic-implementation) lists the QUIC settings. None of them is a token bucket.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Initial packets for one dial | 4 before the destination replies, and 4 more after a Retry | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Redial of a verified socket | 1 s apart, doubling to 5 minutes, then to 1 hour after the lease expires | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Reset of the redial backoff | After a connection has stayed up for 5 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

What each limit means and where its value comes from:

- **Initial packets.** The number of packets that a dial sends to an address
  that has not answered. The first flight takes two packets, and the other
  two allow a retransmission of each. An unanswered address receives at most
  4 × 1,200 = 4,800 bytes. A dial without a return token is answered with a
  Retry and must send its first flight again, so the count starts again after
  a Retry. With a return token and 10% packet loss, about 0.4% of dials fail
  for lack of a retransmission.
- **Redial.** The delay between dials to the last verified socket of a peer
  whose connection is lost. The slowest redials are 30 to 60 minutes apart,
  45 minutes on average. With 2,000 identities out of reach, a validator
  sends 2,000 × 4,800 / 2,700 = 3,556 bytes per second. An address whose
  validator has gone for good receives 3,999 × 4,800 / 2,700 = 7,109 bytes
  per second from the whole mesh, until the identity leaves the roster.
- **Reset of the redial backoff.** The time a connection must stay up before
  the next redial delay starts again from its first value. A peer that
  accepts a connection and closes it at once must not be redialed every
  second. The backoff therefore resets only after a connection has lasted 5
  minutes, the cap of the backoff before the lease expires.

## 2. Size limits

These are the limits a validator enforces on what it accepts and on the state
it keeps. They are grouped like the rate limits.

**For each message.** Close the connection on a message outside these limits.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| One Beacon message | 16,384 bytes | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Services in a ContactInfo | 1 to 32 | Chosen | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| Sockets in a referral message | 2,729 IPv4 or 909 IPv6, checked before allocating | Derived | [Protocol 4](gossip-replacement-design.md#4-referral), [Implementation 3](beacon-implementation.md#3-implementation-traps) |
| Incremental snapshots in a SnapshotHashes | 1 | Derived | [Protocol 3](gossip-replacement-design.md#3-broadcasting-snapshothashes-records) |
| Return token | 1 to 128 bytes | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| One handshake message | 4,096 bytes | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| All handshake messages from one peer | 8,192 bytes | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Certificates from one peer | 1, with no chain | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

What each limit means and where its value comes from:

- **One Beacon message.** 16 KiB holds the largest publication 21 times over
  and lets a pass over 2,000 IPv4 sockets fit in one referral message.
- **Services.** A record must list the Beacon service, so the minimum is 1.
- **Sockets in a referral message.** Follows from the message limit. After the
  tag and two counts, 16,379 bytes remain, which hold 16,379 / 6 = 2,729 IPv4
  sockets or 16,379 / 18 = 909 IPv6 sockets.
- **Incremental snapshots.** Agave announces at most one.
- **Return token.** The token must hold an address, an expiry time, and an
  authentication tag. The maximum leaves room for all three.
- **Handshake messages.** The node key's algorithm is not fixed, so the
  limits assume a public key of at most 1,200 bytes and a proof of possession
  of at most 1,100 bytes. A certificate that holds the key and one proof is
  then about 2,550 bytes, and the dialer's hello with its 1,184-byte key
  share is about 1,350, so 4,096 bytes holds any one message. A peer's whole
  handshake is a hello, a certificate, a proof, and a short finished message,
  about 5,050 bytes. 8,192 bytes holds it and matches the buffer for one
  pending attempt. A peer authenticates with its own key, so it sends one
  certificate and no chain.

**For each peer.** These bound the connections and the state that one roster
identity can hold.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Incoming connections | 1, a new one replaces the old | Derived | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| Streams from the dialer | 1 unidirectional, no bidirectional | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Streams from the accepting side | None | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Stream and connection receive windows | 16 KiB | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Connection IDs for the peer | 2 | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| QUIC datagrams | Disabled | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Messages waiting unsent for the peer | 1, at most 16,384 bytes | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| ContactInfo records | 1 | Derived | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| SnapshotHashes records | 1 | Derived | [Protocol 3](gossip-replacement-design.md#3-broadcasting-snapshothashes-records) |
| Return tokens held | 1, the newest | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Last verified sockets, kept on disk | 1 | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Read budgets | 2, direct and referral | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Service sockets marked as verified or mismatched | 1 mark for each service in the record, at most 32 | Derived | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| Dials in flight to the peer | 1 | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Published socket waiting for a dial | 1, the newest | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Outgoing connections waiting for a return dial | 1, closed after 10 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Queued candidates from the peer's hints | `M` | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Hint dials in flight for the peer's hints | A window from 1 to `M`, starting at 16 | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Dialed hints remembered for the peer | 32 | Chosen | [Implementation 3](beacon-implementation.md#3-implementation-traps) |

What each limit means and where its value comes from:

- **Incoming connections.** A peer sends all its messages on one connection.
  The new connection replaces the old one so that a peer that restarts is not
  locked out by its stale connection.
- **Receive windows.** 16 KiB is one message. A validator then buffers at most
  one message for a peer, and leaving data unread is enough to enforce a read
  budget.
- **Connection IDs.** Migration is disabled, so a peer needs no spares. 2 is
  the smallest limit that QUIC allows.
- **Dials in flight and published socket waiting.** Bound the dials that the
  validator has open to one identity, and the sockets it holds for a later
  dial. An identity has one Beacon socket, so one dial at a time reaches it,
  and only the newest published socket matters.
- **Waiting for a return dial.** The time an outgoing connection may stay
  open without the peer dialing back. The peer dials back once it has read
  the publication. Its dial can wait up to 5 minutes for a token in its
  bucket for new Beacon sockets. 10 minutes allows that wait twice.
- **Queued candidates and dial window.** Bound the hints from one referrer
  that wait for a dial and the hint dials that are open for it at once. At
  most `M` hints can be useful, so neither needs to exceed `M`. A dial
  widens the window when its own handshake completes, so a referrer whose
  hints are good doubles its window with every round of dials. The pass that
  reaches a newcomer leaves it about 2,000 sockets to dial, which takes seven
  rounds of two round trips each.
- **Dialed hints remembered.** The number of a referrer's most recent hint
  dials whose outcome the validator keeps. It is the sample over which
  [implementation section 3](beacon-implementation.md#3-implementation-traps) judges a referrer.

**For each source address.** This applies before the peer is authenticated.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Bytes buffered for one pending attempt | 8 KiB | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

What the limit means and where its value comes from:

- **Bytes buffered.** The data that the QUIC stack holds for one connection
  attempt before the application accepts it. The dialer's first flight is two
  1,200-byte packets, 2,400 bytes, so 8 KiB holds it three times over.

**Across all peers.** These limits are global to the validator.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Staked identities in one epoch | 2,000 | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Backups | 2,000 | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Identities on the roster, including an epoch boundary | 8,000 | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Pending connection attempts | At most the handshakes in flight | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Bytes buffered for all pending attempts | Pending attempts × 8 KiB | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Handshakes in flight | At least 5 s of the total handshake rate | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Banned sources | 65,536 | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Blocked sources | 65,536 | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Sources with handshake limiter state | 65,536 unknown sources, and one known source for each roster identity | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Used return tokens remembered | 65,536 | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Queued candidates | `2 × M` | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Hint dials in flight | `M` | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Failed sockets remembered | 8,000 | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

What each limit means and where its value comes from:

- **Roster.** SIMD-0357 admits at most 2,000 staked identities, and each has
  one backup. Near an epoch boundary, stake tracking admits the identities of
  two epochs, 8,000 in all.
- **Pending connection attempts.** The connection attempts that the QUIC
  stack holds before the application accepts them. Open. An attempt beyond
  the handshakes in flight could not be served, so holding it gains nothing.
- **Handshakes in flight.** The handshakes that are open at once. Open until
  the benchmark. A handshake can last until the 5-second deadline, so the
  limit must cover 5 seconds of the total rate. At the floor of 500 per
  second that is 2,500.
- **Banned and blocked sources.** The entries in the ban list and in the
  block list. Eviction lets a source back early, and the handshake buckets
  for all sources still bound what it can do. The cap therefore bounds memory
  only, at about 2 MiB for each list.
- **Sources with handshake limiter state.** The source addresses for which
  the validator keeps a handshake bucket. Known sources number at most one
  for each roster identity. As for the block list, the bucket for all unknown
  sources holds whatever eviction lets through.
- **Used return tokens.** The return tokens that the validator remembers as
  used, so that it accepts each one once. A used token is remembered for at
  most its 1-hour lifetime. 65,536 entries allow 8 uses an hour for each of
  8,000 identities, where an honest peer uses about one.
- **Queued candidates.** The hints from all referrers that wait for a dial.
  `2 × M` leaves room for `M` useful hints and as many again that fail.
- **Failed sockets remembered.** The hinted sockets whose dial failed and
  whose retry time the validator keeps. One for each identity on the largest
  roster.

## 3. Traffic the mesh can point at one address

No limit is keyed by the destination of a dial. Peers that hold roster keys
can therefore make every validator dial one address that is not theirs. This
section gives the most that address receives.

A dial that gets no answer sends 4 Initial packets of 1,200 bytes, 4,800
bytes. The mesh columns assume 3,999 dialing validators.

| Source of the dials | From one validator | From the whole mesh | Limit that bounds it |
| --- | ---: | ---: | --- |
| Hints, from all referrers together | 64 × 4,800 / 60 = 5,120 bytes per second | 20,474,880 bytes per second | Failed hint dials across the validator |
| Published sockets, for each attacking identity | 4,800 / 300 = 16 bytes per second | 63,984 bytes per second | Bucket for new Beacon sockets, refill |
| Published sockets, first burst of each attacking identity | 2 × 4,800 = 9,600 bytes | 38.4 MB | Bucket for new Beacon sockets, capacity |
| Redials of a socket that its validator has left | 4,800 / 2,700 = 1.8 bytes per second | 7,109 bytes per second | Redial schedule |

- **Hints set the ceiling.** However many identities collude, hints point at
  most 20.5 MB per second at one address, which is 164 Mbit/s or about 17,000
  packets per second. A hint costs its sender 6 bytes and draws 4,800.
- **Reaching the ceiling takes many referrers.** Each failed hint dial halves
  its referrer's window, and the [referrer penalty](beacon-implementation.md#penalising-a-referrer) then suppresses the
  referrer. With its window at one, a referrer causes one failed dial per
  minute at each validator, so filling the budget takes at least 64
  colluding referrers.
- **Published sockets add little.** Each attacking identity adds 64 kB per
  second. 40 identities, 1% of the roster, add 2.6 MB per second, for about
  23 MB per second in all.
- **A target that answers QUIC doubles the cost.** If the address answers
  with a Retry, each dial sends 4 more Initial packets, 9,600 bytes in all.
- **A validator's Beacon socket is exempt from one source.** The socket
  checks refuse a published socket that is another identity's verified
  Beacon socket. Hints can still name it, and both sources can name its other
  ports.

These figures cover dials only. A record can also redirect the traffic of a
service that has no handshake, which the [protocol chapter](gossip-replacement-design.md#attacks-without-a-defence) describes.
