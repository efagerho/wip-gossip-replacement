# Implementing Beacon on QUIC

This chapter covers an implementation of the [protocol](gossip-replacement-design.md) on top of QUIC. It
states how to enforce the limits, what Beacon requires of a QUIC
implementation, and the traps of implementing the protocol.

The [limits chapter](beacon-limits.md) gives the value of every limit. The rules here
name a limit and leave its value to that chapter.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A link to a plain "section" stays in this chapter.

## 1. Enforcing the limits

### Enforcing the read budgets

Each peer has two [read budgets](beacon-limits.md#1-rate-limits), one for direct messages and one for
referral messages.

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

**Staying inside the referral budget.** A sender's own pacing keeps it inside
the budget, and it keeps no count of what a recipient has read. If a
recipient's budget is empty anyway, the recipient stops reading. Its
connection is then not writable, so the sender abandons the pass and chooses
again on the next tick.
A full IPv4 pass behind an empty budget takes 47 seconds to read, and a full
IPv6 pass takes 141 seconds. Both leave the next publication inside the
15-minute lease.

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
bucket, as [section 2](#traffic-inside-a-connection) describes. When the bucket is empty, close the
connection. Dropping the datagrams instead would look like loss to the
sender.

Treat the close as a violation only if the stack counts datagrams after
decryption. A count taken before decryption includes forged datagrams, so
it does not show that the peer sent them. The identity may then reconnect at
once, and its bucket for accepted connections bounds how often.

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

Refuse no port other than 0. A dial can therefore target any port, including
those of well-known UDP services. A validator may run Beacon on any port, and
a list of refused ports would not stop the dials to the same address on other
ports.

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
for the time in the [limits chapter](beacon-limits.md#1-rate-limits).

**Waiting for the return dial.** If the peer has not dialed back within the
wait for a return dial, counted from the first publication, close the
outgoing connection and treat the dial as failed. Do not count the failure against a referrer.

**No limit by destination.** The limits above are keyed by the identity or
the referrer that caused a dial, and none is keyed by where the dial goes.
Colluding peers can therefore aim dials from every validator at one address.
The [limits chapter](beacon-limits.md#3-traffic-the-mesh-can-point-at-one-address) gives the most that address receives.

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

- The window starts at the size in the [limits chapter](beacon-limits.md#2-size-limits).
- Each dial that completes widens the window by one, up to `M`. A hint dial
  completes when its handshake has authenticated a roster key. It does not
  wait for the return dial.
- Each dial that fails halves the window, down to one, and keeps its place in
  the window for 60 seconds. A dial fails when it authenticates no roster
  key.

The referrer penalty in [section 3](#penalising-a-referrer) suppresses a referrer whose window stays
small.

**Limits across the validator.** Bound the hint dials in flight. Once the
failed hint dials of the past 60 seconds reach their limit, start no new hint
dial until the count drops below it. Redials and dials to published sockets do not count
toward either limit and are not paused, so validators still find each other
when hint dials stop.

The simulated times in [protocol section 6](gossip-replacement-design.md#6-cold-discovery) include the window. It delays the
verification of a newcomer's last peers by about 0.8 seconds.

### Handshakes

Any host that passes address validation can make a validator do a key
exchange and its side of the authentication without holding a roster key, as [protocol section 7](gossip-replacement-design.md#7-design-decisions)
describes. The steps below bound that work. Apply them in this order and drop the
packet without a reply at the first step that fails.

1. **Validate the source.** Require a valid Retry token or return token. Every
   later step relies on the source address being genuine.
2. **Classify the source.** A source is **known** if its address matches the
   Beacon socket in a live ContactInfo record or a last verified socket. A
   dial that presents a valid return token also counts as known, whatever its
   address. Every other source is **unknown**.
3. **Check for a block or a ban.** Drop the packet if the source is unknown
   and is blocked or banned. A known source is never blocked or banned.
4. **Limit each source.** Count IPv4 sources by address and IPv6 sources by
   /64, for limits, blocks, and bans alike.
5. **Limit the pools.** Unknown sources share a small pool. Known sources use
   the rest of the total and are never displaced by unknown ones.

**Priority for return tokens.** A valid return token shows that this
validator dialed the peer and asked it to dial back. Step 2 therefore admits
the dial through the known pool, ahead of every dial that a Retry validated
from an unknown address. The token is accepted once, so it makes one dial
known and not its address. The address becomes known when the peer's
publication arrives.

**Benchmark.** The values of these limits are [open](beacon-limits.md#1-rate-limits). They depend on how
many handshakes a validator can afford. Measure the following on validator
hardware, alongside the validator's normal load.

- The CPU time of a completed handshake on the accepting side.
- The CPU time of a handshake that the dialer abandons after the accepting
  side has sent its certificate.
- The memory held by one handshake in flight.
- The highest handshake rate that leaves the validator's other work
  unaffected.

**After the dialer's certificate arrives.** Look up its key in the stake roster
before verifying its proof of possession, and close the connection without verifying if
the key is absent.

**Blocking a source.** If a handshake from an unknown source ends without
authenticating a roster key, block that source. Lengthen the block on each
further failure, on the block schedule. This covers a handshake that times
out and a key that is not on the roster. When the block list is full, evict
the block that expires soonest.

**Banning a source.** If an unknown source presents a certificate and its
proof of possession fails, ban that source. Lengthen the ban on each repeat,
on the ban schedule. No honest implementation sends a proof that fails. The
Retry token proves that the source received a packet at the address, so a
host cannot get another host's address banned by spoofing it. When the ban
list is full, evict the ban that expires soonest.

**Known sources are only rate-limited.** Do not block or ban a known source,
and do not block or ban the source of a dial that presented a valid return
token. A block or a ban covers every host behind an address. A host that
shares an address with a validator, or sits on the path to it and replays
its return token, could otherwise shut that validator out. Such a host can
keep failing handshakes at the rate for a known source, and the per-source
bucket bounds that.

**State for each source.** Forget a source's block or ban entry when its
doubling resets. Drop a source's handshake bucket once it is full again,
because a full bucket carries no information. When the state for unknown
sources is full, evict the bucket closest to full.

**Newcomers.** A newcomer is unknown to every validator at first, and only its
first contacts depend on the unknown pool. A validator that learns the
newcomer's socket from a referral dials it and publishes with a return token. The
newcomer dials back with the token, which admits the dial as known, and its
publication makes its address known.

Two limits of this scheme remain.

- A newcomer's first contact with its seed carries no token and uses the
  seed's unknown pool. [Protocol section 7](gossip-replacement-design.md#7-design-decisions) describes the resulting attack.
- A validator whose outgoing address differs from its Beacon address stays
  unknown to a peer until that peer has dialed it.

## 2. QUIC implementation

This section applies when QUIC is the authenticated channel. Every
implementation must meet these requirements, whichever QUIC library it uses.

QUIC meets the required properties of [protocol section 1](gossip-replacement-design.md#transport-requirements). It does not meet
the one that section only recommends: the accepting side holds handshake
state for every validated dial before it knows the dialer's identity. The
limits on [handshakes](#handshakes) and on [pending connection attempts](#pending-connection-attempts) bound that
state.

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
| Keepalive | A PING frame from the dialer every 60 s on an idle connection |
| Idle timeout | 180 s |
| Early data, resumption, and migration | Disabled |
| Datagrams | Disabled |

To form `<cluster>`, concatenate the 32-byte genesis hash and the 32-byte
network domain in that order, then encode the result in lowercase
hexadecimal. A peer on another cluster offers a different identifier, and the
handshake fails before either side proves its key.
[Address validation](https://www.rfc-editor.org/rfc/rfc9000.html#section-8.1.2) · [Idle timeout](https://www.rfc-editor.org/rfc/rfc9000.html#section-10.1)

The keepalive interval is a third of the idle timeout, so one lost keepalive
does not close the connection. With 3,999 outgoing connections, a validator
sends 3,999 / 60 = 67 keepalives per second and receives as many. A shorter
interval would make keepalives the largest share of a validator's packets. A
dead path is then noticed within 3 minutes, and the peer's record stays for
the 15-minute lease either way.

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
messages exceed the limit for their total. The [limits chapter](beacon-limits.md#2-size-limits) gives both. In Quinn, `TransportConfig::crypto_buffer_size` sets the
total.



### Handshake size

| Item | Bytes |
| --- | ---: |
| ML-KEM-768 key share from the dialer | 1,184 |
| ML-KEM-768 ciphertext from the accepting side | 1,088 |
| Node public key, assumed | At most 1,200 |
| Proof of possession, assumed | At most 1,100 |

- **The dialer's first flight spans two Initial packets.** Its key share alone
  nearly fills one 1,200-byte packet. The [limits chapter](beacon-limits.md#1-rate-limits) sizes the limit on Initial
  packets for one dial from this.
- **The accepting side replies with several packets.** Its flight carries a
  ciphertext and a certificate, and a signature if the node key is a
  signature key. It sends them only to a
  validated source, which a Retry or a return token provides.
- **Benchmark with these algorithms.** The benchmark in [section 1](#handshakes) must
  measure the handshake with ML-KEM-768 and the chosen node key algorithm.

### Tokens

- **Retry tokens.** Bind each token to the client's IP address and port and to
  the original destination connection ID. Authenticate it with a key that only
  the validator holds, and reject a token older than the age limit in
  the [limits chapter](beacon-limits.md#1-rate-limits).
- **Token keys.** Rotate the key of each kind of token at the interval in
  the [limits chapter](beacon-limits.md#1-rate-limits), and accept tokens made with the current key or the previous one.
- **Used return tokens.** Remember a used return token until it expires. When
  that record is full, treat further return tokens as absent. That costs the
  dialer a Retry round trip and nothing else.
- **Return tokens.** The dialer carries a return token in the token field of
  its Initial packet. The stack must create a token for a given IP address,
  accept it once in an Initial from that address as address validation, and
  treat an invalid, expired, or reused token as absent. A dialer must be able
  to attach a token it was given to a dial.

### Work before validation

The limits in [section 1](#handshakes) start once a token has validated the source. Anyone
can send packets before that point, with any source address. The QUIC stack
must keep the work and the replies for those packets small.

- **No public-key work.** Do no key exchange and no signature for a source
  that has not presented a valid Retry token or return token. Hand the first packet to the
  application before any TLS processing, so that the application can answer
  with a Retry.
- **Check the token first.** Validate a token before deriving Initial
  keys. A packet with a forged token then costs no key derivation.
- **Admit return tokens first.** An Initial with a valid return token needs no
  Retry and does not draw on the budget for Initials without a token. A flood
  of token-less Initials therefore cannot keep it out.
- **Bound Initials without a token.** Such a packet costs a derivation of
  Initial keys and a Retry reply. Admit them through one budget for the whole
  validator, and drop the rest before deriving keys and without a reply. Keep
  no state for each source, because the source address is not yet proven and
  an attacker can forge any validator's address. The value of the budget is
  open and belongs to the benchmark in [section 1](#handshakes).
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
application accepts or rejects it. Set the three limits in the [limits chapter](beacon-limits.md#2-size-limits)
explicitly: the number of pending attempts, the bytes buffered for one
attempt, and the bytes buffered for all of them. Library defaults are sized
for general servers and are far too large for Beacon.

### Streams and flow control

The read budgets in [section 1](#enforcing-the-read-budgets) count message bytes. The transport must stop a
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
carry no message bytes, and each one costs a decryption. [Section 1](#enforcing-the-other-buckets-for-a-peer) limits the datagrams received on one connection with a token bucket.

- **Count datagrams, not frames.** The stack must report the number of
  datagrams received on each connection. A frame count is not enough, because
  a datagram that holds only padding carries no countable frame. The size of
  a datagram bounds the frames inside it.
- **Polling.** If the stack only reports the count, read it for every
  connection at least once per second, charge the difference to the bucket,
  and close the connection when the bucket is empty. Reading the count must
  not take a lock that other connections share. Polling detects a flood and
  does not prevent it, because the stack processes every datagram that
  arrives between two readings. A stack that charges the bucket as each
  datagram arrives removes that gap.
- **Count after decryption if possible.** A count taken before decryption
  includes forged datagrams. An attacker on the path, who sees the connection
  ID, can then inflate a peer's count and get its connection closed. Forged
  datagrams from elsewhere cannot, because the connection ID is random and
  migration is disabled. Until the stack counts after decryption, an empty
  bucket closes the connection without a violation, as [section 1](#enforcing-the-other-buckets-for-a-peer) states.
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
  publication changes its socket. Do not count the hint against its referrer,
  because a roster identity answered. Remember the socket as failed, so that
  it is not dialed again before its retry time.
- **One socket can answer with different keys.** A node that holds two roster
  keys can present one key to the peers it dials and another to everyone
  else. The peers that verified the first key list the socket in their
  referrals, and every other validator finds the second key there. The rule
  above keeps those referrers from being penalised.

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
| First publication | 15 s after the handshake completes | The accepting side closes a connection that has not delivered a valid publication. |

The handshake deadline in [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh) ends when the peer is authenticated. This
timer, the keepalive and idle timeout in [section 2](#protocol-settings), and the lease in [protocol section 1](gossip-replacement-design.md#1-building-and-maintaining-the-validator-mesh)
keep an authenticated peer from holding a connection that carries no
publications.

A dialer sends its first publication as soon as its handshake completes,
without waiting for a send tick. The deadline therefore only has to cover
lost packets and their retransmission.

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

A node can make an honest referrer's hints fail. It connects to one validator,
which then lists its socket, and it refuses every other dial. A penalty that
looks only at dialed hints would suppress that referrer, because in a settled
mesh this is the only one of its hints that anyone dials.

Judge a referrer over everything it sends. Keep two counts for each referrer
and halve both every hour.

- **Good hints.** A hint whose socket the validator has already verified, and
  a hint whose dial reaches a roster identity. That holds also when the
  identity is unexpected, already connected, or the validator itself, because
  the socket is a live Beacon endpoint.
- **Bad hints.** A hint whose dial authenticates no roster key. Do not count
  a socket that another referrer also listed in the past hour.

A hint that is dropped before dialing for any other reason counts as neither.
Penalise a referrer when its bad hints reach the threshold in the [limits chapter](beacon-limits.md#1-rate-limits)
and outnumber its good hints. An honest pass over the full mesh carries
thousands of good hints, so a few refusing nodes cannot get its sender
penalised. A referrer that sends mostly bogus sockets has no good hints to
set against them.

Halve the counts and never set them to zero. A pass counts its good hints
when it arrives and its bad hints only as their dials time out. If the counts
started again from zero in between, the late bad hints would stand alone and
a few refusing nodes could get an honest referrer penalised.

A penalised referrer's hints are dropped on the suppression schedule in
the [limits chapter](beacon-limits.md#1-rate-limits). When the period ends, start the referrer's dial
window at 1 and its count of bad hints at zero, and keep its good hints.

### Reconnecting after a violation

A violation is an error in what the peer itself sent on an authenticated
connection. No third party can cause one. These are the violations.

- A message that [protocol section 1](gossip-replacement-design.md#beacon-messages) says closes the connection: an unknown
  tag, an invalid count, a size over the limit, the wrong direction, or any
  message before the first publication.
- A ContactInfo or SnapshotHashes record that breaks the rules of its wire
  format.
- A stream that the peer resets or finishes, and any stream beyond the one
  it is allowed.
- A key update before the previous one is complete.
- An empty datagram bucket, if the stack counts datagrams after decryption.

The following close a connection without a violation, because the network or
another party can cause them: a missed deadline, an idle timeout, a channel
that ends in the middle of a message, and an empty bucket for accepted
connections.

A peer whose connection was closed for a violation can dial again at
once, and each attempt costs the accepting side a handshake. After closing a
connection for a violation, refuse that identity's incoming
connections on the refusal schedule in the [limits chapter](beacon-limits.md#1-rate-limits). The handshake must complete before the identity is known, so close
a refused connection as soon as the peer is authenticated. The per-source
handshake limit bounds the cost of those handshakes.

## 4. Open issues

The issues below still need a decision, a rule, a value, or a check. They
concern the limits and the implementation. The [protocol chapter](gossip-replacement-design.md#8-open-issues) lists the
open issues of the protocol itself.

### Rules that conflict

- **First publication deadline and read stall.** The accepting side closes a
  connection that delivers no valid publication within 15 seconds. It also
  stops reading while the direct message budget is empty. The budget's
  capacity covers every connection that the connection bucket admits, so
  reconnects alone no longer stall. A peer with large records that also
  changes its record several times between reconnects can still be stalled
  past the deadline and closed.
- **Unknown pool and cold join.** A newcomer holds no records, so every
  resident that dials it is an unknown source. About 2,000 hint dials reach a
  newcomer within a few seconds, and all of them pass its pool for unknown
  sources, which the limits keep small. The join times in [protocol section 6](gossip-replacement-design.md#6-cold-discovery)
  assume that no dial waits. No rule lets a newcomer widen the pool while it
  has few records.

### Rules not yet written


- **Hints that fail the socket checks.** They are dropped at no cost to the
  referrer and do not count toward its penalty, although no honest referrer
  sends them.
- **Known sources.** The handshake limits do not say whether a known source
  matches by IP address alone or by address and port. Matching the port too
  narrows what one roster identity makes known.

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
- **Blocks and bans on shared addresses.** A [block or a ban](#handshakes) covers every
  host behind an unknown address. A host that shares an address with a
  newcomer, or with a validator whose outgoing address differs from its
  Beacon address, can keep that address blocked or banned. A known source is
  exempt.
- **Refusing nodes slow a referrer's hints.** Each failed hint dial halves its
  referrer's window and holds a place in it for 60 seconds. Nodes that an
  honest referrer lists and that refuse other validators therefore slow all
  of that referrer's hints, without any penalty. It matters only while the
  receiver is joining or recovering, and the residents dial it themselves
  then.
- **Hint failure budget.** Colluding referrers can keep the budget of 64
  failed hint dials per minute used up and pause hint dialing. Redials and
  dials to published sockets continue.
- **Datagram counting in Quinn.** [Section 2](#traffic-inside-a-connection) describes the two gaps of counting
  by polling before decryption. An attacker on the path can get an honest
  peer's connection closed, which it could also do by dropping packets. The
  close is not a violation, so the peer is not refused. A peer can also flood
  a connection for one polling interval, and it pays for that only with a
  token from its bucket for accepted connections.
- **Token replay on the path.** A return token travels unencrypted in the
  first packet. An observer on the path can use it before the peer does, and
  the peer then starts without a token.

### Not yet verified

- **Executable checks.** The example covers publication pacing, lease
  renewal, referral batching, and the read budgets. It still sends a first
  publication on the send tick. It
  does not model dials, hints, redials, handshakes, return tokens, or any rule
  in [sections 2](#2-quic-implementation) and [3](#3-implementation-traps).
- **QUIC stack.** No implementation has been checked against the requirements
  in [section 2](#2-quic-implementation). Creating a token for a given address and attaching one to a
  dial are new requirements on the stack.
- **Handshake message size.** No TLS library has been checked for a limit of
  4,096 bytes on one handshake message.
