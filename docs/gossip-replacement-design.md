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

This summary describes which messages the protocol sends and why. The later
sections give the details, the [limits chapter](beacon-limits.md) gives the limits, and the
[implementation chapter](beacon-implementation.md) gives the requirements on the transport.

1. **Joining.** A newcomer dials the Beacon socket of one or more participants, 
   its seeds. The peers authenticate each other as roster identities.
2. **Publication.** The dialer sends its ContactInfo as the first message. The
   record tells the peer where the dialer's services are and which port its
   Beacon socket uses. The publication also carries a return token.
3. **Dial back.** The peer dials that port at the address the connection
   came from and presents the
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
   SnapshotHashes to every peer on every second change of the record. A bootstrapping validator uses these records to choose a snapshot.
7. **Redial.** A validator keeps dialing the last verified socket of every
   roster identity it has lost. One successful redial reconnects the two
   sides of a partition, and referrals restore the rest.

The animation shows steps 1 to 4 as a newcomer A joins through its seed B.

![A looping animation of newcomer A joining through its seed B. A connects to B and sends its ContactInfo, and B connects back and sends its own. B sends C a referral that lists A's Beacon socket. C connects to A and sends its ContactInfo, and A connects back to C and sends its own. B and C then send referrals to D and E, which connect to A and send their ContactInfo. A connects back to D and E and sends them its ContactInfo.](images/beacon-join-animation.svg)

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

A dials B, and each peer authenticates the other's node key and verifies that
both belong to the same cluster. A sends its ContactInfo with a return token
as the first message. B then dials A back with the token and sends its own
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
- **Accepting.** Accept a token for one connection attempt, from the address
  it names, before it expires. Every packet of that attempt may carry it, so
  a retransmitted first packet is still accepted. Treat any other token as absent, and handle the packet as one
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
- The source IP address of each connection, as that check confirmed it. It
  gives the peer's Beacon address.
- A place in the dialer's first packet for a return token.

Any transport with these properties can carry Beacon. [Implementation section 2](beacon-implementation.md#2-quic-implementation) specifies the
use of QUIC.

**No state before the dialer is identified.** The transport should also let
the accepting side keep no state for a dial until it knows the dialer's
identity. Only roster identities could then make a validator hold state. A
handshake in which the dialer proves its key in its first message has this
property.

QUIC does not have it. TLS 1.3 has the accepting side answer first, and the
dialer's certificate and proof arrive only in its second flight. The
accepting side holds handshake state for that round trip, for any host with
a valid token. A return token proves an address and no key, so it does not
change this. The [handshake limits](beacon-implementation.md#handshakes) bound this state and cannot remove it.

### Connection lifecycle

On an incoming connection, the validator verifies the return path before it
does expensive cryptographic work or allocates buffers. A valid return token
passes this check. Each validator uses its local monotonic clock.

| Timer | When it fires | Action |
| --- | --- | --- |
| Beacon send tick | Every 250 ms | Queue due direct messages for up to 250 peers and at most one referral message. A first publication does not wait for the tick. |
| Handshake deadline | 5 s after admission starts | Release resources held by an incomplete handshake. |
| ContactInfo renewal | Every 5 min for each outgoing peer | Resend the owner's current ContactInfo, even if it has not changed. |
| ContactInfo lease | 15 min after the last valid publication from the owner | Remove the entry from lookup and referrals, close the owner's incoming connection, and keep its last verified socket for slow redials. Only a valid publication from the owner resets the timer. A later referral hint for the socket can also trigger a new dial. |

If a verified path goes down, stop advertising its socket and keep the peer's
live ContactInfo for redialing. If a peer's Beacon socket changes, keep the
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
and does not count toward the tick's budget.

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

**The publisher's Beacon socket.** A record carries a Beacon port and no
Beacon address. The owner's Beacon socket is the source IP address of the
connection that delivered the record, with that port. The transport has
already checked that the owner receives packets at that address, so a
validator can only be dialed at an address it holds. A validator must
therefore dial all its peers from the one IP address of its Beacon socket. A
cluster uses one address family for Beacon, because an IPv4 validator and an
IPv6 validator cannot connect to each other.

**Dialing the publisher.** Compare that socket with the socket
the validator has verified, or is verifying, for that owner.

- **Same socket.** Do nothing.
- **No socket yet.** Request a dial to the socket and present the
  owner's return token, if the validator holds one.
- **Different socket.** Request a dial to the new socket and keep the old
  connection. Close the old connection once the new socket verifies. If the
  dial fails, keep the old connection. Referrals stop advertising the old socket
  at once, because it is no longer the owner's socket. The socket differs
  when the owner publishes a new port, or dials again from a new address.

Every dial request passes the [dial limits](beacon-implementation.md#dials). A record that differs
from the stored one also passes the bucket for changed records in the
[limits chapter](beacon-limits.md#1-rate-limits).

![A valid publication replaces the owner's stored record and resets its lease. The receiver then compares the Beacon socket with the verified one. It does nothing if they match, dials if it has no socket yet, and otherwise dials the new socket while keeping the old connection until the new socket verifies.](images/beacon-receive.svg)

### Service sockets used by other modules

Beacon owns the cluster topology. Other modules, such as TPU, TPU forwards,
and the vote network, keep no copy of the records and ask Beacon for a peer's
service socket each time they need it. Beacon hands out an owner's service
sockets only while it holds a verified Beacon socket for that owner.

Beacon dials and verifies only the Beacon socket. The other services carry a
full socket, so a record can name a service socket that its owner does not
control. A module that connects to a
service socket authenticates the same node key that Beacon does, requires the
key of the record's owner, and reports the result to Beacon.

- **Match.** The peer presented the node key of the identity that published
  the record. Beacon marks that service socket as verified.
- **Mismatch.** The peer presented another key. The module closes the
  connection, sends no application data, and reports the owner's identity,
  the service, the socket, and the key it saw.

A module reports only a completed handshake, because a dial that times out
says nothing about who controls the address. After a mismatch, Beacon does
the following.

- **Withhold the socket.** Stop handing out the mismatched service socket to
  any module. The owner's other services and its Beacon connection are not
  affected.
- **Retry later.** Hand the socket out again after 5 minutes, so that a
  module can check it again.
- **Clear on change.** Clear the mark when the owner publishes a different
  socket for that service, or when its record expires.

A mismatch never counts against the owner, and it never causes Beacon to
drop the record. The owner may not have caused it. An attacker on the path
can answer a module's connection in the owner's place with its own roster
key. An operator can also move an identity between machines, and for a
moment the old record names a socket where the other identity answers.

A service without a handshake cannot be checked this way. Turbine and repair
send UDP datagrams to the advertised socket, and nothing shows who receives
them. Their sockets stay unverified.

### Wire format

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct ContactInfo {
    beacon_port: u16,
    #[wincode(with = "containers::Vec<_, UseIntLen<u8>>")]
    services: Vec<Service>,
}
```

`beacon_port` is the UDP port of the owner's Beacon socket. List 0–32 other
services in strictly increasing ID order. The service IDs remain
unspecified, and ID 0 is not used. Close the connection on a record that
breaks any of these rules: a Beacon port of 0, more than 32 services, a
service with ID 0, or IDs that repeat or are out of order.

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

**Stake of a referrer.** A validator acts on hints only from referrers that
hold at least a set amount of stake. The default is 10,000 SOL, and each
validator can configure its own value. It reads
and drops the referral messages of every other peer. A backup counts with
the stake of its primary.

- A hint can make a validator dial an address, so sending hints that count
  should not be nearly free. A roster key alone can be.
- Operators can raise the value in response to abuse without a change to
  the protocol.
- Every validator still sends referral passes, because it cannot know the
  setting of its peers.
- A seed must hold that stake. A newcomer acts on its seed's passes, and the
  residents act on the seed's hint for the newcomer.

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
- If it is not, queue nothing and check again on the next tick. A recipient
  on a slow or lossy path needs more than one tick to take a full message.
- If the recipient is still not writable after 4 ticks in a row, abandon the
  pass. The next tick starts a new pass with a new choice of recipient.

**Contents of a pass.** Walk the Beacon peer list in node-key order. Include
the sender's own Beacon socket and at most one socket for each other
participating node, including each backup under its own key. A peer's socket
is eligible only while the validator has a working, authenticated outgoing
connection to it and the owner's incoming connection and live ContactInfo
record still give that socket.

### From hint to verified peer

The steps below follow one hint. B is the referrer, A is the receiver, and C
is the validator at the hinted socket.

1. **B sends A a hint.** B's referral message lists C's Beacon socket. A records
   B as the referrer.
2. **A dials the socket.** C checks A's return path, and the two
   authenticate each other as roster identities of the cluster. A sends its
   own ContactInfo first, with a return token.
3. **C connects back.** After validating A's publication, C dials A's
   Beacon socket with the token and sends its own ContactInfo.

A can forward the socket once the return connection authenticates the same node
key, arrives from the address A dialed, and carries a live ContactInfo with
the port A dialed.

A dials a hinted socket once and does not retransmit its first packets. If
the dial fails, A dials the socket again only when a later referral lists
it.

Hint dials pass the [dial limits](beacon-implementation.md#dials) and the [hint limits](beacon-implementation.md#referral-hints). A failed
hint dial has no consequence for its referrer.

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
| Publication, no return token | IPv4 only | 32 services | 260 | 261 |
| Publication, no return token | IPv6 only | 32 services | 644 | 645 |
| Publication, 128-byte return token | IPv6 only | 32 services | 773 | 774 |
| Referral | IPv4 only | 2,729 sockets | 16,378 | 16,379 |
| Referral | IPv6 only | 909 sockets | 16,366 | 16,367 |
| Snapshot update (SnapshotHashes) | n/a | Full snapshot only | 41 | 42 |
| Snapshot update (SnapshotHashes) | n/a | Full and incremental snapshot | 81 | 82 |

For `v4` IPv4 services and `v6` IPv6 services, a complete publication takes
`5 + 8 × v4 + 20 × v6` bytes without a return token. The 5 bytes are the tag,
the Beacon port, the service count, and the token marker. A token of `n` bytes
adds `1 + n`. A complete referral message takes
`5 + 6 × v4 + 18 × v6` bytes.

### Traffic model

In the 4,000-node mesh, validators advertise four IPv4 services on average,
besides the Beacon port.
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
| ContactInfo renewal, four IPv4 services, no token | 5 + 4 × 8 = 37 | 3,999 / 300 | 493.21 |
| First referral message, 2,729 IPv4 sockets | 5 + 2,729 × 6 = 16,379 | 2 | 32,758 |
| Second referral message, 1,271 IPv4 sockets | 5 + 1,271 × 6 = 7,631 | 2 | 15,262 |
| Snapshot update, full and incremental snapshot | 1 + 40 + 1 + 40 = 82 | 3,999 / 80 | 4,098.98 |
| **Total** | | | **52,612.19** |

**Maximum per tick.** On the busiest tick, the sender transmits 250 direct messages and one
maximum-size referral message. The largest direct message is a publication with
32 IPv6 services and a 128-byte return token. A snapshot update takes at most 82 bytes. First publications are sent outside
the tick and are not included.

| Message | Bytes per message | Messages per tick | Bytes sent per tick |
| --- | ---: | ---: | ---: |
| ContactInfo publication, 32 IPv6 services and a token | 5 + 32 × 20 + 1 + 128 = 774 | 250 | 193,500 |
| Referral, 909 IPv6 sockets and 2 IPv4 sockets | 5 + 909 × 18 + 2 × 6 = 16,379 | 1 | 16,379 |
| **Total** | | | **209,879** |

### Received traffic

Every validator sends the same traffic, so a validator receives what it
sends, 52,612 bytes per second on average. One peer contributes
52,612 / 3,999 = 13.16 bytes per second.

The direct messages arrive at a steady 4,592 bytes per second. The referral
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

The simulation sets up every connection with a QUIC handshake that yields a
mutually authenticated channel. The accepting side proves its node key in
its handshake flight. The dialer proves its key in the flight that follows,
and its publication travels with that flight.

| Dial | Exchange | Round trips |
| --- | --- | ---: |
| First dial, no token | Initial and Retry | 1 |
| | Initial with the Retry token and key share, answered by the accepting side's key share, certificate, and proof | 1 |
| | The dialer's certificate and proof, with its publication and a return token | 0.5 |
| Return dial, with the return token | Initial with the return token and key share, answered by the accepting side's key share, certificate, and proof | 1 |
| | The dialer's certificate and proof, with its publication | 0.5 |

A first dial has delivered its publication after 2.5 round trips and the
return dial after 1.5, so a pair has verified each other after 4 round
trips, 400 ms. The time to compute the key exchange and the proofs is not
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
seconds and then learns the remaining sockets at once. Its hint dials draw
on the [bucket for hint dials](beacon-implementation.md#referral-hints), which allows 64 in flight. Verifying the last peers
therefore takes about 2 seconds longer than learning their sockets.

The simulation gives 90% of the residents enough stake to be referrers,
which is the share on mainnet for the default of 10,000 SOL. Every seed is
one of them.

### Simulated time to a complete Beacon peer list

| Seeds contacted at startup | Time to discover all sockets (median) | Time to verify all ContactInfo records (median) | Time to verify all records (95th percentile) |
| ---: | ---: | ---: | ---: |
| 1 | 7.92 s | 9.91 s | 10.70 s |
| 2 | 7.25 s | 9.27 s | 9.89 s |
| 3 | 6.93 s | 8.91 s | 9.49 s |
| 4 | 6.61 s | 8.63 s | 9.20 s |

Each row covers 10,000 simulated joins. Run `cargo run --release --locked`
from the repository root to reproduce the table with the default RNG seed of 42.

## 7. Design decisions

Each entry states a deliberate cost and what the design gets for it.

- **Records carry no signature.** A validator cannot forward a record or
  prove what an owner sent, and in return no one can alter or replay another's
  record.
- **Only staked nodes and their backups participate.** An unstaked node
  learns nothing from Beacon, and in return the roster bounds every
  validator's state and every sender has a stake cost.
- **Every participant is a full participant, except as a referrer.** An
  attacker with many roster keys multiplies each bound by the number of keys,
  and a roster key can cost very little. Hints are the exception: they count
  only from referrers with enough stake, so a validator with little stake is
  discovered like any other but cannot refer others.
- **The mesh dials wherever a participant points.** Colluding identities can
  point dials at an address they do not own, because a receiver cannot tell
  such a socket from an honest one before dialing. The [limits chapter](beacon-limits.md#3-traffic-the-mesh-can-point-at-one-address)
  gives the amount.
- **The full mesh grows with the roster.** Connections, keepalives, and
  direct messages grow in proportion to the roster, which avoids relaying
  records.
- **The newest record wins.** Two machines with one node key displace each
  other at every peer, because ordering records across connections would
  need synchronised clocks or a counter that the owner never loses.
- **A record outlives its validator.** A stopped validator stays listed until
  its lease expires and is redialed until it leaves the roster, which lets a
  partition heal without operator action.
- **Direct and referral messages share one stream.** A peer that exceeds one
  read budget delays its own messages of the other kind, and in return the
  protocol needs only one ordered channel from the transport.
- **A newcomer trusts its seeds.** A malicious seed can list only colluding
  nodes, and an attacker can delay joins by filling a seed's [pool for unknown
  sources](beacon-implementation.md#handshakes) with handshakes of its own. The design requires no
  defence.
- **The accepting side works first.** TLS 1.3 makes the accepting side do its
  public-key work before the dialer proves anything, and the [handshake limits](beacon-implementation.md#handshakes)
  bound how often.
- **Anyone can learn which identity uses a socket.** The accepting side
  presents its certificate before the dialer authenticates, and gossip
  already publishes this mapping.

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
- **Reflected dials can reach other services.** The [socket checks](beacon-implementation.md#dials) refuse only another identity's Beacon socket. A hint can name another service of a validator, and a published Beacon port can name another service at the publisher's own address. ALPN lets that service reject the handshake cheaply, but the attempt still uses any handshake budget that the service applies before TLS.
- **The mesh can be pointed at one address.** A validator can broadcast a hint  to all validators pointing at some victim node. This will draw connection attempts at the victim node. With PQC e.g. QUIC initial packets are more than 1KB each and can generate significant bandwidth. Through rate limits, the amount of traffic is currently limited to 9.6MB per second, and only a validator with enough stake to be a referrer can cause it. 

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

- **Several vote accounts for one identity.** No rule says which node key
  authenticates a node identity that has more than one vote account.
