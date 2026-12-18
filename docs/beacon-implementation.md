# Beacon limits and implementation

This chapter completes the [protocol chapter](gossip-replacement-design.md). It sets the limits that keep a
Beacon node safe, states what Beacon requires of a QUIC implementation, and
lists the traps of implementing the protocol.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A plain "section 2" means section 2 of this chapter.

## 1. Limits

An honest validator sends every message on its own timers, and no peer can
make it send more. The protocol therefore fixes the largest load that an
honest validator puts on a peer, and [protocol section 5](gossip-replacement-design.md#5-traffic-per-validator) computes it. Each limit in this
section sits above that load. A receiver can then enforce the limits strictly.
An honest validator stays inside them without coordination, and a peer that
exceeds one has left the protocol.

The same holds for dials and handshakes. The roster bounds how many peers a
validator has, so it bounds how many dials and handshakes honest operation
needs. Section 4 lists the cases where a limit can still catch an honest
validator.

The tables below state each limit once, first the rates and then the sizes.
The rules in this chapter name a limit and leave its value to the tables. The
status column has three values.

- **Derived.** The value follows from other values. The list after the table
  shows how.
- **Chosen.** The value is a judgement, and nothing else fixes it. The list
  after the table says what the value buys where that needs saying.
- **Open.** The value waits for a benchmark or a decision.

`M` is the number of roster identities without a verified connection, as the
Referral hints subsection defines it. Deadlines and timeouts are listed in
sections 2 and 3 and [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh).

**Token buckets.** Honest traffic is bursty. A peer sends nothing for two
minutes and then a whole publication at once, so a plain rate in bytes per
second would describe no real message. Each budget in this section is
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

### Rate limits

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
| Direct message bytes read | 2,048 bytes | 16 bytes per second | 128 s | Derived | 1 |
| Referral message bytes read | 262,144 bytes | 512 bytes per second | 512 s | Derived | 1 |
| New Beacon sockets dialed for the peer | 2 dials | 1 dial per 5 minutes | 10 minutes | Chosen | 1 |
| Connections accepted from the peer | 4 connections | 1 connection per 5 minutes | 20 minutes | Derived | 1 |
| Changed ContactInfo records applied | 4 records | 1 record per 5 minutes | 20 minutes | Derived | 1 |
| QUIC datagrams received on one connection | 512 datagrams | 4 datagrams per second | 128 s | Derived | 1, 2 |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Failed hint dials for the peer's hints | 16 in the first 60 s, then about 1 per 60 s | Derived | 1 |
| Refusal of connections after a violation | 1 s, doubling to 5 minutes, reset after 15 minutes | Derived | 3 |
| Suppression of the peer's hints after a penalty | 5 minutes, doubling to 1 hour, reset after 3 hours | Derived | 1, 3 |
| Key updates on one connection | One at a time, and no more than the datagram bucket allows | Derived | 2 |

What each limit means and where its value comes from:

- **Direct message bytes.** Counts the bytes of publications and snapshot
  updates that the validator reads from one peer.
  - *Refill rate.* The largest honest average is 772 / 120 + 82 / 40 = 8.48
    bytes per second, from a peer whose every publication carries a return
    token. 16 is nearly twice that.
  - *Capacity.* A new connection opens with a 772-byte publication and an
    82-byte snapshot update, 854 bytes at once. Twice that, rounded up, is
    2,048.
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
  - *Refill rate.* The read budgets sustain at most (512 + 16) / 1,200 = 0.44
    full-size datagrams per second, and a keepalive adds 0.05. The rate is
    about eight times that.
  - *Capacity.* Two full read buckets are 262,144 + 2,048 = 264,192 bytes,
    about 230 datagrams. Doubled for retransmissions, that is 460, and 512
    leaves room for the handshake.
- **Failed hint dials.** Bounds how many dials to sockets from one peer's
  referral messages can fail. The peer is the referrer of those hints. The value
  follows from the dial window in "Referral hints".
- **Refusal after a violation.** After the validator closes a peer's
  connection for a protocol violation, it refuses that identity's new
  connections for this period. The period doubles on each further violation.
  The schedule matches the redial backoff of an honest dialer, so it does not lock an
  honest peer out. The reset is three times the cap.
- **Suppression of hints.** After the referrer penalty in section 3, the
  validator drops every hint from that peer for this period. The peer's
  publications are not affected. The schedule in section 3 is that of a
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
| Handshakes for a known source | Not set | Not set | Not set | Open | 1 |
| Handshakes for an unknown source | Not set | Not set | Not set | Open | 1 |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Block of an unknown source that fails | 1 s, doubling to 5 minutes | Chosen | 1 |
| Ban of a source with a bad signature | 5 minutes, doubling to 1 hour | Chosen | 1 |
| Reset of the doubling for blocks and bans | Blocks after 15 minutes without a failure, bans after 3 hours | Derived | 1 |

What each limit means and where its value comes from:

- **Handshakes for one source.** Counts the TLS handshakes that the validator
  starts for one validated source address, one bucket for an address it knows
  and another for an address it does not. Open until the benchmark in
  "Handshakes". The value must admit a primary and its backup behind one
  address, with retries, and no more. One roster identity makes its whole
  address known, and a known source is never blocked. Any host at that
  address can then fail handshakes at this rate without end.
- **Block.** After a handshake from an unknown source ends without
  authenticating a roster key, the validator drops that source's packets for
  this period. At the cap, a source that never authenticates gets one
  handshake every 5 minutes.
- **Reset of the doubling.** The time without a further failure after which a
  block or a ban starts again from its first period. It is three times the cap
  of each schedule, as for the refusal after a violation.

**Across all peers.** These limits are global to the validator.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Initials without a token admitted | Not set | Not set | Not set | Open | 2 |
| Closes for an invalid token | 1 close | Not set | Not set | Open | 2 |
| Stateless resets | 1 reset | Not set | Not set | Open | 2 |
| Version Negotiation replies | Not set | Not set | Not set | Open | 2 |
| Handshakes for all unknown sources | Not set | Not set | Not set | Open | 1 |
| Handshakes for all sources | Not set | At least 500 per second | Not set | Open | 1 |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Retry replies | 1 for each admitted Initial | Derived | 2 |
| Age of a Retry token it accepts | At most 10 s | Chosen | 2 |
| Age of a return token it accepts | At most 1 hour, accepted once | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Rotation of the token keys | Every hour, and the previous key stays valid | Derived | 2 |
| Failed hint dials | At most 64 in any 60 s | Chosen | 1 |
| Failed hint dials into one destination prefix | 8 dial tokens, each returned 60 s after its dial fails | Derived | 1 |
| Failed dials to published sockets in one destination prefix | 8 dial tokens, each returned 60 s after its dial fails | Derived | 1 |
| Retry of a failed hinted socket | After 5 minutes, doubling to 1 hour | Chosen | 1 |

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
  cannot crowd out known ones.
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
  20,474,880. The limit for one prefix still applies.
- **Failed dials into one prefix.** Bounds the failed dials that the
  validator sends into one /24 or /48, one limit for hint dials and one for
  dials to published sockets. It follows from the dial tokens of each kind that
  a prefix holds. Both kinds together send a prefix at most 16 × 4,800 / 60 =
  1,280 bytes per second from each validator, 5,118,720 from the whole mesh.

The two read budgets have no global counterpart. With 3,999 peers they add up
to at most 63,984 bytes of direct messages and 2,047,488 bytes of referral
messages per second. The honest referral load in the full IPv4 mesh is two
passes per second, 48,020 bytes.

**The validator's own pace.** A receiver does not enforce these directly.
They are the rates at which an honest validator sends and dials, and the
limits above are derived from them. [Protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) lists the protocol's
own timers, and section 2 lists the QUIC settings.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Copy of a recipient's referral budget | 262,144 bytes | 500 bytes per second | 524 s | Derived | 1 |

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Initial packets for one dial | 4 before the destination replies, and 4 more after a Retry | Derived | 1 |
| Redial of a verified socket | 1 s apart, doubling to 5 minutes, then to 1 hour after the lease expires | Chosen | 1 |
| Reset of the redial backoff | After a connection has stayed up for 5 minutes | Derived | 1 |

What each limit means and where its value comes from:

- **Copy of the referral budget.** The sender's own estimate of how many referral
  bytes one recipient will still read. The sender starts a pass only if the
  copy covers it. 500 bytes per second is 2.3% below the recipient's 512,
  which keeps the copy behind the real budget when the two clocks drift. In
  the full IPv4 mesh a recipient can afford a pass every 48 seconds and is
  picked about once every 2,000 seconds, so the copy rarely removes a
  recipient from the choice.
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

### Size limits

These are the limits a validator enforces on what it accepts and on the state
it keeps. They are grouped like the rate limits.

**For each message.** Close the connection on a message outside these limits.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| One Beacon message | 16,384 bytes | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Services in a ContactInfo | 1 to 32 | Chosen | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| Sockets in a referral message | 2,729 IPv4 or 909 IPv6, checked before allocating | Derived | [Protocol 4](gossip-replacement-design.md#4-referral), 3 |
| Incremental snapshots in a SnapshotHashes | 1 | Derived | [Protocol 3](gossip-replacement-design.md#3-broadcasting-snapshothashes-records) |
| Return token | 1 to 128 bytes | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| One handshake message | 4,096 bytes | Derived | 2 |
| All handshake messages from one peer | 8,192 bytes | Derived | 2 |
| Certificates from one peer | 1, with no chain | Derived | 2 |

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
| Streams from the dialer | 1 unidirectional, no bidirectional | Derived | 2 |
| Streams from the accepting side | None | Derived | 2 |
| Stream and connection receive windows | 16 KiB | Derived | 2 |
| Connection IDs for the peer | 2 | Derived | 2 |
| QUIC datagrams | Disabled | Derived | 2 |
| Messages waiting unsent for the peer | 1, at most 16,384 bytes | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| ContactInfo records | 1 | Derived | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| SnapshotHashes records | 1 | Derived | [Protocol 3](gossip-replacement-design.md#3-broadcasting-snapshothashes-records) |
| Return tokens held | 1, the newest | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Last verified sockets, kept on disk | 1 | Derived | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Read budgets | 2, direct and referral | Derived | 1 |
| Service sockets marked as verified or mismatched | 1 mark for each service in the record, at most 32 | Derived | [Protocol 2](gossip-replacement-design.md#2-broadcasting-contactinfo-records) |
| Dials in flight to the peer | 1 | Derived | 1 |
| Published socket waiting for a dial | 1, the newest | Derived | 1 |
| Outgoing connections waiting for a return dial | 1, closed after 10 minutes | Derived | 1 |
| Queued candidates from the peer's hints | `M` | Derived | 1 |
| Hint dials in flight for the peer's hints | A window from 1 to `M`, starting at 16 | Chosen | 1 |
| Hint tokens the peer's hints hold in one prefix | 2 | Chosen | 1 |
| Dialed hints remembered for the peer | 32 | Chosen | 3 |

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
  most `M` hints can be useful, so neither needs to exceed `M`. A referrer
  whose hints verify doubles its window every round trip. The pass that
  reaches a newcomer leaves it about 2,000 sockets to dial, which takes seven
  round trips.
- **Hint tokens in one prefix.** The share of a prefix's hint tokens that one
  referrer's hints can hold at once. With 2 of the 8 tokens for each peer,
  using up a prefix takes four colluding peers.
- **Dialed hints remembered.** The number of a referrer's most recent hint
  dials whose outcome the validator keeps. It is the sample over which
  section 3 judges a referrer.

**For each source address.** This applies before the peer is authenticated.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Bytes buffered for one pending attempt | 8 KiB | Chosen | 2 |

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
| Pending connection attempts | At most the handshakes in flight | Open | 2 |
| Bytes buffered for all pending attempts | Pending attempts × 8 KiB | Open | 2 |
| Handshakes in flight | At least 5 s of the total handshake rate | Open | 1 |
| Banned sources | 65,536 | Chosen | 1 |
| Blocked sources | 65,536 | Chosen | 1 |
| Sources with handshake limiter state | 65,536 unknown sources, and one known source for each roster identity | Chosen | 1 |
| Used return tokens remembered | 65,536 | Derived | 2 |
| Queued candidates | `2 × M` | Chosen | 1 |
| Hint dials in flight | `M` | Derived | 1 |
| Failed sockets remembered | 8,000 | Derived | 1 |
| Tokens for hint dials in one destination prefix | 8 | Chosen | 1 |
| Tokens for dials to published sockets in one destination prefix | 8 | Chosen | 1 |
| Prefixes with token state | At most 32,000, with no separate cap | Derived | 1 |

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
- **Tokens in one destination prefix.** The dials that can be open or
  recently failed in one destination prefix, counted apart for hint dials and
  for dials to published sockets. Using up a prefix's hint tokens takes four
  colluding referrers, as above, and the referrer penalty in section 3 then
  suppresses them. The validators in that prefix still connect. They learn
  the dialing validator's socket from a referral, dial it, and publish their own
  sockets. Using up a prefix's tokens for published sockets takes 40
  colluding identities, because each may publish one new socket every 5
  minutes.
- **Prefixes with token state.** The destination prefixes for which the
  validator tracks dial tokens. A prefix needs state only while one of its
  tokens is out. A token is out during a dial and for 60 s after a failed
  one. At most `M` hint dials and one dial for each identity are in flight,
  and at most as many again failed in the past 60 s. With a roster of 8,000
  that is 4 × 8,000 = 32,000 prefixes, so the dial limits already bound the
  state.

### Enforcing the read budgets

The rate limit tables give the two read budgets for each peer and derive their
values. This subsection states how to apply them.

**Charging.** Charge a direct message as a whole before reading it, and charge
a referral message byte by byte as it is read. Count the tag, and count
duplicate and invalid messages too. A return token counts as part of its
publication.

**An empty budget.** Stop reading from the peer until the budget can cover the
next message or byte. Do not close the connection, because a reconnect costs
both sides a handshake. Both kinds of message share one stream, so a stall of
one kind holds back the other. Each socket also arrives from other peers, so
discovery does not depend on one sender.

**Staying inside the direct budget.** A sender's own pacing keeps it inside
the budget. If its ContactInfo changes faster than the budget allows, it sends
only the newest record once the budget refills.

**Staying inside the referral budget.** A sender keeps its own copy of each
recipient's referral budget, so that it never starts a pass that would stall.

- **Copy.** For each outgoing peer, keep the copy bucket from the table of
  the validator's own pace. It has the recipient's capacity and a slightly
  lower refill rate. Keep the copy for the identity across connections and
  reconnects.
- **Choosing a recipient.** Start a pass only to a recipient whose copy covers
  every message of the pass.
- **Charging.** Charge each referral message to the copy when it is queued. If
  the copy cannot cover the next message of a pass, abandon the pass.

A sender that restarts loses its copies while each recipient keeps its budget,
so its first pass to a recipient can stall. A full IPv4 pass behind an empty
budget takes 47 seconds to read, and a full IPv6 pass takes 141 seconds. Both
leave the next publication inside the 15-minute lease. A sender that ignores
the copy delays only its own direct messages.

### Enforcing the other buckets for a peer

**Connections.** Charge each connection that an identity opens to its bucket
for accepted connections. When the bucket is empty, close the new connection
as soon as the peer is authenticated, and keep the identity's stored record.
The handshake has been paid for by then, and the handshake limits bound it.

**Changed records.** A record is changed when it differs from the stored one.
Charge each changed record to the identity's bucket for changed records. When
the bucket is empty, keep the stored record, renew its lease, and hold the
newest changed record. Apply it when the bucket refills.

**Datagrams.** Charge every QUIC datagram on a connection to its datagram
bucket, as section 2 describes. When the bucket is empty, close the
connection as a violation. Dropping the datagrams instead would look like
loss to the sender.

### Dials

A peer can make a validator dial an address of the peer's choosing, either by
publishing a new Beacon socket or by sending a referral hint. Each dial sends
QUIC Initial packets of 1,200 bytes to that address, so an unlimited dial
trigger turns the mesh into a traffic reflector. One dial scheduler handles
both sources and applies every limit below.

**Socket checks.** Do not dial a socket that has port 0 or an address that is
unspecified, loopback, private, link-local, multicast, broadcast, or
IPv4-mapped IPv6. A test cluster can relax the address checks by
configuration. Do not dial a published socket that is already the verified
socket of another identity.

**Cost of one dial.** Send no more Initial packets than the limit for one
dial before the destination replies, each padded to 1,200 bytes. A Retry is a
reply. It shows that the address answers QUIC, so the count starts again for
the Initial packets that carry the Retry token. Any other reply continues the
handshake. The handshake deadline covers the whole dial.

**One dial per identity.** Keep at most one dial in flight for each identity.
If the identity publishes another socket during the dial, remember only the
newest one and dial it after the current dial ends.

**Socket changes per identity.** Charge dials to an identity's published
socket to its bucket for new Beacon sockets. The first dial to an identity
spends a token, and so does a dial that fails. While the bucket is empty,
keep the newest published socket and dial it when a token arrives.

A redial of an already verified socket after its connection drops spends no
token. Back off between such redials on the redial schedule, whose cap rises
once the owner's lease expires. Shorten each delay by a random share of up to
half, so that validators that lost a peer at the same moment do not redial it
in step. Reset the backoff only after a connection to the peer has stayed up
for the time in the table.

**Waiting for the return dial.** If the peer has not dialed back within the
wait for a return dial, counted from the first publication, close the
outgoing connection and treat the dial as failed. Do not count the failure against a referrer.

**Dials per destination prefix.** Group destinations by /24 for IPv4 and /48
for IPv6. A dial takes a token from its prefix when it starts. A dial that
verifies its peer returns the token at once, and a dial that fails returns it
after the delay in the table. Drop a prefix's state when all its tokens are
back.

A peer that aims bogus sockets at a prefix could use up its tokens and block
honest dials to the validators there. Three rules prevent that.

- **Redials take no token.** A redial targets a socket this validator has
  already verified and requires the same node key, so no peer chooses its
  destination. Only the backoff above limits redials.
- **Separate pools.** Each prefix has one pool of tokens for hint dials and
  another for dials to published sockets. Bogus hints cannot block a dial to
  a socket that its owner published.
- **A share for each referrer.** Hints from one referrer hold only a small
  share of a prefix's hint tokens at a time.

### Referral hints

`M` is the number of roster identities to which the validator lacks a
verified connection. At most `M` hints can be useful, however many arrive. In a settled mesh `M` counts only the validators
that are offline. At a cold join `M` is 3,999.

**Filter before queueing.** Drop a hint whose socket is the validator's own, is
already verified, has a dial in flight, or failed recently. When `M` is zero,
drop every hint. These checks cost no dial.

**Retries.** Remember a failed socket and drop hints for it until its retry
time. Lengthen the period on each further failure, on the schedule for a
failed hinted socket. When the record of failed sockets is full, forget the
oldest first.

**Queued candidates.** Bound the candidates queued for each referrer and in
total. When the total is reached, evict from the referrer that
holds the most. Take candidates for dialing from the referrers in turn, so one
referrer's backlog cannot delay the others. If several referrers list the same
socket, queue it once.

**Dial window for each referrer.** Limit the hint dials in flight for one
referrer with a window.

- The window starts at the size in the table.
- Each dial that verifies its peer widens the window by one, up to `M`.
- Each dial that fails halves the window, down to one, and keeps its place in
  the window for 60 seconds.

The referrer penalty in section 3 suppresses a referrer whose window stays
small.

**Limits across the validator.** Bound the hint dials in flight. Once the
failed hint dials of the past 60 seconds reach their limit, start no new hint
dial until the count drops below it. Redials and dials to published sockets do not count
toward either limit and are not paused, so validators still find each other
when hint dials stop.

The simulated times in [protocol section 6](gossip-replacement-design.md#6-cold-discovery) assume that every hint is dialed at once.
The window delays a cold join by a few round trips while it widens.

### Handshakes

Any host that passes address validation can make a validator do a key
exchange and a signature without holding a roster key, as [protocol section 7](gossip-replacement-design.md#7-design-decisions)
describes. The steps below bound that work. Apply them in this order and drop the
packet without a reply at the first step that fails.

1. **Validate the source.** Require a valid Retry token or return token. Every
   later step relies on the source address being genuine.
2. **Check for a ban.** Drop the packet if the source is banned or blocked.
3. **Classify the source.** A source is **known** if its address matches the
   Beacon socket in a live ContactInfo record or a last verified socket.
   Every other source is **unknown**.
4. **Limit each source.** Count IPv4 sources by address and IPv6 sources by
   /64, for limits, blocks, and bans alike.
5. **Limit the pools.** Unknown sources share a small pool. Known sources use
   the rest of the total and are never displaced by unknown ones.

This document does not set the values of these limits. They depend on how
many handshakes a validator can afford, which has to be measured. The tables
at the start of this section list them as open.

**Benchmark.** Measure the following on validator hardware, alongside the
validator's normal load.

- The CPU time of a completed handshake on the accepting side.
- The CPU time of a handshake that the dialer abandons after the accepting
  side has signed.
- The memory held by one handshake in flight.
- The highest handshake rate that leaves the validator's other work
  unaffected.

**After the dialer's certificate arrives.** Look up its key in the stake roster
before verifying its signature, and close the connection without verifying if
the key is absent.

**Blocking a source.** If a handshake from an unknown source ends without
authenticating a roster key, block that source. Lengthen the block on each
further failure, on the block schedule. This covers a handshake that times
out and a key that is not on the roster. When the block list is full, evict
the block that expires soonest. Known sources are only rate-limited,
because a validator with an older roster can fail this way honestly.

**Banning a source.** If a source presents a certificate and its
`CertificateVerify` signature does not verify, ban that source. Lengthen the
ban on each repeat, on the ban schedule. The ban applies to known and
unknown sources alike, because no honest implementation sends a signature
that fails. The Retry token proves that the source received a packet at the
address, so a host cannot get another host's address banned by spoofing it.
When the ban list is full, evict the ban that expires soonest.

**State for each source.** Forget a source's block or ban entry when its
doubling resets. Drop a source's handshake bucket once it is full again,
because a full bucket carries no information. When the state for unknown
sources is full, evict the bucket closest to full.

**Newcomers.** A newcomer is unknown to every validator at first, and only its
first contacts depend on the unknown pool. A validator that learns the
newcomer's socket from a referral dials it and publishes with a return token. The
newcomer dials back with the token, and its publication makes its address
known.

Two limits of this scheme remain.

- A newcomer's first contact with its seed carries no token and uses the
  seed's unknown pool. [Protocol section 7](gossip-replacement-design.md#7-design-decisions) describes the resulting attack.
- A validator whose outgoing address differs from its Beacon address stays
  unknown to a peer until that peer has dialed it.

## 2. QUIC implementation

This section applies when QUIC is the authenticated channel. Every
implementation must meet these requirements, whichever QUIC library it uses.

### Protocol settings

The handshake must stay secure against an attacker with a quantum computer.
Records carry no signature, so their integrity rests on the keys of the
connection. Both the key exchange and the authentication are therefore
post-quantum.

| Setting | Value |
| --- | --- |
| QUIC version | 1 |
| TLS | 1.3, with both peers authenticated |
| Key exchange | ML-KEM-768 alone, with no classical group |
| Cipher suite | `TLS_AES_256_GCM_SHA384` |
| Node key | One post-quantum algorithm for every validator, not yet chosen |
| ALPN identifier | `solana-beacon/1/<cluster>` |
| Address validation | A Retry, or a return token |
| Streams | One unidirectional stream from the dialer for all Beacon messages |
| Keepalive | A PING frame from the dialer every 20 s on an idle connection |
| Idle timeout | 60 s |
| Early data, resumption, and migration | Disabled |
| Datagrams | Disabled |

To form `<cluster>`, concatenate the 32-byte genesis hash and the 32-byte
network domain in that order, then encode the result in lowercase
hexadecimal. A peer on another cluster offers a different identifier, and the
handshake fails before either side signs.
[Address validation](https://www.rfc-editor.org/rfc/rfc9000.html#section-8.1.2) · [Idle timeout](https://www.rfc-editor.org/rfc/rfc9000.html#section-10.1)

The keepalive interval is a third of the idle timeout, so one lost keepalive
does not close the connection.

Offer and accept only the key exchange, cipher suite, and node key algorithm
in the table. A peer that offers anything else fails the handshake, so no attacker
can negotiate a connection down to a classical algorithm.

### Authentication

Each peer presents a certificate that carries its node key and proves
possession of the private key during the handshake. With a signature key the
proof is a signature in `CertificateVerify`. With a KEM key, such as ML-KEM,
the peer proves possession by decapsulating a ciphertext made for its key.
The accepting side looks the public key up in the stake roster, as [protocol
section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) describes. The dialer does the same and, when it expects a particular
identity, requires that identity's key. [Handshake](https://www.rfc-editor.org/rfc/rfc9001.html#section-4.1)

A TLS library with a custom certificate verifier lets the verifier accept any
proof. Both sides must verify the proof against the key in the certificate,
then check that the key is on the stake roster.

Accept one certificate and no chain. Reject a handshake message over the
limit for one message, and close the connection once a peer's handshake
messages exceed the limit for their total. Section 1 gives both. In Quinn, `TransportConfig::crypto_buffer_size` sets the
total.

The algorithm of the node key, its code point in TLS, and the encoding of
the key in a certificate are open. Every implementation must use the same
choice.

### Handshake size

| Item | Bytes |
| --- | ---: |
| ML-KEM-768 key share from the dialer | 1,184 |
| ML-KEM-768 ciphertext from the accepting side | 1,088 |
| Node public key, assumed | At most 1,200 |
| Proof of possession, assumed | At most 1,100 |

- **The dialer's first flight spans two Initial packets.** Its key share alone
  nearly fills one 1,200-byte packet. Section 1 sizes the limit on Initial
  packets for one dial from this.
- **The accepting side replies with several packets.** Its flight carries a
  ciphertext, a certificate, and a signature. It sends them only to a
  validated source, which a Retry or a return token provides.
- **Benchmark with these algorithms.** The benchmark in section 1 must
  measure the handshake with ML-KEM-768 and the chosen node key algorithm.

### Tokens

- **Retry tokens.** Bind each token to the client's IP address and port and to
  the original destination connection ID. Authenticate it with a key that only
  the validator holds, and reject a token older than the age limit in
  section 1.
- **Token keys.** Rotate the key of each kind of token at the interval in
  section 1, and accept tokens made with the current key or the previous one.
- **Used return tokens.** Remember a used return token until it expires. When
  that record is full, treat further return tokens as absent. That costs the
  dialer a Retry round trip and nothing else.
- **Return tokens.** The dialer carries a return token in the token field of
  its Initial packet. The stack must create a token for a given IP address,
  accept it once in an Initial from that address as address validation, and
  treat an invalid, expired, or reused token as absent. A dialer must be able
  to attach a token it was given to a dial.

### Work before validation

The limits in section 1 start once a token has validated the source. Anyone
can send packets before that point, with any source address. The QUIC stack
must keep the work and the replies for those packets small.

- **No public-key work.** Do no key exchange and no signature for a source
  that has not returned a valid Retry token. Hand the first packet to the
  application before any TLS processing, so that the application can answer
  with a Retry.
- **Check the token first.** Validate a Retry token before deriving Initial
  keys. A packet with a forged token then costs no key derivation.
- **Bound Initials without a token.** Such a packet costs a derivation of
  Initial keys and a Retry reply. Admit them through one budget for the whole
  validator, and drop the rest before deriving keys and without a reply. Keep
  no state for each source, because the source address is not yet proven and
  an attacker can forge any validator's address. The value of the budget is
  open and belongs to the benchmark in section 1.
- **Drop when saturated.** Once the number of pending connection attempts
  reaches its limit, drop new Initials without deriving keys and without a
  reply.

### Replies to unvalidated sources

A reply goes to the address the packet claims, which an attacker can forge.
No reply may be larger than the packet that caused it.

| Packet received | Reply | Requirement |
| --- | --- | --- |
| Initial in a datagram under 1,200 bytes | None | Drop it. |
| Initial without a token | Retry | Send one Retry for each Initial that the budget admits. |
| Initial with an invalid token | Close with `INVALID_TOKEN` | Send at most one per fixed interval. |
| Packet for an unknown connection | Stateless reset | Send at most one per fixed interval, and make it smaller than the packet. |
| Packet with an unsupported version | Version Negotiation | Reply only to datagrams of at least 1,200 bytes, and limit replies per second. |

### Pending connection attempts

A QUIC stack holds each attempt, with the datagrams that follow it, until the
application accepts or rejects it. Set these limits explicitly. Library
defaults are sized for general servers and are far too large for Beacon.

Section 1 gives the three limits: the number of pending attempts, the bytes
buffered for one attempt, and the bytes buffered for all of them.

### Streams and flow control

The read budgets in section 1 count message bytes. The transport must stop a
peer from consuming memory or work outside them.

- **Streams.** The accepting side allows the dialer one unidirectional stream
  and never grants another. It allows no bidirectional streams. The dialer
  allows the accepting side no streams. Close the connection if the stream is
  reset or finished.
- **Flow control.** Set the stream and connection receive windows to the
  size of one message. Enforce a read budget by leaving data unread, so
  the window stays closed. Do not read into a queue and throttle afterwards.
- **Unsent bytes.** The stack must report whether a stream holds bytes that
  it has not yet sent. [Protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) defines a writable connection by that test.
- **Connection IDs.** Migration is disabled, so allow the peer the smallest
  number of connection IDs that QUIC permits.

### Traffic inside a connection

The read budgets count message bytes. A peer can also send datagrams that
carry no message bytes, and each one costs a decryption. Section 1 limits the
datagrams received on one connection with a token bucket.

- **Count datagrams, not frames.** The stack must report the number of
  datagrams received on each connection. A frame count is not enough, because
  a datagram that holds only padding carries no countable frame. The size of
  a datagram bounds the frames inside it.
- **Polling.** If the stack only reports the count, read it for every
  connection at least once per second, charge the difference to the bucket,
  and close the connection when the bucket is empty. Reading the count must
  not take a lock that other connections share.
- **Reaction time.** Polling detects a flood and does not prevent it. Between
  two readings a peer can send any number of datagrams, and the stack
  processes all of them. A stack that charges the bucket as each datagram
  arrives removes that gap.
- **Count after decryption if possible.** A count taken before decryption
  includes forged datagrams. An attacker on the path, who sees the connection
  ID, can then inflate a peer's count and get its connection closed. Forged
  datagrams from elsewhere cannot, because the connection ID is random and
  migration is disabled.
- **Key updates.** The stack must reject a key update from a peer that
  arrives before the previous one is complete, as QUIC requires.

Quinn meets these requirements by polling. `Connection::stats()` returns the
datagram count in `udp_rx.datagrams` and takes only that connection's lock.
Quinn increments the count before decryption, has no limit of its own on
datagrams, and reports no count of key updates. It closes a connection with
`KEY_UPDATE_ERROR` when a peer updates its keys again before Quinn has sent
a packet under the new keys. Charging the
bucket inside the stack, after decryption, needs a patch.

## 3. Implementation traps

Each rule below closes a gap that a straightforward implementation can leave
open.

### Authenticating the peer

- **Pin the key when the identity is known.** A dial to a published socket,
  and a redial of a verified socket, must fail unless the peer presents the
  expected node key. Only a hint dial accepts any roster key.
- **A hint dial can reach the validator itself.** A referral pass lists the
  recipient's own socket, and a NAT can route a dial back to its origin. Drop
  hints that match the validator's own Beacon socket. If a dial is answered
  with the validator's own key, close it and do not count a failed hint.
- **A hint dial can reach an identity that is already connected.** Close the
  new connection and keep the existing connection and record. Only the owner's
  publication changes its socket. Count the hint as unusable.

### Decoding messages

Messages carry no length prefix, so the receiver learns where a message ends
only by decoding it.

- **Decode incrementally.** Keep the decoder's position between reads. A
  decoder that starts over from the first byte whenever more data arrives does
  quadratic work when a peer sends one byte at a time.
- **Check a count before allocating for it.** A referral count is a `u16`, so it
  can claim 65,535 entries. Before reserving memory, check that the entries
  fit in what remains of the message limit. The IPv6 count follows the IPv4
  entries, so check it when it arrives.
- **Invalid counts.** Close the connection if a ContactInfo lists no services
  or more than its limit, if a return token is empty or longer than its
  limit, or if a referral message lists no sockets. An honest referral
  message always carries the sender's own socket. Ignore a socket that appears
  twice in one referral message.

### Connection deadlines

| Timer | Value | Action |
| --- | --- | --- |
| First publication | 5 s after the handshake completes | The accepting side closes a connection that has not delivered a valid publication. |

The handshake deadline in [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) ends when the peer is authenticated. This
timer, the keepalive and idle timeout in section 2, and the lease in [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh)
keep an authenticated peer from holding a connection that carries no
publications.

### Referral passes

- **A stalled recipient.** A pass stays with one recipient across ticks. A
  recipient can stop reading after it is chosen, or grant flow-control credit
  one byte at a time. A sender that waits for it stops all referrals from the
  validator. [Protocol section 4](gossip-replacement-design.md#4-referral) abandons the pass when the recipient is not writable,
  and [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) defines writable so that one byte of credit does not pass. A
  stalling recipient then costs one tick each time it is chosen, and its
  unsent message keeps it out of the choice until the message drains.
- **No referral on connect.** Only the tick starts a pass, and it chooses the
  recipient at random. A new connection must not trigger a pass, or a peer
  that reconnects in a loop would claim every pass. [Protocol section 6](gossip-replacement-design.md#6-cold-discovery)
  describes how a newcomer joins without one.

### Penalising a referrer

A node that refuses dials makes every referrer that lists its socket look
unreliable. A penalty based on the number of failed hints lets a few such
nodes turn a validator against its honest referrers.

Judge a referrer by the share of its hints that failed. Penalise it only when
more than half of its remembered dialed hints failed. Do not count a failure for
a socket that another referrer also listed in the same period.

A penalised referrer's hints are dropped on the suppression schedule in
section 1. When
the period ends, start the referrer's dial window at 1 and its record of
dialed hints empty.

### Admitting handshakes

- **Validate before counting.** Apply the handshake limits, blocks, and bans
  in section 1 only to a source that a Retry token has validated. A limit
  keyed by an unvalidated address lets anyone exhaust another host's budget.
- **IPv6 sources.** One host can use every address in its /64, so limits,
  blocks, and bans keyed by the full address do not bind it. Section 1 keys
  them by /64.
- **Shared addresses.** A ban covers every host behind the address. An
  attacker that shares an address with a validator, or sits on the path to it,
  can get that address banned for up to an hour.

### Reconnecting after a violation

A peer whose connection was closed for a protocol violation can dial again at
once, and each attempt costs the accepting side a handshake.

After closing a connection for a violation, refuse that identity's incoming
connections on the refusal schedule in section 1. The handshake must complete before the identity is known, so close
a refused connection as soon as the peer is authenticated. The per-source
handshake limit bounds the cost of those handshakes.

## 4. Open issues

The issues below still need a decision, a rule, a value, or a check. They
concern the limits and the implementation. The [protocol chapter](gossip-replacement-design.md#8-open-issues) lists the
open issues of the protocol itself.

### Rules that conflict

- **First publication deadline and read stall.** The accepting side closes a
  connection that delivers no valid publication within 5 seconds. It also
  stops reading while the direct message budget is empty. A peer with large
  records that reconnects several times in two minutes is stalled past the
  deadline and closed.

### Rules not yet written

- **Violations.** No list says which events count as a protocol violation for
  the reconnect penalty. A missed first publication deadline is one unlisted
  case.
- **Hints that fail the socket checks.** They are dropped at no cost to the
  referrer and do not count toward its penalty, although no honest referrer
  sends them.
- **Known sources.** The handshake limits do not say whether a known source
  matches by IP address alone or by address and port. Matching the port too
  narrows what one roster identity makes known.
- **Destination ports.** A dial can target any port, including those of
  well-known UDP services.
- **Node key algorithm.** The algorithm of the node key, its code point in
  TLS, and its certificate encoding are not chosen. The handshake size limits
  assume a key of at most 1,200 bytes and a proof of at most 1,100 bytes,
  which ML-KEM-768 meets.

### Residual risks of the fixes

- **Many IPv6 prefixes.** An attacker with a large IPv6 allocation can
  validate from millions of /64 prefixes, and a block of one /64 does little
  against a /48. The per-source limits and the block list then do not bind.
  Only the bucket for all unknown sources bounds such an attacker.
- **Held changes.** While the bucket for changed records is empty, peers keep
  an honest validator's old record for up to 5 minutes after its fifth change
  in a row.
- **Bans on shared addresses.** Section 3 describes how an attacker gets a
  validator's address banned.
- **Hint failure budget.** Colluding referrers can keep the budget of 64
  failed hint dials per minute used up and pause hint dialing. Redials and
  dials to published sockets continue.
- **Datagram counting in Quinn.** Section 2 describes the two gaps of counting
  by polling before decryption. An attacker on the path can get an honest
  peer refused for a violation, and a peer can flood a connection for one
  polling interval.
- **Token replay on the path.** A return token travels unencrypted in the
  first packet. An observer on the path can use it before the peer does, and
  the peer then starts without a token.

### Not yet verified

- **Executable checks.** The example covers publication pacing, lease
  renewal, referral batching, the read budgets, and the sender's budget copy. It
  does not model dials, hints, redials, handshakes, return tokens, or any rule
  in sections 2 and 3.
- **QUIC stack.** No implementation has been checked against the requirements
  in section 2. Creating a token for a given address and attaching one to a
  dial are new requirements on the stack.
- **Handshake message size.** No TLS library has been checked for a limit of
  4,096 bytes on one handshake message.
