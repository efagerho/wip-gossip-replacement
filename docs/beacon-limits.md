# Beacon limits

This chapter states each Beacon limit and how its value is derived. The
[implementation chapter](beacon-implementation.md) gives the rules that enforce the limits.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A link to an "implementation section" leads to the [implementation chapter](beacon-implementation.md).

- **Status.** A value is **derived** from other values, **chosen** as a
  judgement, or **open** until a benchmark or a decision.
- **Token bucket.** The capacity is the most a peer can use at once, and the
  refill rate is its long-run average. A bucket starts full.
- **`M`.** The number of roster identities without a verified connection.

## 1. Rate limits

A peer is an authenticated roster identity. The limits are
keyed by identity, not by address, and persist across connections.

### Token buckets for each peer

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Direct message bytes read | 4,096 bytes | 8 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Referral message bytes read | 262,144 bytes | 512 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| New Beacon sockets dialed for the peer | 2 dials | 1 dial per 5 minutes | 10 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Connections accepted from the peer | 4 connections | 1 connection per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Changed ContactInfo records applied | 4 records | 1 record per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| QUIC datagrams received on one connection | 512 datagrams | 4 datagrams per second | 128 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits), [Implementation 2](beacon-implementation.md#2-quic-implementation) |

- **Direct message bytes.**
  - *Refill rate.* The largest honest average is 772 / 300 + 82 / 80 = 3.60
    bytes per second. 8 is a little more than twice that.
  - *Capacity.* A new connection opens with a 772-byte publication and an
    82-byte snapshot update, 854 bytes. The connection bucket admits 4 in a
    row, 3,416 bytes, which 4,096 holds.
- **Referral message bytes.**
  - *Refill rate.* The largest honest average is 164 bytes per second, from
    the table below. 512 is about three times that.
  - *Capacity.* One IPv6 pass over the largest roster of 8,000 sockets is
    8 × 16,367 + 13,109 = 144,045 bytes. 256 KiB holds it with 82% to spare.
- **New Beacon sockets.** The capacity covers the first dial and one change.
  At the refill rate an identity draws 4,800 / 300 = 16 bytes per second from
  each validator.
- **Connections accepted.**
  - *Refill rate.* One per 5 minutes is the cap of the redial backoff. It
    lets a peer be refused twice within the 15-minute lease.
  - *Capacity.* 4 covers the first connection, a restart, and two retries.
- **Changed ContactInfo records.** A restart changes the record and opens a
  connection, so the bucket equals the one for accepted connections.
- **QUIC datagrams.**
  - *Refill rate.* The read budgets sustain (512 + 8) / 1,200 = 0.43
    full-size datagrams per second, and a keepalive adds 0.02. 4 is nearly
    nine times that.
  - *Capacity.* Two full read buckets are 262,144 + 4,096 = 266,240 bytes,
    about 222 datagrams, or 444 with retransmissions. 512 leaves room for
    the handshake.

### Referral load on one recipient

This is the most referral traffic that
one honest sender puts on one recipient. Let `k` be the number of peers the
sender can currently send to.

- **Pass size.** A pass lists the sender's own Beacon socket and one socket
  for each of its `k` peers, so it holds at most `k + 1` sockets.
- **Share of passes.** Each pass goes to one of the `k` peers, chosen
  uniformly, so one recipient gets one pass in `k`.
- **Load.** One recipient therefore receives the pass size times the number
  of passes per second, divided by `k`.

The load is largest for `k = 1`. A sender with one peer sends every pass to
that peer, and its passes are small enough to start one on every tick.

| Sender's verified peers | Address family | Bytes per pass | Passes per second | Bytes per second to one recipient |
| ---: | --- | ---: | ---: | ---: |
| 1 | IPv4 | 5 + 2 × 6 = 17 | 4 | 68.00 |
| 1 | IPv6 | 5 + 2 × 18 = 41 | 4 | 164.00 |
| 3,999 | IPv4 | 16,379 + 7,631 = 24,010 | 2 | 12.01 |
| 3,999 | IPv6 | 4 × 16,367 + 6,557 = 72,025 | 0.8 | 14.41 |

### Other rate limits for each peer

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Failed hint dials for the peer's hints | 16 in the first 60 s, then about 1 per 60 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Refusal of connections after a violation | 1 s, doubling to 5 minutes, reset after 15 minutes | Derived | [Implementation 3](beacon-implementation.md#3-implementation-traps) |
| Bad hints before a penalty | 16, and more than the good hints | Derived | [Implementation 3](beacon-implementation.md#penalising-a-referrer) |
| Suppression of the peer's hints after a penalty | 5 minutes, doubling to 1 hour, reset after 3 hours | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits), [Implementation 3](beacon-implementation.md#3-implementation-traps) |
| Key updates on one connection | One at a time, and no more than the datagram bucket allows | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

- **Failed hint dials.** Follows from the [dial window](beacon-implementation.md#referral-hints): 16 dials at first,
  then a window of one whose failed dial holds its place for 60 s.
- **Refusal after a violation.** The schedule equals the redial backoff. The
  reset is three times the cap.
- **Bad hints before a penalty.** 16 is the starting dial window, which a
  referrer whose every hint fails uses up in its first minute. A full pass
  carries up to 3,999 good hints.
- **Suppression of hints.** The schedule equals the retry of a failed hinted
  socket. The reset is three times the cap.
- **Key updates.** QUIC allows one at a time, and each takes a datagram.

### Token buckets for each source address

These apply to a source that a token has
validated, before the peer is authenticated.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Handshakes for a known source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for an unknown source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Handshakes for one source.** Open until the [benchmark](beacon-implementation.md#handshakes). The value must
  admit a primary and its backup behind one address, with retries.

### Other rate limits for each source address

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Block of an unknown source that fails | 1 s, doubling to 5 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Ban of an unknown source whose proof of possession fails | 5 minutes, doubling to 1 hour | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Reset of the doubling for blocks and bans | Blocks after 15 minutes without a failure, bans after 3 hours | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Block.** At the cap, a source that never authenticates gets one handshake
  every 5 minutes.
- **Ban.** No honest implementation sends a proof that fails, so the ban
  starts at 5 minutes.
- **Reset of the doubling.** Three times the cap of each schedule.

### Token buckets across all peers

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Initials without a token admitted | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Closes for an invalid token | 1 close | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Stateless resets | 1 reset | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Version Negotiation replies | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Handshakes for all unknown sources | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for all sources | Not set | At least 500 per second | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Initials without a token.** Open until the benchmark. Each admitted
  packet costs one derivation of Initial keys and one Retry.
- **Closes, resets, and Version Negotiation.** Open.
- **Handshakes for all unknown sources.** Open until the benchmark. It must
  be a small share of the total.
- **Handshakes for all sources.** Open until the benchmark. The floor is the
  honest peak: all 3,999 peers reconnect over 8 seconds, 3,999 / 8 = 500 per
  second.

The two read budgets have no global counterpart. With 3,999 peers they add up
to at most 31,992 bytes of direct messages and 2,047,488 bytes of referral
messages per second.

### Other rate limits across all peers

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Retry replies | 1 for each admitted Initial | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Age of a Retry token it accepts | At most 10 s | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Age of a return token it accepts | At most 1 hour, accepted once | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Rotation of the token keys | Every hour, and the previous key stays valid | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Failed hint dials | At most 64 in any 60 s | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Retry of a failed hinted socket | After 5 minutes, doubling to 1 hour | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Retry replies.** A Retry is smaller than the 1,200-byte Initial that
  causes it, so one reply for each Initial cannot amplify.
- **Token ages.** A Retry token must outlive one round trip. One hour for a
  return token covers the early redials after both connections are lost.
- **Rotation of the token keys.** With one previous key still valid, the
  interval cannot be shorter than the 1-hour lifetime of a return token.
- **Failed hint dials.** 64 dials of 4,800 bytes per 60 s cap a validator at
  5,120 bytes per second.

### The validator's own pace

A receiver does not enforce these. They are the
rates at which an honest validator dials.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Initial packets for one dial | 4 before the destination replies, and 4 more after a Retry | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Redial of a verified socket | 1 s apart, doubling to 5 minutes, then to 1 hour after the lease expires | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Reset of the redial backoff | After a connection has stayed up for 5 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Initial packets.** The first flight takes two packets, and two more allow
  a retransmission of each. An unanswered address receives at most
  4 × 1,200 = 4,800 bytes. A Retry makes the dialer send its first flight
  again, so the count starts again.
- **Redial.** The slowest redials are 30 to 60 minutes apart, 45 minutes on
  average. With 2,000 identities out of reach, a validator sends
  2,000 × 4,800 / 2,700 = 3,556 bytes per second.
- **Reset of the redial backoff.** 5 minutes is the cap of the backoff before
  the lease expires.

## 2. Size limits

### Size limits for each message

Close the connection on a message outside these limits.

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

- **One Beacon message.** 16 KiB holds the largest publication 21 times and a
  pass over 2,000 IPv4 sockets in one referral message.
- **Services.** A record must list the Beacon service, so the minimum is 1.
- **Sockets in a referral message.** After the tag and two counts, 16,379
  bytes remain, which hold 16,379 / 6 = 2,729 IPv4 sockets or
  16,379 / 18 = 909 IPv6 sockets.
- **Incremental snapshots.** Agave announces at most one.
- **Return token.** 128 bytes hold an address, an expiry time, and an
  authentication tag.
- **Handshake messages.** Assume a public key of at most 1,200 bytes and a
  proof of possession of at most 1,100 bytes. The largest message is a
  certificate with the key and one proof, about 2,550 bytes, which 4,096
  holds. A whole handshake is a hello of about 1,350 bytes, the certificate,
  a proof, and a short finished message, about 5,050 bytes, which 8,192
  holds.
- **Certificates.** A peer authenticates with its own key.

### Size limits for each peer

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
| Hint counts kept for the peer | 2, good and bad, halved every hour | Chosen | [Implementation 3](beacon-implementation.md#penalising-a-referrer) |

- **Incoming connections.** A peer sends all its messages on one connection.
- **Receive windows.** 16 KiB is one message.
- **Connection IDs.** Migration is disabled. 2 is the smallest limit that
  QUIC allows.
- **Dials in flight and published socket waiting.** An identity has one
  Beacon socket.
- **Waiting for a return dial.** The peer's dial back can wait up to 5
  minutes for a token in its bucket for new Beacon sockets. 10 minutes is
  twice that.
- **Queued candidates and dial window.** At most `M` hints can be useful. A
  window that starts at 16 and doubles with each round of dials reaches the
  2,000 sockets of a cold join in seven rounds.
- **Hint counts.** One hour is the cap of the retry for a failed hinted
  socket. The counts are halved and not reset, so the good hints of an
  earlier pass still stand against bad hints that are counted late.

### Size limits for each source address

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Bytes buffered for one pending attempt | 8 KiB | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

- **Bytes buffered.** The dialer's first flight is two 1,200-byte packets,
  2,400 bytes. 8 KiB holds it three times.

### Size limits across all peers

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

- **Roster.** SIMD-0357 admits at most 2,000 staked identities, and each has
  one backup. Near an epoch boundary the roster holds two epochs, 8,000 in
  all.
- **Pending connection attempts.** Open. An attempt beyond the handshakes in
  flight cannot be served.
- **Handshakes in flight.** Open until the benchmark. A handshake can last
  until the 5-second deadline. At the floor of 500 per second that is 2,500.
- **Banned and blocked sources.** The cap bounds memory, at about 2 MiB for
  each list.
- **Sources with handshake limiter state.** At most one known source for each
  roster identity. The cap for unknown sources bounds memory.
- **Used return tokens.** A used token is remembered for at most its 1-hour
  lifetime. 65,536 entries allow 8 uses an hour for each of 8,000 identities.
- **Queued candidates.** `M` useful hints and as many again that fail.
- **Failed sockets remembered.** One for each identity on the largest roster.

## 3. Traffic the mesh can point at one address

No limit is keyed by the destination of a dial. The table gives the most that
one address receives when peers aim every validator's dials at it. A dial
that gets no answer sends 4,800 bytes, and 3,999 validators dial.

| Source of the dials | From one validator | From the whole mesh | Limit that bounds it |
| --- | ---: | ---: | --- |
| Hints, from all referrers together | 64 × 4,800 / 60 = 5,120 bytes per second | 20,474,880 bytes per second | Failed hint dials across the validator |
| Published sockets, for each attacking identity | 4,800 / 300 = 16 bytes per second | 63,984 bytes per second | Bucket for new Beacon sockets, refill |
| Published sockets, first burst of each attacking identity | 2 × 4,800 = 9,600 bytes | 38.4 MB | Bucket for new Beacon sockets, capacity |
| Redials of a socket that its validator has left | 4,800 / 2,700 = 1.8 bytes per second | 7,109 bytes per second | Redial schedule |

- **Hints set the ceiling.** 20.5 MB per second is 164 Mbit/s, or about
  17,000 packets per second, however many identities collude.
- **Published sockets add little.** 40 identities, 1% of the roster, add 2.6
  MB per second, for about 23 MB per second in all.
- **A target that answers QUIC doubles the cost.** After a Retry, each dial
  sends 4 more Initial packets, 9,600 bytes in all.
