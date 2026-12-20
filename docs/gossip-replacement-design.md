# Beacon, a replacement for gossip

We propose **Beacon**, a protocol in which nodes push updates on their own
timers. This limits how much work a malicious peer can trigger and allows
deriving simple rate limits for all peers. Each node sends its own ContactInfo
record directly to every other node on the network. The mutually authenticated
channel identifies the sender, so the record needs no separate signature.

Beacon uses three message types.

1. A **publication** carries the dialer's ContactInfo record over a mutually authenticated channel. It can also carry a **return token**, which proves the receiver's address when it dials the sender back.
2. A **referral** message carries Beacon socket addresses a peer can dial to discover other validators.
3. A **snapshot update** carries the dialer's latest SnapshotHashes record over the same channel.

Publications and snapshot updates are **direct messages**. A node sends them
only about itself, and receivers never forward them.

Each validator keeps a live ContactInfo record for every known staked identity.
If that identity has a backup, the validator keeps a separate record for it.

## Summary

This summary describes which messages the protocol sends and why. It leaves
out every limit, timer value, and buffer. The later sections give the
protocol details. The [limits chapter](beacon-limits.md) gives the limits, and the
[implementation chapter](beacon-implementation.md) gives the requirements on
the transport.

1. **Joining.** A newcomer dials the Beacon socket of one or more participants, 
   its seeds. The peers authenticate each other as roster identities.
2. **Publication.** The dialer sends its ContactInfo as the first message. The
   record tells the peer where the dialer's services are, including its
   Beacon socket. The publication also carries a return token.
3. **Dial back.** The peer dials the dialer's Beacon socket and presents the
   token, which proves its address at once. It then
   sends its own ContactInfo. Each pair of validators ends up with two
   connections, one for each direction.
4. **Referral.** Each validator regularly sends one peer the Beacon sockets of
   all the peers it has verified. The receiver dials the sockets it does not
   know, and each dial repeats steps 2 and 3. A seed does not hand a newcomer
   a list. It spreads the newcomer's socket through referrals, and the mesh
   dials the newcomer.
5. **Renewal.** Each validator resends its ContactInfo to every peer at a
   fixed interval, and at once when the record changes. A record that is not
   renewed expires, so a validator that stops drops out of its peers' lists.
6. **Snapshot update.** A validator that produces snapshots sends its
   SnapshotHashes to every peer on every second change of the record. A bootstrapping
   validator uses these records to choose a snapshot.
7. **Redial.** A validator keeps dialing the last verified socket of every
   roster identity it has lost. One successful redial reconnects the two
   sides of a partition, and referrals restore the rest.

## 1. Building and maintaining the validator mesh

Only staked nodes and their backups participate in Beacon. To join the
network, a validator needs the address of just one participant.

When the stake roster changes, the validator drops connections to nodes and
backups that are no longer eligible.

### Stake roster

The roster is the set of node identities that Solana admits to consensus
under SIMD-0357. It holds at most 2,000 staked identities for an epoch. Beacon
takes the roster from the validator's existing stake tracking.

**Node keys.** Beacon expects every vote account to hold a post-quantum
public key. That key is the identity's node key in this document. Two peers
set up their authenticated channel by each proving possession of the private
key that matches its node key. A vote account without such a key cannot take
part. The protocol does not depend on the key's algorithm.

**Roster size.** Near an epoch boundary the roster holds the identities of
two epochs, so Beacon admits at most 8,000 identities. If stake tracking ever
yields more, keep the current epoch's identities first. The figures in this
document use the usual 4,000.

**Old checkpoints.** A validator that starts from an old checkpoint holds an
old roster until it catches up. Until then it accepts identities that have
since left the admitted set and rejects identities that have joined.

**Backups.** Each staked identity can have one backup, and the backup has its
own node key. The roster therefore holds up to 2,000 staked identities and
their 2,000 backups.

Solana does not record backup keys today. In the future the vote account will
record the backup's node key next to the primary's, and that record binds the
backup to its staked identity. A backup then joins and leaves the roster with
its primary. This document leaves the details of that record open.

### Connections

A dials B and opens a channel. Each peer authenticates the
other's node key and verifies that both belong to the same cluster. A sends its own
ContactInfo in the first message, together with a return token. After receiving it,
B dials A back with the token, opens a second authenticated channel, and sends its own
ContactInfo. Both connections stay open. In a full mesh of 4,000 nodes (2,000
staked nodes and 2,000 backups), each validator maintains 7,998 connections.

![Validator A opens an authenticated channel to B and sends its ContactInfo with a return token. B then dials A with that token and sends its own ContactInfo.](images/beacon-join.svg)

### Return tokens

An attacker can forge any validator's source address, so a validator under a
packet flood cannot tell which first packets come from its peers. A return
token is proof, issued in advance, that the dialer can receive packets at its
address. What the proof buys depends on the transport.

- **Priority.** An endpoint that limits the dials it admits can admit a dial
  with a valid token ahead of the others. Under a flood, its peers still get
  through.
- **A saved round trip.** A transport that checks the address of every new
  dialer with an extra exchange, as QUIC does with a Retry, can skip the
    exchange for a dial with a valid token.

Three rules govern a token.

- **Issuing.** A publication has an optional return token. Include one in
  every publication to a peer that has no incoming connection to this
  validator. The first publication to a new peer therefore carries one. The
  token names the IP address that the validator connected to and an expiry
  time, and the validator authenticates it with a key that only it holds.
- **Reissuing.** When the incoming connection from a peer is lost, send that
  peer a publication with a token at once, at most once every 60 seconds.
  Every renewal then carries a token until the peer connects again.
- **Accepting.** Accept a token once, from the address it names, before it
  expires. Treat any other token as absent, and handle the packet as one
  without a token. A token validates an address only. The handshake still
  authenticates the node key.

A validator under a flood can restore every connection from its own side.
Each outgoing dial delivers a token with its first publication, and the peer
dials back with it. Only a first contact with a seed, a hint dial, and a
redial by a peer without a valid token start without one.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct ReturnToken {
    #[wincode(with = "containers::Vec<_, UseIntLen<u8>>")]
    token: Vec<u8>,
}
```

A token is 1–128 bytes, and its contents are opaque to the receiver.

### Transport requirements

Beacon needs the following from the channel between two peers.

- Mutual authentication of both node keys.
- A check that both peers belong to the same cluster.
- A check of the return path before the accepting side does expensive work.
- A place in the dialer's first packet for a return token.

Any transport with these properties can carry Beacon. [Implementation section 2](beacon-implementation.md#2-quic-implementation) specifies the
use of QUIC.

**No state before the dialer is identified.** The transport should also let
the accepting side keep no state for a dial until it has established the
dialer's identity. Only roster identities could then make a validator hold
state, and the roster bounds them. A handshake in which the dialer proves its
key in its first message has this property.

QUIC does not have it. A Retry validates the address without state, but TLS
1.3 has the accepting side answer first, and the dialer's certificate and
proof arrive only in its second flight. The accepting side must hold the
connection and its handshake state for that round trip, for any host with a
valid token. A return token does not change this. It shows that the dialer
was given the token, and it proves no key. The [handshake limits](beacon-implementation.md#handshakes) bound this state and cannot remove it.

### Connection lifecycle

On an incoming connection, the validator verifies the return path before
performing expensive cryptographic operations or allocating buffers. A dial
that presents a valid return token has already passed this check.

Each validator uses its local monotonic clock.

| Timer | When it fires | Action |
| --- | --- | --- |
| Beacon send tick | Every 250 ms | Queue due direct messages for up to 250 peers and at most one referral message. A first publication does not wait for the tick. |
| Handshake deadline | 5 s after admission starts | Release resources held by an incomplete handshake. |
| ContactInfo renewal | Every 5 min for each outgoing peer | Resend the owner's current ContactInfo, even if it has not changed. |
| ContactInfo lease | 15 min after the last valid publication from the owner | Remove the entry from lookup and referrals, close the owner's incoming connection, and keep its last verified socket for slow redials. Only a valid publication from the owner resets the timer. A later referral hint for the socket can also trigger a new dial. |

If a verified path goes down, stop advertising its socket and keep the peer's
live ContactInfo for redialing. If a peer publishes a new Beacon socket, keep the
working connection while verifying the new socket against the owner's identity.
Advertise the new socket once verification succeeds.

### Redialing lost peers

A partition that outlasts the lease removes every record of the far side.
A referral lists only sockets with a working connection, so no hint would ever
lead back across the split. Each validator therefore keeps dialing the peers
it has lost.

- **Last verified socket.** Remember the last verified Beacon socket of every
  identity on the stake roster, also after its lease expires. Store these
  sockets on disk and load them at startup. Forget a socket when its identity
  leaves the roster.
- **Slow redials.** Keep redialing the last verified socket of every roster
  identity that has no working connection. The [limits chapter](beacon-limits.md#1-rate-limits) sets the schedule, which
  slows to one dial every 30 to 60 minutes for each identity. Require the expected node key,
  as for any redial.
- **Seeds.** Treat each configured seed address as a last verified socket that
  never expires, and accept any roster key there.

One successful redial by any validator across a partition heals the partition. The two peers exchange
publications, each side then lists the other's socket in its referrals, and both
sides rediscover each other as in a cold join.

Report the share of roster stake that has a live ContactInfo record. A sudden
drop tells the operator that the validator is partitioned or eclipsed.

### Beacon messages

The dialer writes wincode-encoded `BeaconMessage` values to the
authenticated channel. The tag identifies the payload type, whose schema tells
the receiver where the next message begins.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
#[wincode(tag_encoding = "u8")]
enum BeaconMessage {
    #[wincode(tag = 1)]
    Publication(Publication),
    #[wincode(tag = 2)]
    Referral(Referral),
    #[wincode(tag = 3)]
    SnapshotHashes(SnapshotHashes),
}

#[derive(SchemaWrite, SchemaRead)]
struct Publication {
    contact_info: ContactInfo,
    return_token: Option<ReturnToken>,
}
```

Decode one value at a time with a **16 KiB limit per message**, including the
tag. Close the connection if a message has an unknown tag or an invalid count,
arrives in the wrong direction, or exceeds the size limit. Close it too if any
other message arrives before the dialer's first publication. Also close the
connection if the channel ends mid-message. [wincode reader API](https://docs.rs/wincode/0.6.3/wincode/config/fn.deserialize_from.html)

Limit reads from each authenticated peer with the two read budgets of the [limits chapter](beacon-limits.md#1-rate-limits),
one for direct messages and one for referral messages. The tag assigns every
byte to one of them.

A connection is **writable** when it has credits to send the whole message.
Queue a message for a peer only while its connection is writable. Until then,
hold the newest record of each kind for that peer and drop the older ones. At
most one message then waits unsent for any peer.

## 2. Broadcasting ContactInfo records

### Sending ContactInfo records

A validator sends its ContactInfo as soon as the handshake of a connection
it opened completes. This first publication does not wait for the send tick
and does not count toward the tick's budget. A validator sends one for each
connection it opens, so its own dials bound them.

The validator then refreshes the record every **five minutes**. Three
renewals fit in the 15-minute lease, so a record survives a renewal that
arrives late. A validator can send up to 250 other direct messages per 250 ms
Beacon tick, and due publications go first. With
all connections writable, a refresh reaches all 3,999 peers in **16 ticks
(4 seconds)**.

![A refreshes its ContactInfo with B and C. B later pushes A's Beacon socket to D so D can connect to A.](images/beacon-propagation.svg)

### Receiving ContactInfo records

**Storing the record.** Records are ordered in the order received. Each valid
record on the owner's current incoming connection replaces the stored one and
resets the lease. When the owner dials again, close its old incoming connection
and keep the stored record until the first record arrives on the new connection.

**Dialing the publisher.** Compare the record's Beacon socket with the socket
the validator has verified, or is verifying, for that owner.

- **Same socket.** Do nothing.
- **No socket yet.** Request a dial to the advertised socket and present the
  owner's return token, if the validator holds one.
- **Different socket.** Request a dial to the new socket and keep the old
  connection. Close the old connection once the new socket verifies. If the
  dial fails, keep the old connection. Referrals stop advertising the old socket
  at once, because the owner's record no longer lists it.

Every dial request passes the [dial limits](beacon-implementation.md#dials). A record that differs
from the stored one also passes the bucket for changed records in the
[limits chapter](beacon-limits.md#1-rate-limits).

![A valid publication replaces the owner's stored record and resets its lease. The receiver then compares the Beacon socket with the verified one. It does nothing if they match, dials if it has no socket yet, and otherwise dials the new socket while keeping the old connection until the new socket verifies.](images/beacon-receive.svg)

### Service sockets used by other modules

Beacon owns the cluster topology. It holds every ContactInfo record and knows
which sockets have been checked. Other modules, such as TPU, TPU forwards,
and the vote network, keep no copy of their own. They ask Beacon for a peer's
service socket each time they need it.

Beacon hands out an owner's service sockets only while it holds a verified
Beacon socket for that owner. A record whose Beacon socket has never verified
gives other modules nothing.

Beacon dials and verifies only the Beacon socket. A record can therefore name
a service socket that its owner does not control. A module that connects to
a service socket authenticates the peer during its own handshake, so it can tell.
Every module authenticates the same node key that Beacon does, and the key must
be the one of the record's owner. Every such module reports the result to Beacon.

- **Match.** The peer presented the node key of the identity that published
  the record. Beacon marks that service socket as verified.
- **Mismatch.** The peer presented another key. The module closes the
  connection, sends no application data, and reports the owner's identity,
  the service, the socket, and the key it saw.

A module reports only a completed handshake. A dial that times out says
nothing about who controls the address, and Beacon ignores it.

Beacon decides what follows a mismatch. At a minimum it does this.

- **Withhold the socket.** Stop handing out the mismatched service socket to
  any module. The owner's other services and its Beacon connection are not
  affected.
- **Retry later.** Hand the socket out again after 5 minutes, so that a
  module can check it again. Double the period on each further mismatch, up
  to 1 hour.
- **Clear on change.** Clear the mark when the owner publishes a different
  socket for that service, or when its record expires.

A mismatch has honest causes. An operator can move an identity between
machines, and for a moment the old record names a socket where the other
identity answers. [Section 8](#rules-not-yet-written) leaves open whether Beacon does more, such as
penalising the owner.

A service without a handshake cannot be checked this way. Turbine and repair
send UDP datagrams to the advertised socket, and nothing shows who receives
them. Their sockets stay unverified.

### Wire format

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct ContactInfo {
    #[wincode(with = "containers::Vec<_, UseIntLen<u8>>")]
    services: Vec<Service>,
}
```

List 1–32 services in strictly increasing ID order, starting with Beacon
(ID 0). Other service IDs remain unspecified. Close the connection on a
record that breaks any of these rules: a count outside 1–32, a first service
other than Beacon, or IDs that repeat or are out of order.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct Service {
    id: u8,
    socket: ServiceSocket,
}

#[derive(SchemaWrite, SchemaRead)]
#[wincode(tag_encoding = "u8")]
enum ServiceSocket {
    #[wincode(tag = 4)]
    V4(SocketAddrV4),
    #[wincode(tag = 6)]
    V6(SocketAddrV6),
}
```

## 3. Broadcasting SnapshotHashes records

A validator that produces snapshots announces the latest full snapshot and the
latest incremental snapshot built on it. Agave sends these records. A client
that produces no snapshots sends none, and every client must accept them.

Receivers use the record the way Agave uses the gossip record today.

### Sending SnapshotHashes records

A validator sends its current record after its ContactInfo when it opens a
connection to a peer, and again to every peer on every second change of the
record.

The record changes every 200 blocks. A slot takes 200 ms on mainnet, so the
record changes about every 200 × 200 ms = 40 seconds, and a validator sends
an update about every 80 seconds. Only a bootstrapping validator reads these
records, and a snapshot that is 80 seconds older serves it as well.

Snapshot updates share the budget of 250 direct messages per tick with
publications. Due publications go first, so a snapshot fan-out cannot delay a
lease renewal. If a later update is due before a peer's update is queued,
send that peer only the newest record. With all connections writable, a new
record reaches all 3,999 peers in about 4 seconds.

### Receiving SnapshotHashes records

Keep one record for each identity. As for ContactInfo, the latest record on
the owner's current connection replaces the previous one. It does so even when
its slots are lower, because a validator can restart from an older snapshot. A snapshot update does not renew the ContactInfo lease. Drop the
record when the owner's ContactInfo lease expires or the owner leaves the
stake roster.

Close the connection if the incremental slot is not greater than the full
slot.

### Wire format

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct SnapshotHashes {
    full: SnapshotHash,
    incremental: Option<SnapshotHash>,
}

#[derive(SchemaWrite, SchemaRead)]
struct SnapshotHash {
    slot: u64,
    hash: [u8; 32],
}
```

The gossip record carries a list of incremental snapshots. Agave announces at
most one, so Beacon carries at most one.

## 4. Referral

### Referral messages

A referral message carries the Beacon sockets of the sender's verified peers.
The receiver dials the sockets it does not know yet, and so discovers nodes it
has no connection to. A message groups the sockets by IP version, and each
entry contains an IP address and a port.

Each socket in a referral message is a **hint**. It is unverified until the
receiver has dialed it. The peer that sent the hint is its **referrer**, and a
dial to a hinted socket is a **hint dial**.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct Referral {
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv4: Vec<SocketAddrV4>,
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv6: Vec<SocketAddrV6>,
}
```

A 16 KiB referral message holds up to 2,729 IPv4 sockets. With 4,000 eligible
IPv4 sockets, a full pass takes at most two messages.

### Beacon tick

A referral pass sends the validator's whole Beacon peer list to one recipient,
one message per tick. On each **250 ms** tick, queue at most **one referral
message**. What the tick does depends on whether a pass is in progress.

**No pass in progress.** Choose a recipient uniformly at random among the
authenticated, writable outgoing connections. [Section 1](#beacon-messages) defines writable.

- If a connection qualifies, queue the first message of the pass to it.
- If none qualifies, queue nothing and try again on the next tick.

A sender may leave its most recent recipients out of the choice, so that no
peer gets two passes close together. The number it leaves out is its own
choice and must be smaller than the number of connections that qualify. The
protocol does not require this, and a uniform choice among all of them is
enough. The simulation in [section 6](#6-cold-discovery) chooses uniformly.

**Pass in progress.** Check that the recipient's connection is writable.

- If it is, queue the next message of the pass. The pass ends with its last
  message.
- If it is not, abandon the pass and queue nothing. The next tick starts a
  new pass with a new choice of recipient.

**Contents of a pass.** Walk the Beacon peer list in node-key order. Include
the sender's own Beacon socket and at most one socket for each other
participating node, including each backup under its own key. A peer's socket
is eligible only while both a working, authenticated outgoing connection and
the owner's live ContactInfo record identify that socket.

### From hint to verified peer

The steps below follow one hint. B is the referrer, A is the receiver, and C
is the validator at the hinted socket.

1. **B sends A a hint.** B's referral message lists C's Beacon socket. A records
   B as the referrer.
2. **A dials the socket.** C checks A's return path, and the two
   authenticate each other as roster identities of the cluster. A sends its
   own ContactInfo first, with a return token.
3. **C connects back.** After validating A's publication, C dials A's
   advertised Beacon socket with the token and sends its own ContactInfo.

A can forward the socket once the return connection authenticates the same node
key and the live ContactInfo lists the Beacon socket A dialed.

Hint dials pass the [dial limits](beacon-implementation.md#dials) and the [hint limits](beacon-implementation.md#referral-hints). If a
referrer repeatedly sends unusable hints, the validator suppresses that
referrer's hints as [implementation section 3](beacon-implementation.md#penalising-a-referrer) describes. The penalty applies only to the
processing of hints from that referrer.

<details>
<summary>Example of forwarding a peer's socket after verification</summary>

```rust
{{#rustdoc_include checks/cache-pass.rs:example}}
```

</details>

## 5. Traffic per validator

### Encoded message sizes

Each size includes the one-byte tag.

| Message | Address family | Maximum contents | Payload bytes | Complete message bytes |
| --- | --- | ---: | ---: | ---: |
| Publication, no return token | IPv4 only | 32 services | 258 | 259 |
| Publication, no return token | IPv6 only | 32 services | 642 | 643 |
| Publication, 128-byte return token | IPv6 only | 32 services | 771 | 772 |
| Referral | IPv4 only | 2,729 sockets | 16,378 | 16,379 |
| Referral | IPv6 only | 909 sockets | 16,366 | 16,367 |
| Snapshot update (SnapshotHashes) | n/a | Full snapshot only | 41 | 42 |
| Snapshot update (SnapshotHashes) | n/a | Full and incremental snapshot | 81 | 82 |

For `v4` IPv4 entries and `v6` IPv6 entries, a complete publication takes
`3 + 8 × v4 + 20 × v6` bytes without a return token. A token of `n` bytes
adds `1 + n`. A complete referral message takes
`5 + 6 × v4 + 18 × v6` bytes.

### Traffic model

In the 4,000-node mesh, validators advertise four IPv4 services on average.
Each node sends its ContactInfo to its 3,999 peers every 300 seconds. A referral
pass sends all 4,000 Beacon sockets in two messages on consecutive 250 ms
ticks, so each node sends two complete passes per second. Each node also
sends a SnapshotHashes record to its 3,999 peers every 80 seconds, as
[section 3](#sending-snapshothashes-records) derives.

### Sent traffic

**Average per second.** A validator sends direct messages to all 3,999 peers
and referral passes to one recipient at a time.

| Message | Bytes per message | Messages sent per second | Bytes sent per second |
| --- | ---: | ---: | ---: |
| ContactInfo renewal, four IPv4 services, no token | 3 + 4 × 8 = 35 | 3,999 / 300 | 466.55 |
| First referral message, 2,729 IPv4 sockets | 5 + 2,729 × 6 = 16,379 | 2 | 32,758 |
| Second referral message, 1,271 IPv4 sockets | 5 + 1,271 × 6 = 7,631 | 2 | 15,262 |
| Snapshot update, full and incremental snapshot | 1 + 40 + 1 + 40 = 82 | 3,999 / 80 | 4,098.98 |
| **Total** | | | **52,585.53** |

**Maximum per tick.** On the busiest tick, the sender transmits 250 direct messages and one
maximum-size referral message. The largest direct message is a publication with
32 IPv6 services and a 128-byte return token. A snapshot update takes at most 82 bytes. First publications are sent outside
the tick and are not included.

| Message | Bytes per message | Messages per tick | Bytes sent per tick |
| --- | ---: | ---: | ---: |
| ContactInfo publication, 32 IPv6 services and a token | 3 + 32 × 20 + 1 + 128 = 772 | 250 | 193,000 |
| Referral, 909 IPv6 sockets and 2 IPv4 sockets | 5 + 909 × 18 + 2 × 6 = 16,379 | 1 | 16,379 |
| **Total** | | | **209,379** |

### Received traffic

Every validator sends the same traffic, so a validator receives what it
sends, 52,586 bytes per second on average. One peer contributes
52,586 / 3,999 = 13.15 bytes per second.

The direct messages arrive at a steady 4,566 bytes per second. The referral
passes arrive at random. Each peer sends two passes per second and picks this
validator for one pass in 3,999, independently of the other peers. The number
of passes that start at one validator in one second therefore follows a
Poisson distribution with mean 2, and each pass is 24,010 bytes. A validator
receives more than twice the average in about one second out of 20, and more
than three times the average in about one second out of 200.

Each pass comes from a different peer and is charged to that peer's own read
budget, so concurrent passes do not compete for a budget.

## 6. Cold discovery

The mesh has 4,000 IPv4 Beacon sockets across 2,000 staked nodes and 2,000
online backups, including the newcomer. The other nodes already know one another.
Times are measured from the first seed dial, assuming a 100 ms round-trip time
and zero local processing delay.

The simulation assumes that every connection is set up with a QUIC handshake
that yields a mutually authenticated channel. The handshake includes the key
exchange, and each side proves its node key. The accepting side proves its
key in its handshake flight. The dialer proves its key in the flight that
follows, and its publication travels with that flight. The accepting side
reads the publication only after it has verified the dialer's proof.

| Dial | Exchange | Round trips |
| --- | --- | ---: |
| First dial, no token | Initial and Retry | 1 |
| | Initial with the Retry token and key share, answered by the accepting side's key share, certificate, and proof | 1 |
| | The dialer's certificate and proof, with its publication and a return token | 0.5 |
| Return dial, with the return token | Initial with the return token and key share, answered by the accepting side's key share, certificate, and proof | 1 |
| | The dialer's certificate and proof, with its publication | 0.5 |

A first dial is therefore mutually authenticated and has delivered its
publication after 2.5 round trips, and the return dial after 1.5. A pair of
validators has verified each other after 4 round trips, 400 ms. Both addresses are validated before the large
handshake flights are sent, so the post-quantum handshake needs no further
round trip. The time to compute the key exchange and the proofs is not
included.

### How a join proceeds

A seed sends the newcomer no list when it connects. Referrals spread the
newcomer's socket instead, and the newcomer learns most of the mesh by being
dialed.

1. **The seed verifies the newcomer.** The two exchange publications.
   The seed's referral passes then list the newcomer's socket.
2. **Residents dial the newcomer.** Each pass goes to one random peer. A
   recipient that does not know the newcomer dials it as a hint dial and
   publishes its own record. The newcomer dials back and has learned that
   resident.
3. **The spread is exponential.** Each resident that has verified the
   newcomer lists it in its own passes. The number of residents that know the
   newcomer roughly triples every second.
4. **One pass fills in the rest.** A resident picks the newcomer as a referral
   recipient with a chance of 1 in 3,999 per pass. The seed alone would take
   about 2,000 seconds. Once about half the mesh knows the newcomer, some
   resident picks it within a second. That one pass lists every socket, and
   the newcomer dials those it still lacks.

The newcomer therefore sees a growing stream of incoming dials for about 7
seconds and then learns the remaining sockets at once. It dials them through
the [hint dial window](beacon-implementation.md#referral-hints) of the referrer that sent the pass. The window starts
at 16 dials and doubles with each round, so verifying the last peers takes
about a second longer than learning their sockets.

### Simulated time to a complete Beacon peer list

| Seeds contacted at startup | Time to discover all sockets (median) | Time to verify all ContactInfo records (median) | Time to verify all records (95th percentile) |
| ---: | ---: | ---: | ---: |
| 1 | 7.49 s | 8.70 s | 10.00 s |
| 2 | 6.88 s | 8.08 s | 9.35 s |
| 3 | 6.56 s | 7.75 s | 9.02 s |
| 4 | 6.29 s | 7.49 s | 8.73 s |

Each row covers 10,000 simulated joins. Run `cargo run --release --locked`
from the repository root to reproduce the table with the default RNG seed of 42.

## 7. Design decisions

Each decision below is deliberate. Each entry states the cost and why the
design accepts it.

- **Records carry no signature.** Only the channel authenticates a record. A
  validator therefore cannot forward a record, cannot prove to others that an
  owner sent conflicting records, and cannot give an outsider a verifiable
  copy. In return, no validator can alter or replay another's record, and no
  receiver verifies signatures on relayed data.
- **Only staked nodes and their backups participate.** An unstaked node, such
  as an RPC node, learns nothing from Beacon and needs another service to
  find validators. The restriction bounds every validator's state by the
  roster and puts a stake cost on every identity that can send messages.
- **Every participant is a full participant.** Any roster key can connect to
  every validator and use every budget. An attacker with many keys multiplies
  each bound by the number of keys. SIMD-0357 sets the price of a key.
- **The mesh dials wherever a participant points.** A validator that
  publishes a new Beacon socket draws one dial from each peer, and it can
  name an address it does not own. An honest validator that joins draws the
  same dials, so no receiver can tell the two apart before dialing. The
  limits bound how often one identity can do this and cannot remove it. No
  limit is keyed by the destination, so colluding identities can point about
  20 MB per second of dials at one address. The [limits chapter](beacon-limits.md#3-traffic-the-mesh-can-point-at-one-address) derives
  the figure.
- **The full mesh grows with the roster.** Connections, keepalives, and
  direct messages grow in proportion to the roster, and after a restart of
  the whole cluster every pair handshakes again. The design accepts this to
  avoid relaying records.
- **The newest record wins.** Records have no version or timestamp. Two
  machines with one node key displace each other's connection and record at
  every peer, and a SnapshotHashes record with lower slots replaces one with
  higher slots. Ordering records across connections would need synchronised
  clocks or a counter that the owner never loses.
- **A record outlives its validator.** A stopped validator stays listed until
  its lease expires, because a shorter lease would need more frequent
  renewals. Peers then keep redialing its last verified socket until the
  identity leaves the roster, even if the address has passed to another
  host. These redials let a partition heal without operator action.
- **Direct and referral messages share one stream.** A peer that exceeds one
  read budget delays its own messages of the other kind. Separate streams
  would remove the stall. One ordered channel keeps the protocol independent
  of the transport.
- **A newcomer trusts its seeds.** Any roster key can answer at a seed
  address. A malicious seed can list only colluding nodes, and a newcomer
  with that one seed connects only to them. The design requires no defence:
  no minimum share of stake with live records, no configured seed identity,
  and no second seed. The reported share of roster stake with a live record
  is the operator's signal, and it is unreliable while the newcomer's roster
  is old. An attacker can also delay joins by flooding a seed with first
  packets that carry no token, which fills the seed's [pool for unknown
  sources](beacon-implementation.md#handshakes).
- **The accepting side works first.** TLS 1.3 makes the accepting side do its
  public-key work before the dialer proves anything, so each admitted
  handshake costs a key exchange and, with a signature key, a signature. The [handshake limits](beacon-implementation.md#handshakes) bound how often this
  happens and cannot remove it.
- **Anyone can learn which identity uses a socket.** The accepting side
  presents its certificate before the dialer authenticates, so any host that
  completes address validation learns the node key behind a Beacon socket.
  Gossip already publishes this mapping.

## 8. Open issues

The issues below still need a decision or a rule. They
concern the protocol itself. The [implementation chapter](beacon-implementation.md#4-open-issues) lists the open issues
of the limits and of the QUIC implementation.

### Attacks without a defence

- **Service sockets without a handshake are never verified.** An identity
  can point its turbine or repair socket at any address, and every validator
  then sends that service's datagrams there. Gossip has the same weakness
  today. The bucket for changed records in the [limits chapter](beacon-limits.md#1-rate-limits) limits how often the
  target can change and does not stop the redirection. [Section 2](#service-sockets-used-by-other-modules) covers the
  services that run over QUIC.
- **Reflected dials can reach other services.** The [socket checks](beacon-implementation.md#dials) refuse only
  another identity's Beacon socket. A hint or a published socket can name
  another service of a validator. ALPN lets that service reject the handshake
  cheaply, but the attempt still uses any handshake budget that the service
  applies before TLS.
- **The mesh can be pointed at one address.** No dial limit is keyed by the
  destination. Colluding identities can name one address in their hints and
  published sockets, and every validator then dials it. The address receives
  at most about 20 MB per second, 164 Mbit/s, in 1,200-byte packets. The
  [limits chapter](beacon-limits.md#3-traffic-the-mesh-can-point-at-one-address) derives the figure. A limit for each destination
  prefix would lower it to about 5 MB per second. The design leaves it out,
  because colluding peers could use such a limit to block honest dials into
  a prefix, and because it slows a join into a prefix that holds many
  validators.

None of these attacks is new, and none is the cheapest of its kind.

- **Gossip has all three today.** Gossip verifies no advertised socket, and
  every node sends packets to whatever gossip address a ContactInfo names.
  Advertising one needs no stake. Beacon adds no exposure here, and it
  requires a roster key where gossip requires none.
- **The handshake budget has easier attacks.** Any host can spend a service's
  handshake budget by dialing it directly. Pointing the cluster at the
  service takes a roster key and gains little.
- **Unauthenticated services are going away.** Quantumglow will require an
  authenticated transport for turbine and repair. No service will then send
  traffic to a socket without knowing who receives it, and the mismatch
  reports in [section 2](#service-sockets-used-by-other-modules) will cover every service.

### Rules not yet written

- **Response to a mismatch.** [Section 2](#service-sockets-used-by-other-modules) sets only the minimum. No rule says
  whether a mismatch counts against the owner, or how many mismatches a
  record may collect before Beacon drops it.
- **Several vote accounts for one identity.** No rule says which node key
  authenticates a node identity that has more than one vote account.
