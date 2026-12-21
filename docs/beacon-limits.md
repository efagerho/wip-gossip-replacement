# Beacon limits

This chapter states each Beacon limit and how its value is derived. The
[implementation chapter](beacon-implementation.md) gives the rules that enforce the limits.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A link to an "implementation section" leads to the [implementation chapter](beacon-implementation.md).

- **Status.** A **derived** value follows from other values. A **chosen**
  value is a judgement. An **open** value is not set yet.
- **Token bucket.** A bucket holds tokens, and each use takes one. The
  capacity is how many tokens it holds when full. The refill rate is how
  fast tokens come back. A bucket starts full.
- **`M`.** The number of roster identities without a verified connection.

## 1. Rate limits

A peer is a roster identity that has authenticated. Each limit below is
counted per identity. A peer does not reset a limit by reconnecting or by
changing its address.

### Token buckets for each peer

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Direct message bytes read | 4,096 bytes | 8 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Referral message bytes read | 262,144 bytes | 512 bytes per second | 512 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| New Beacon sockets dialed for the peer | 4 dials | 1 dial per 5 minutes | 20 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Connections accepted from the peer | 4 connections | 1 connection per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Changed ContactInfo records applied | 4 records | 1 record per 5 minutes | 20 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| QUIC datagrams received on one connection | 512 datagrams | 4 datagrams per second | 128 s | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits), [Implementation 2](beacon-implementation.md#2-quic-implementation) |

- **Direct message bytes.**
  - *Refill rate.* The largest honest average is 774 / 300 + 82 / 80 = 3.61
    bytes per second. 8 is a little more than twice that.
  - *Capacity.* A new connection opens with a 774-byte publication and an
    82-byte snapshot update, 856 bytes. The connection bucket admits 4 in a
    row, 3,424 bytes, which 4,096 holds.
- **Referral message bytes.**
  - *Refill rate.* The largest honest average is 164 bytes per second, from
    the table below. 512 is about three times that.
  - *Capacity.* One IPv6 pass over the largest roster of 8,000 sockets is
    8 × 16,367 + 13,109 = 144,045 bytes. 256 KiB holds it with 82% to spare.
- **New Beacon sockets.** The capacity covers the first dial, one change, and
  two dials that fail through packet loss. These dials go to the peer's own
  address, so the bucket only limits how often a peer makes validators dial
  it.
- **Connections accepted.**
  - *Refill rate.* An honest peer redials at most once per 5 minutes when
    its backoff is at its longest, so the bucket refills at that rate. A peer
    with an empty bucket gets two more tries before its 15-minute lease
    expires.
  - *Capacity.* 4 covers the first connection, a restart, and two retries.
- **Changed ContactInfo records.** A validator that restarts opens a new
  connection and usually publishes a changed record. The two buckets
  therefore use the same values.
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

### Token buckets for each source address

These limits count handshakes by the address they come from. They apply
after a token has shown that the address is real, and before the validator
knows which peer is dialing.

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Handshakes for a known source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for an unknown source | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Handshakes for one source.** Open until the [benchmark](beacon-implementation.md#handshakes). The value must
  admit a primary and its backup behind one address, with retries.

### Token buckets across all peers

| Token bucket | Capacity | Refill rate | Time to fill | Status | Section |
| --- | ---: | ---: | ---: | --- | --- |
| Initials without a token admitted | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Closes for an invalid token | 1 close | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Stateless resets | 1 reset | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Version Negotiation replies | Not set | Not set | Not set | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Handshakes for all unknown sources | Not set | Not set | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Handshakes for all sources | Not set | At least 500 per second | Not set | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Hint dials | Between 2 and 64 dials | Between 1 dial per minute and 1 dial per second | 64 s to 2 minutes | Chosen | [Implementation 1](beacon-implementation.md#referral-hints) |

- **Initials without a token.** Open until the benchmark. Each admitted
  packet costs one derivation of Initial keys and one Retry.
- **Closes, resets, and Version Negotiation.** Open.
- **Handshakes for all unknown sources.** Open until the benchmark. It must
  be a small share of the total.
- **Handshakes for all sources.** Open until the benchmark. The floor is the
  honest peak: all 3,999 peers reconnect over 8 seconds, 3,999 / 8 = 500 per
  second.

- **Hint dials.** A hint dial takes a token when it starts. It gets the
  token back if a roster identity answers. Only dials that fail use up the
  bucket.
  - *Refill rate.* The rate depends on how much of the stake the validator
    is connected to. A validator connected to none of the stake refills at 1
    dial per second. A validator connected to half of it refills at 1 dial
    per 2 seconds, and so on. A validator that is joining needs many hint
    dials and gets the fast rate. A validator in normal operation needs few
    and gets a slow rate.
  - *Why stake and not the number of identities.* Registering an identity
    costs almost nothing. An attacker could register many and leave them
    offline to make validators dial faster. Those identities hold almost no
    stake, so they do not change the rate.
  - *Lowest rate.* The rate never drops below 1 dial per minute. A validator
    connected to all the stake can then still reach a backup or a small
    validator. The cost shows when an attacker keeps every bucket empty: the
    [simulated join](gossip-replacement-design.md#6-cold-discovery) then takes a median of 111 s. A lowest rate of 1 dial
    per 15 seconds would give 44 s.
  - *Capacity.* The capacity follows the same rule as the refill rate. A
    validator connected to none of the stake can have 64 hint dials in
    flight, one connected to half of it 32, and so on, down to 2. The
    capacity is also the largest [burst](#3-traffic-the-mesh-can-point-at-one-address) of failed dials, so a validator
    in normal operation cannot be made to send a large burst.
  - *Cost of the shrinking capacity.* A joining validator dials more slowly
    as it connects to more of the stake. The [simulated join](gossip-replacement-design.md#6-cold-discovery) takes a
    median of 11.04 s. With a fixed capacity of 64 it took 9.40 s, and with a
    capacity of 2 throughout it takes 11.25 s, because most residents dial the
    newcomer themselves.

No limit covers the bytes read from all peers together. With 3,999 peers
the two read budgets allow at most 31,992 bytes of direct messages and
2,047,488 bytes of referral messages per second.

### Other rate limits across all peers

| Other limit | Value | Status | Section |
| --- | --- | --- | --- |
| Age of a Retry token it accepts | At most 10 s | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Age of a return token it accepts | At most 1 hour, accepted once | Chosen | [Protocol 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) |
| Rotation of the token keys | Every hour, and the previous key stays valid | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Next dial of a hinted socket that an already connected identity answered | After 5 minutes | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Token ages.** A Retry token must outlive one round trip. One hour for a
  return token covers the early redials after both connections are lost.
- **Rotation of the token keys.** A validator accepts tokens made with its
  current key or the one before. A return token lives for 1 hour, so a key
  must stay valid for at least that long after it is replaced.
- **Hinted socket that a connected identity answered.** The dial succeeds
  and gets its token back, so the bucket does not limit it. Without this
  wait, the validator would dial the socket again on every referral that
  lists it. A hinted socket that does not answer is not remembered.

### The validator's own pace

A receiver does not enforce these. They are the rates at which an honest
validator dials and sends referrals.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Initial packets for one dial | 4 before the destination replies, and 4 more after a Retry | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Initial packets for one hint dial | 2 before the destination replies, and 4 more after a Retry | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Wait for the first reply to a hint dial | 1 s | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Ticks a referral pass waits for its recipient | 4 | Chosen | [Protocol 4](gossip-replacement-design.md#4-referral) |
| Redial of a verified socket | 1 s apart, doubling to 5 minutes, then to 1 hour after the lease expires | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Reset of the redial backoff | After a connection has stayed up for 5 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Initial packets.** The first flight takes two packets, and two more allow
  a retransmission of each. An unanswered address receives at most
  4 × 1,200 = 4,800 bytes. A Retry makes the dialer send its first flight
  again, so the count starts again.
- **Initial packets for a hint dial.** The first flight is sent once, with no
  retransmission, so an unanswered address receives 2 × 1,200 = 2,400 bytes.
- **Wait for the first reply.** One second covers a round trip of any honest
  path and is when a QUIC stack would first retransmit. A referral lists the
  socket again within about half a second in a settled mesh, and that
  referral is the retry.
- **Ticks a pass waits.** A 16 KiB message needs two round trips on a fresh
  connection before the recipient can take the next one. 4 ticks are one
  second, which allows that at a round trip of 400 ms, or one retransmission
  at 200 ms.
- **Redial.** The slowest redials are 30 to 60 minutes apart, 45 minutes on
  average. With 2,000 identities out of reach, a validator sends
  2,000 × 4,800 / 2,700 = 3,556 bytes per second.
- **Reset of the redial backoff.** 5 minutes is the cap of the backoff before
  the lease expires.

## 2. Size limits

### Size limits for each peer

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Outgoing connections waiting for a return dial | 1, closed after 10 minutes | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Queued candidates from the peer's hints | `M` | Derived | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Waiting for a return dial.** The peer's dial back can wait up to 5
  minutes for a token in its bucket for new Beacon sockets. 10 minutes is
  twice that.
- **Queued candidates.** At most `M` hints can be useful. A referrer always
  keeps at least one candidate, whatever the other referrers send.

### Size limits for each source address

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Bytes buffered for one pending attempt | 8 KiB | Chosen | [Implementation 2](beacon-implementation.md#2-quic-implementation) |

- **Bytes buffered.** The dialer's first flight is two 1,200-byte packets,
  2,400 bytes. 8 KiB holds it three times.

### Size limits across all peers

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Pending connection attempts | At most the handshakes in flight | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Bytes buffered for all pending attempts | Pending attempts × 8 KiB | Open | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Handshakes in flight | At least 5 s of the total handshake rate | Open | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Sources with handshake limiter state | 65,536 unknown sources, and one known source for each roster identity | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Used return tokens remembered | 65,536 | Derived | [Implementation 2](beacon-implementation.md#2-quic-implementation) |
| Queued candidates | `2 × M` | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |
| Hinted sockets remembered after a connected identity answered | 512 | Chosen | [Implementation 1](beacon-implementation.md#1-enforcing-the-limits) |

- **Pending connection attempts.** Open. There is no use in holding more
  attempts than the validator can run handshakes for.
- **Handshakes in flight.** Open until the benchmark. A handshake can last
  until the 5-second deadline. At the floor of 500 per second that is 2,500.
- **Sources with handshake limiter state.** At most one known source for each
  roster identity. The cap for unknown sources bounds memory.
- **Used return tokens.** A used token is remembered for at most its 1-hour
  lifetime. 65,536 entries allow 8 uses an hour for each of 8,000 identities.
- **Queued candidates.** `M` useful hints and as many again that fail. Each
  referrer's first candidate is kept outside this total, which adds at most
  one entry for each roster identity.
- **Hinted sockets remembered.** The cap bounds memory.

## 3. Traffic the mesh can point at one address

A peer can make validators dial an address that is not a Beacon node. Nothing
answers, and the address receives the packets of each dial. This section
gives how much traffic that is.

The figures assume 3,999 validators, all dialing the same address.

- A hint dial that gets no answer sends 2,400 bytes.
- Any other dial that gets no answer sends 4,800 bytes.

### Hints

A peer sends hints that name the address. Each validator dials as fast as its
bucket for hint dials refills.

| Case | One validator sends | The address receives |
| --- | ---: | ---: |
| Normal operation: validators are connected to all the stake | 1 dial per minute, 40 bytes per second | 160 KB per second |
| Worst case: every validator has lost all its peers | 1 dial per second, 2,400 bytes per second | 9.6 MB per second |
| One-off burst in normal operation | 2 dials, 4,800 bytes | 19.2 MB |
| One-off burst in the worst case | 64 dials, 153,600 bytes | 614 MB |

More attackers do not raise these figures, because all hints share one bucket
at each validator. In normal operation a validator needs 2 minutes to refill
an empty bucket.

### Published sockets

A peer cannot point dials at another address by publishing it. A record
carries only a Beacon port, and a validator dials that port at the address
the peer's own connection came from. The peer has proven that it receives
packets there.

### Redials

A validator keeps dialing the last socket of a peer that has gone away, once
every 30 to 60 minutes. This reaches an address only if a validator once ran
Beacon there.

| Case | One validator sends | The address receives |
| --- | ---: | ---: |
| For each identity that has left the address | 1 dial per 45 minutes, 1.8 bytes per second | 7.1 KB per second |

### An address that answers QUIC

If the address answers a dial with a Retry, the validator sends 4 more Initial
packets. A hint dial then sends 7,200 bytes and any other dial 9,600.

## 4. Trade-offs and known issues

A tight limit holds back an attacker and can also slow an honest validator.
This section lists the cases where that shows. The [implementation chapter](beacon-implementation.md#4-open-issues)
lists the open issues of the rules themselves.

The section ignores an attacker who sits on the network path between two
validators. Such an attacker can already drop or delay any packet.

### Limits that can slow an honest validator

- **Connections accepted.** A peer whose path keeps failing gets one
  connection per 5 minutes once its four tokens are spent.
- **Changed ContactInfo records.** Four changes in a row are applied. Peers
  hold the fifth for up to 5 minutes and keep the record before it.
- **One flight for a hint dial.** A hint dial fails if one of its packets is
  lost, and a failed dial does not return its token. The validator dials the
  socket again when another referral lists it. With heavy packet loss, a
  joining validator can empty its bucket and then dials only as fast as the
  bucket refills.
- **Ticks a pass waits.** A recipient that cannot take a 16 KiB message
  within one second loses the rest of that pass.

### What an attacker can still do

- **Use several identities.** The limits for each peer apply to each
  identity separately. An attacker with ten identities gets ten times each
  of those limits.
- **Point the mesh at one address.** No limit counts the dials that go to
  one address, and a hint can name any address. [Section 3](#3-traffic-the-mesh-can-point-at-one-address) gives the
  traffic that results.
- **Slow down hint dials.** An attacker can send hints that always fail and
  so keep a validator's bucket for hint dials empty. The validator then
  makes one hint dial per minute in normal operation. Honest hints still get
  the next token, because of the [choice of referrer](beacon-implementation.md#referral-hints). A newcomer's join
  takes about 111 s under this attack, against 11 s without it. Redials and
  dials to published sockets are not affected.
- **Speed up hint dials by taking stake offline.** Every validator refills
  its bucket faster when more stake is offline. An attacker would have to
  own that stake.
- **Misbehave without being cut off.** A peer that sends only bad hints,
  breaks the message rules, or fails its handshakes keeps its connection
  rights. Only the rate limits hold it back.
- **Leave an address behind.** When a validator stops for good, the mesh
  keeps redialing its last address until the identity leaves the roster.
  The address receives 3,999 × 4,800 / 2,700 = 7,109 bytes per second.
- **Use many IPv6 addresses.** Handshakes from an unknown source are
  counted by address, or by /64 for IPv6. An attacker with a large IPv6
  allocation has millions of /64 prefixes, so that limit does not stop it.
  Only the bucket for all unknown sources does.

### Values that are not yet set

- **Handshake limits.** Eleven limits are open, among them every handshake
  bucket, the budget for Initials without a token, and the number of
  handshakes in flight. Most wait for the [benchmark](beacon-implementation.md#handshakes).
- **Unknown sources and a cold join.** Two needs conflict. The bucket for
  all unknown sources should be small, so that strangers cannot crowd out
  known peers. But a newcomer knows nobody, so the roughly 2,000 residents
  that dial it in its first seconds all pass through that bucket. No single
  value fits both, and no rule yet lets a newcomer use a larger one.
