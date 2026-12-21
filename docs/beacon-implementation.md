# Implementing Beacon on QUIC

This chapter states how to implement the [protocol](gossip-replacement-design.md) and its
[limits](beacon-limits.md) on top of QUIC. The protocol chapter gives the rules of the
protocol, and the limits chapter gives the value of every limit.

A link to a "protocol section" leads to the [protocol chapter](gossip-replacement-design.md).
A link to a plain "section" stays in this chapter.

## 1. Enforcing the limits

### Enforcing the read budgets

**Charging.** Charge a direct message as a whole before reading it, and charge
a referral message byte by byte as it is read. Count the tag, and count
duplicate and invalid messages too. A return token counts as part of its
publication.

**An empty budget.** Stop reading from the peer until the budget can cover the
next message or byte. Do not close the connection. Both kinds of message
share one stream, so a stall of one kind holds back the other.

**Sending.** Keep no count of what a recipient has read. If the ContactInfo
changes while a peer's connection is not writable, send only the newest
record.

### Enforcing the other buckets for a peer

**Connections.** Charge each connection that an identity opens to its bucket
for accepted connections. When the bucket is empty, close the new connection
as soon as the peer is authenticated, and keep the identity's stored record.

**Changed records.** A record is changed when it differs from the stored one.
Charge each changed record to the identity's bucket for changed records. When
the bucket is empty, keep the stored record, renew its lease, and hold the
newest changed record. Apply it when the bucket refills.

**Datagrams.** Charge every QUIC datagram on a connection to its datagram
bucket, as [section 2](#traffic-inside-a-connection) describes. When the bucket is empty, close the
connection.

### Dials

One dial scheduler handles dials to published sockets, hint dials, and
redials, and applies every limit below.

**A peer's Beacon socket.** Form it from the source IP address of the peer's
incoming connection and the Beacon port in its record. The rules below call
this the peer's published socket. Dial every peer from the
IP address of the validator's own Beacon socket, so that all peers know the
validator by one socket. An IPv6 socket bound to the wildcard address can
send from a temporary address, so bind to the Beacon address. A validator
with an IPv4 and an IPv6 address uses one of them for Beacon.

**Socket checks.** Do not dial a socket that has port 0 or an address that is
unspecified, loopback, private, link-local, multicast, broadcast, or
IPv4-mapped IPv6. Refuse no port other than 0. A test cluster can relax the
address checks by configuration. Do not dial a published socket that is
already the verified socket of another identity.

**Cost of one dial.** Until the destination replies, send at most the
allowed number of Initial packets, each padded to 1,200 bytes. If the
destination replies with a Retry, send the Initial packets again with the
Retry token, up to the same number. After any other reply, continue the
handshake as usual. The handshake deadline covers the whole dial.

**Cost of a hint dial.** A hint dial is stricter until the destination
replies. Send its first two Initial packets once and never retransmit them.
If no packet has come back when the wait for a first reply ends, give up the
dial. Configure the QUIC stack so that it would not retransmit before then.
After a reply, the rules for any dial apply.

**One dial per identity.** Keep at most one dial in flight for each identity.
If the identity publishes another socket during the dial, remember only the
newest one and dial it after the current dial ends.

**Socket changes per identity.** Each identity has a bucket for new Beacon
sockets. Take a token from it for every dial to a new socket of the
identity, including the first dial to the identity. A dial that fails does
not get its token back. While the bucket is empty, keep only the newest
published socket and dial it when a token arrives.

**Redials.** A redial of an already verified socket spends no token. Back off
between redials on the redial schedule. Shorten each delay by a random share
of up to half. Reset the backoff only after a connection to the peer has
stayed up for the reset time.

**Waiting for the return dial.** If the peer has not dialed back within the
wait for a return dial, counted from the first publication, close the
outgoing connection and treat the dial as failed.

### Referral hints

**Filter before queueing.** Drop a hint whose socket is the validator's own, is
already verified, or has a dial in flight. When `M` is zero, drop every hint.

**One dial per hint.** Dial a hinted socket once. Keep no memory of a dial
that failed, and dial the socket again only when a later referral lists it.

**Queued candidates.** Bound the candidates queued for each referrer and in
total.

- Every referrer can always keep one candidate. That candidate does not
  count toward the total, and no other referrer's hints can remove it.
- When the total is reached, evict from the referrer that holds the most.
- If no referrer holds more than the referrer of the incoming hint, drop the
  incoming hint.

A socket that several referrers list waits in the queue of each of them.
Dial it on the turn of whichever referrer is chosen first, and then remove it
from the other queues. A referrer that lists a socket first must not be able
to hold it back from the others.

**Bucket for hint dials.** One bucket for the whole validator limits hint
dials.

- A hint dial takes a token when it starts. Start none while the bucket is
  empty.
- A dial returns its token when its handshake authenticates a roster
  identity that the validator has no verified connection to. It does not
  wait for the return dial.
- Every other dial keeps its token. That covers a dial that authenticates no
  roster key, one that an already connected identity answers, and one that
  the validator's own key answers.

The refill rate and the capacity depend on stake.

- Add up the stake of every roster identity that the validator has no
  verified connection to, and divide by the total roster stake. Call the
  result the missing share. A backup has no stake of its own and adds
  nothing.
- Refill at the full rate multiplied by the missing share.
- Never refill slower than the lowest rate.
- Set the capacity to the full capacity multiplied by the missing share,
  rounded up, and never below the lowest capacity. A dial in flight holds a
  token, so count it toward the capacity. When the capacity shrinks, discard
  the tokens above it.
- Work out the missing share again when a connection is verified or lost,
  and when the roster changes.

Redials and dials to published sockets take no token.

**Choice of referrer.** When a token is available, several referrers may
have a hint waiting. Dial the hint of the referrer that has the fewest hint
dials in flight. If several have equally few, pick the one that has waited
longest since its last dial.

**No penalties.** Keep no record of how a referrer's hints fared. A failed
hint dial costs the validator a token and its referrer nothing.

### Handshakes

Apply the steps below to each Initial packet in this order, and drop the
packet without a reply at the first step that fails.

1. **Validate the source.** Require a valid Retry token or return token.
2. **Classify the source.** A source is **known** in two cases. Its IP
   address is that of a peer's Beacon socket, either the current one or the
   last verified one. Or the dial carries a valid return token, which makes
   that one dial known whatever its address. The source port plays no part,
   because a peer may dial from any port. Every other source is
   **unknown**.
3. **Limit each source.** Count IPv4 sources by address and IPv6 sources by
   /64.
4. **Limit the pools.** Unknown sources share a small pool. Known sources use
   the rest of the total and are never displaced by unknown ones.

**After the dialer's certificate arrives.** Look up its key in the stake roster
before verifying its proof of possession, and close the connection without
verifying if the key is absent.

**No blocks or bans.** A source whose handshake fails is not blocked. Its
handshake bucket alone bounds it.

**State for each source.** Drop a source's handshake bucket once it is full
again. When the state for unknown sources is full, evict the bucket closest
to full.

**Benchmark.** The values of the handshake limits are [open](beacon-limits.md#1-rate-limits). Measure the
following on validator hardware, alongside the validator's normal load, with
ML-KEM-768 and the chosen node key algorithm.

- The CPU time of a completed handshake on the accepting side.
- The CPU time of a handshake that the dialer abandons after the accepting
  side has sent its certificate.
- The memory held by one handshake in flight.
- The highest handshake rate that leaves the validator's other work
  unaffected.

## 2. QUIC implementation

Every implementation must meet these requirements, whichever QUIC library it
uses.

### Protocol settings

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
hexadecimal.
[Address validation](https://www.rfc-editor.org/rfc/rfc9000.html#section-8.1.2) · [Idle timeout](https://www.rfc-editor.org/rfc/rfc9000.html#section-10.1)

Offer and accept only the key exchange, cipher suite, and node key algorithm
in the table.

The keepalive interval is a third of the idle timeout, so one lost keepalive
does not close the connection.

### Authentication

Each peer presents one certificate, with no chain, that carries its node key,
and proves possession of the private key during the handshake. With a
signature key the proof is a signature in `CertificateVerify`. With a KEM
key, such as ML-KEM, the peer proves possession by decapsulating a ciphertext
made for its key. [Handshake](https://www.rfc-editor.org/rfc/rfc9001.html#section-4.1)

Both sides verify the proof against the key in the certificate, then check
that the key is on the stake roster. A custom certificate verifier must not
skip either check. A dialer that expects a particular identity requires that
identity's key.

Beacon sets no size limit of its own on handshake messages. The limits of the
TLS handshake apply.

### Handshake size

| Item | Bytes |
| --- | ---: |
| ML-KEM-768 key share from the dialer | 1,184 |
| ML-KEM-768 ciphertext from the accepting side | 1,088 |
| Node public key, assumed | At most 1,200 |
| Proof of possession, assumed | At most 1,100 |

The dialer's first flight spans two Initial packets. The accepting side
replies with several packets and sends them only to a validated source.

### Tokens

- **Retry tokens.** Bind each token to the client's IP address and port and to
  the original destination connection ID. Authenticate it with a key that only
  the validator holds, and reject a token older than its age limit.
- **Return tokens.** The dialer carries a return token in the token field of
  its Initial packet. The stack must let the application create a token for a
  given IP address, attach a token it was given to a dial, and accept a token
  as address validation under the rules of [protocol section 1](gossip-replacement-design.md#return-tokens). A
  retransmitted Initial of the same attempt carries the same token and the
  same destination connection ID, and it is not a reuse.
- **Used return tokens.** Remember a used return token until it expires. When
  that record is full, treat further return tokens as absent.
- **Token keys.** Rotate the key of each kind of token on the schedule in
  the [limits chapter](beacon-limits.md#1-rate-limits).

### Work before validation

The limits in [section 1](#handshakes) start once a token has validated the source. Before
that point, the QUIC stack must do the following.

- **No public-key work.** Do no key exchange and no signature for a source
  that has not presented a valid Retry token or return token. Hand the first
  packet to the application before any TLS processing, so that the
  application can answer with a Retry.
- **Check the token first.** Validate a token before deriving Initial keys.
- **Admit return tokens first.** An Initial with a valid return token needs no
  Retry and does not draw on the budget for Initials without a token.
- **Bound Initials without a token.** Admit them through one budget for the
  whole validator, and drop the rest before deriving keys and without a
  reply. Keep no state for each source.
- **Drop when saturated.** Once the number of pending connection attempts
  reaches its limit, drop new Initials without deriving keys and without a
  reply.

### Replies to unvalidated sources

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
attempt, and the bytes buffered for all of them. Do not rely on library
defaults.

### Streams and flow control

- **Streams.** The accepting side allows the dialer one unidirectional stream
  and never grants another. It allows no bidirectional streams. The dialer
  allows the accepting side no streams. Close the connection if the stream is
  reset or finished.
- **Flow control.** Set the stream and connection receive windows to the
  size of one message. Enforce a read budget by leaving data unread, so
  the window stays closed. Do not read into a queue and throttle afterwards.
- **Unsent bytes.** The stack must report whether a stream holds bytes that
  it has not yet sent. A connection with unsent bytes is not writable.
- **Connection IDs.** Allow the peer the smallest number of connection IDs
  that QUIC permits.

### Traffic inside a connection

- **Count datagrams, not frames.** The stack must report the number of
  datagrams received on each connection. A datagram that holds only padding
  carries no countable frame.
- **Polling.** If the stack only reports the count, read it for every
  connection at least once per second, charge the difference to the bucket,
  and close the connection when the bucket is empty. Reading the count must
  not take a lock that other connections share. A stack that charges the
  bucket as each datagram arrives is better, because polling detects a flood
  only after the stack has processed it.
- **Key updates.** The stack must reject a key update from a peer that
  arrives before the previous one is complete, as QUIC requires.

Quinn meets these requirements by polling. `Connection::stats()` returns the
datagram count in `udp_rx.datagrams` and takes only that connection's lock.
Quinn increments the count before decryption, has no limit of its own on
datagrams, and reports no count of key updates. It closes a connection with
`KEY_UPDATE_ERROR` when a peer updates its keys again before Quinn has sent
a packet under the new keys. Charging the bucket inside the stack needs a
patch.

## 3. Implementation traps

### Authenticating the peer

- **Pin the key when the identity is known.** A dial to a published socket,
  and a redial of a verified socket, must fail unless the peer presents the
  expected node key. Only a hint dial and a dial to a seed accept any roster
  key.
- **A hint dial can reach the validator itself.** If a dial is answered with
  the validator's own key, close it.
- **A hint dial can reach an identity that is already connected.** Close the
  new connection and keep the existing connection and record. The dial keeps
  its token, and the socket is not remembered.

### Decoding messages

- **Decode incrementally.** Messages carry no length prefix. Keep the
  decoder's position between reads, and do not start over from the first byte
  when more data arrives.
- **Check a count before allocating for it.** Before reserving memory for a
  referral count, check that the entries fit in what remains of the message
  limit. The IPv6 count follows the IPv4 entries, so check it when it
  arrives.
- **Referral sockets.** Close the connection if a referral message lists no
  sockets. Ignore a socket that appears twice in one referral message.

### Connection deadlines

| Timer | Value | Action |
| --- | --- | --- |
| First publication | 15 s after the handshake completes | The accepting side closes a connection that has not delivered a valid publication. |

### Referral passes

- **A stalled recipient.** Do not wait for a recipient beyond the ticks that
  [protocol section 4](gossip-replacement-design.md#4-referral) allows. Its unsent message keeps it out of the choice of
  recipient until the message drains.
- **No referral on connect.** Only the tick starts a pass. A new connection
  must not trigger one.

### Reconnecting after an error

Close a connection when the peer breaks a rule of the protocol, and refuse
nothing afterwards. The peer may dial again at once. Its bucket for accepted
connections bounds how often, and a connection beyond the bucket is closed as
soon as the peer is authenticated.

## 4. Open issues

The issues below concern the implementation. The [limits chapter](beacon-limits.md#4-trade-offs-and-known-issues) lists the
trade-offs of the limits, and the [protocol chapter](gossip-replacement-design.md#8-open-issues) lists the open issues
of the protocol.

### Rules that conflict

- **First publication deadline and read stall.** The accepting side closes a
  connection that delivers no valid publication within 15 seconds. It also
  stops reading while the direct message budget is empty. A peer with large
  records that changes its record several times between reconnects can be
  stalled past the deadline and closed.

### Rules not yet written

- **Node key algorithm.** The algorithm of the node key, its code point in
  TLS, and its certificate encoding are not chosen. The sizes in [section 2](#handshake-size)
  assume a key of at most 1,200 bytes and a proof of at most 1,100 bytes.

### Residual risks

- **Seeds.** A newcomer's first contact with its seed carries no token and
  uses the seed's unknown pool.
- **Datagram counting in Quinn.** A peer can flood a connection for one
  polling interval, and it pays for that only with a token from its bucket
  for accepted connections.

### Not yet verified

- **Executable checks.** The example covers publication pacing, lease
  renewal, referral batching, and the read budgets. It still sends a first
  publication on the send tick, and its records carry a full Beacon socket. It does not model dials, hints, redials,
  handshakes, return tokens, or any rule in [sections 2](#2-quic-implementation) and [3](#3-implementation-traps).
- **QUIC stack.** No implementation has been checked against the requirements
  in [section 2](#2-quic-implementation). Creating a token for a given address and attaching one to a
  dial are new requirements on the stack. Quinn lets a dial set its initial
  round-trip estimate, which moves the first retransmission, but the limits
  on Initial packets have not been tested against it.
- **Packet loss.** The simulator has none. The effect of one flight for a
  hint dial on a join under loss is not measured.
