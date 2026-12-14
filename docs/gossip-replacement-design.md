# Beacon, a replacement for gossip

We propose **Beacon**, a protocol in which nodes push updates on their own
timers. This limits how much work a malicious peer can trigger. Each node sends
its own ContactInfo record directly to every other node on the network. The
mutually authenticated channel identifies the sender, so the record needs no
separate signature.

Beacon uses four message types.

1. A **publication** carries the dialer's ContactInfo record over a mutually authenticated channel.
2. A **repair** message carries Beacon socket addresses a peer can dial to discover other validators.
3. A **snapshot update** carries the dialer's latest SnapshotHashes record over the same channel.
4. A **return token** lets the receiver dial the sender back without a separate address check.

Publications and snapshot updates are **direct messages**. A node sends them
only about itself, and receivers never forward them.

Each validator keeps a live ContactInfo record for every known staked identity.
If that identity has a backup, the validator keeps a separate record for it.

## Summary

This summary describes which messages the protocol sends and why. It leaves
out every limit, timer value, and buffer. The later sections give those
details.

1. **Joining.** A newcomer dials the Beacon socket of one participant, its
   seed. The two peers authenticate each other as roster identities.
2. **Publication.** The dialer sends its ContactInfo as the first message. The
   record tells the peer where the dialer's services are, including its
   Beacon socket. The peer then dials that socket and sends its own
   ContactInfo. Each pair of validators ends up with two connections, one for
   each direction.
3. **Return token.** After its publication, the dialer sends a return token.
   The peer presents the token when it dials back, which proves its address
   without an extra round trip.
4. **Repair.** Each validator regularly sends one peer the Beacon sockets of
   all the peers it has verified. The receiver dials the sockets it does not
   know, and each dial repeats steps 2 and 3. A newcomer discovers the whole
   mesh this way from a single seed.
5. **Renewal.** Each validator resends its ContactInfo to every peer at a
   fixed interval, and at once when the record changes. A record that is not
   renewed expires, so a validator that stops drops out of its peers' lists.
6. **Snapshot update.** A validator that produces snapshots sends its
   SnapshotHashes to every peer whenever the record changes. A bootstrapping
   validator uses these records to choose a snapshot.
7. **Redial.** A validator keeps dialing the last verified socket of every
   roster identity it has lost. One successful redial reconnects the two
   sides of a partition, and repair restores the rest.

## 1. Building and maintaining the validator mesh

Only staked nodes and their backups participate in Beacon. To join the
network, a validator needs the address of just one participant.

When the stake roster changes, the validator drops connections to nodes and
backups that are no longer eligible.

### Stake roster

The roster is the set of node identities that Solana admits to consensus
under SIMD-0357. It holds at most 2,000 staked identities for an epoch. Beacon
takes the roster from the validator's existing stake tracking.

**Node keys.** Beacon expects every vote account to hold a Falcon public key.
That key is the identity's node key in this document. A peer authenticates as
a roster identity by proving possession of the matching private key, and a
vote account without a Falcon key cannot take part.

**Old checkpoints.** A validator that starts from an old checkpoint holds an
old roster until it catches up. Until then it accepts identities that have
since left the admitted set and rejects identities that have joined.

**Backups.** Each staked identity can have one backup, and the backup has its
own node key. The roster therefore holds up to 2,000 staked identities and
their 2,000 backups, and every figure in this document counts 4,000
participants.

Solana does not record backup keys today. In the future the vote account will
record the backup's node key next to the primary's, and that record binds the
backup to its staked identity. A backup then joins and leaves the roster with
its primary. This document leaves the details of that record open.

### Connections

A dials B and opens a reliable, ordered channel. Each peer authenticates the
other's node key and verifies that both belong to the same cluster. A sends its own
ContactInfo in the first message as well as a Return token. After receiving it,
B dials A back, opens a second authenticated channel, and sends its own ContactInfo
and Return token. Both connections stay open. In a full mesh of 4,000 nodes (2,000
staked nodes and 2,000 backups), each validator maintains 7,998 connections.

![Validator A opens an authenticated channel to B, sends its ContactInfo first, and then sends a return token. B dials A with that token and sends its own ContactInfo and return token.](images/beacon-join.svg)

### Return tokens

An attacker can forge any validator's source address, so a validator under a
packet flood cannot tell which first packets come from its peers. This problem is
typically solved by e.g. QUIC Retry tokens. However, such tokens must be rate
limited and add an additional round-trip. Beacon mitigates these issues using a
return token is used whenever a peer dials back.

- **Issuing.** After its first publication on a connection, the dialer sends
  the peer a return token. The token names the IP address that the dialer
  connected to and an expiry time, and the dialer authenticates it with a key
  that only it holds. A token is valid for 1 hour.
- **Using.** The receiver keeps the newest token from each identity. When it
  dials that identity's Beacon socket, it presents the token in its first
  packet. A valid token validates the address at once, so the dial needs no
  Retry and saves a round trip.
- **Accepting.** Accept a token once, from the address it names, before it
  expires. Treat any other token as absent, and handle the packet as one
  without a token. A token validates an address only. The handshake still
  authenticates the node key.
- **Renewing.** Send a new token when the return connection from the peer is
  lost, at most once every 60 seconds. Send another every 30 minutes while the
  return connection stays missing.

A validator under a flood can restore every connection from its own side.
Each outgoing dial delivers a token, and the peer dials back with it. Only a
first contact with a seed, a hint dial, and a redial by a peer without a valid
token start without one.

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
- Reliable, ordered delivery from the dialer to the accepting side.
- A check of the return path before the accepting side does expensive work.
- A place in the dialer's first packet for a return token.

Any transport with these properties can carry Beacon. Section 8 specifies the
use of QUIC.

### Connection lifecycle

On an incoming connection, the validator verifies the return path before
performing expensive cryptographic operations or allocating buffers. With QUIC
it uses a Retry, which adds a round trip. A dial that presents a valid return
token skips the Retry.

Each validator uses its local monotonic clock.

| Timer | When it fires | Action |
| --- | --- | --- |
| Beacon send tick | Every 250 ms | Queue due direct messages for up to 250 peers and at most one repair message. |
| Handshake deadline | 5 s after admission starts | Release resources held by an incomplete handshake. |
| ContactInfo renewal | Every 2 min for each outgoing peer | Resend the owner's current ContactInfo, even if it has not changed. |
| ContactInfo lease | 15 min after the last valid publication from the owner | Remove the entry from lookup and repair, and keep its last verified socket for slow redials. Only a valid publication from the owner resets the timer. A later repair hint for the socket can also trigger a new dial. |

If a verified path goes down, stop advertising its socket and keep the peer's
live ContactInfo for redialing. If a peer publishes a new Beacon socket, keep the
working connection while verifying the new socket against the owner's identity.
Advertise the new socket once verification succeeds.

### Redialing lost peers

A partition that outlasts the lease removes every record of the far side.
Repair lists only sockets with a working connection, so no hint would ever
lead back across the split. Each validator therefore keeps dialing the peers
it has lost.

- **Last verified socket.** Remember the last verified Beacon socket of every
  identity on the stake roster, also after its lease expires. Store these
  sockets on disk and load them at startup. Forget a socket when its identity
  leaves the roster.
- **Slow redials.** Keep redialing the last verified socket of every roster
  identity that has no working connection. Section 6 sets the schedule, which
  slows to one dial every 30 to 60 minutes for each identity. Require the expected node key,
  as for any redial.
- **Seeds.** Treat each configured seed address as a last verified socket that
  never expires, and accept any roster key there.

One successful redial heals a partition. The two peers exchange
publications, each side then lists the other's socket in repair, and both
sides rediscover each other as in a cold join.

Report the share of roster stake that has a live ContactInfo record. A sudden
drop tells the operator that the validator is partitioned or eclipsed.

### Beacon messages

The dialer writes consecutive wincode-encoded `BeaconMessage` values to the
authenticated channel. The tag identifies the payload type, whose schema tells
the receiver where the next message begins.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
#[wincode(tag_encoding = "u8")]
enum BeaconMessage {
    #[wincode(tag = 1)]
    Publication(ContactInfo),
    #[wincode(tag = 2)]
    Repair(Repair),
    #[wincode(tag = 3)]
    SnapshotHashes(SnapshotHashes),
    #[wincode(tag = 4)]
    ReturnToken(ReturnToken),
}
```

Decode one value at a time with a **16 KiB limit per message**, including the
tag. Close the connection if a message has an unknown tag or an invalid count,
arrives in the wrong direction, or exceeds the size limit. Close it too if any
other message arrives before the dialer's first publication. Also close the
connection if the channel ends mid-message. [wincode reader API](https://docs.rs/wincode/0.6.3/wincode/config/fn.deserialize_from.html)

Limit reads from each authenticated peer with the two budgets in section 6,
one for direct messages and one for repair messages. The tag assigns every
byte to one of them. Count every byte toward that peer's budgets across
connections and reconnects, including bytes from duplicate or invalid messages.

A connection is **writable** when its stream holds no unsent bytes, so every
message queued earlier has been handed to the transport in full. Flow-control
credit alone does not make a connection writable. A peer can grant one byte
at a time and never let a message through.

Queue a message for a peer only while its connection is writable. Until then,
hold the newest record of each kind for that peer and drop the older ones. At
most one message then waits unsent for any peer.

## 2. Broadcasting ContactInfo records

### Sending ContactInfo records

A validator sends its ContactInfo when it opens a connection to a peer and
refreshes the record every **two minutes**. A validator can send up to 250
direct messages per 250 ms Beacon tick, and due publications go first. With all connections writable, the validator
can queue a refresh for all 1,999 peers in **8 ticks (2 seconds)**, or all
3,999 peers in **16 ticks (4 seconds)** when every staked node has a backup.

![A refreshes its ContactInfo with B and C. B later pushes A's Beacon socket to D so D can connect to A.](images/beacon-propagation.svg)

Repair lets other validators discover the owner's Beacon socket. When a
validator connects to that socket, the two peers exchange ContactInfo records.

### Receiving ContactInfo records

**Storing the record.** The stream delivers an owner's records in the order
it sent them. Each valid record on the owner's current incoming connection
replaces the stored one and resets the lease. When the owner dials again,
close its old incoming connection and keep the stored record until the first
record arrives on the new connection.

**Dialing the publisher.** Compare the record's Beacon socket with the socket
the validator has verified, or is verifying, for that owner.

- **Same socket.** Do nothing.
- **No socket yet.** Request a dial to the advertised socket.
- **Different socket.** Request a dial to the new socket and keep the old
  connection. Close the old connection once the new socket verifies. If the
  dial fails, keep the old connection. Repair stops advertising the old socket
  at once, because the owner's record no longer lists it.

Every dial request passes the dial limits in section 6.

![A valid publication replaces the owner's stored record and resets its lease. The receiver then compares the Beacon socket with the verified one. It does nothing if they match, dials if it has no socket yet, and otherwise dials the new socket while keeping the old connection until the new socket verifies.](images/beacon-receive.svg)

### Wire format

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct ContactInfo {
    #[wincode(with = "containers::Vec<_, UseIntLen<u8>>")]
    services: Vec<Service>,
}
```

List 1–32 services in strictly increasing ID order, starting with Beacon
(ID 0). Other service IDs remain unspecified.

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
connection to a peer, and again to every peer whenever the record changes. The
channel is reliable, so the validator does not resend an unchanged record.

The record changes every 200 blocks. A slot takes 200 ms on mainnet, so a
validator publishes a new record about every 200 × 200 ms = 40 seconds.

Snapshot updates share the budget of 250 direct messages per tick with
publications. Due publications go first, so a snapshot fan-out cannot delay a
lease renewal. If the record changes again before a peer's update is queued,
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

## 4. Repair

### Repair messages

A repair message carries the Beacon sockets of the sender's verified peers.
The receiver dials the sockets it does not know yet, and so discovers nodes it
has no connection to. A message groups the sockets by IP version, and each
entry contains an IP address and a port.

Each socket in a repair message is a **hint**. It is unverified until the
receiver has dialed it. The peer that sent the hint is its **referrer**, and a
dial to a hinted socket is a **hint dial**.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct Repair {
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv4: Vec<SocketAddrV4>,
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv6: Vec<SocketAddrV6>,
}
```

A 16 KiB repair message holds up to 2,729 IPv4 sockets. With 4,000 eligible
IPv4 sockets, a full pass takes at most two messages.

### Beacon tick

A repair pass sends the validator's whole Beacon peer list to one recipient,
one message per tick. On each **250 ms** tick, queue at most **one repair
message**. What the tick does depends on whether a pass is in progress.

**No pass in progress.** Choose a recipient uniformly at random among the
authenticated, writable outgoing connections whose repair budget covers the
whole pass. Section 1 defines writable, and section 6 defines the budget.

- If a connection qualifies, queue the first message of the pass to it.
- If none qualifies, queue nothing and try again on the next tick.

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

1. **B sends A a hint.** B's repair message lists C's Beacon socket. A records
   B as the referrer.
2. **A dials the socket.** A checks the return path, authenticates C as a
   staked validator in the cluster, and sends its own ContactInfo first.
3. **C connects back.** After validating A's publication, C dials A's
   advertised Beacon socket and sends its own ContactInfo.

A can forward the socket once the return connection authenticates the same node
key and the live ContactInfo lists the Beacon socket A dialed.

Hint dials pass the dial limits and the hint limits in section 6. If a
referrer repeatedly sends unusable hints, the validator suppresses that
referrer's hints as section 9 describes. The penalty applies only to the
processing of hints from that referrer.

<details>
<summary>Example of forwarding a peer's socket after verification</summary>

```rust
{{#rustdoc_include checks/cache-pass.rs:example}}
```

</details>

## 5. Traffic per validator

### Encoded message sizes

The **16,384-byte limit** applies to one wincode `BeaconMessage`,
including its one-byte tag.

| Message | Address family | Maximum contents | Payload bytes | Complete message bytes |
| --- | --- | ---: | ---: | ---: |
| Publication (ContactInfo) | IPv4 only | 32 services | 257 | 258 |
| Publication (ContactInfo) | IPv6 only | 32 services | 641 | 642 |
| Repair | IPv4 only | 2,729 sockets | 16,378 | 16,379 |
| Repair | IPv6 only | 909 sockets | 16,366 | 16,367 |
| Snapshot update (SnapshotHashes) | n/a | Full snapshot only | 41 | 42 |
| Snapshot update (SnapshotHashes) | n/a | Full and incremental snapshot | 81 | 82 |
| Return token | n/a | 128-byte token | 129 | 130 |

For `v4` IPv4 entries and `v6` IPv6 entries, a complete publication takes
`2 + 8 × v4 + 20 × v6` bytes. A complete repair message takes
`5 + 6 × v4 + 18 × v6` bytes.

### Average per second

In the 4,000-node mesh, validators advertise four IPv4 services on average.
Each node sends its ContactInfo to its 3,999 peers every 120 seconds. A repair
pass sends all 4,000 Beacon sockets in two messages on consecutive 250 ms
ticks, so each node sends two complete passes per second. Each node also
produces a new SnapshotHashes record every 200 blocks and sends it to its
3,999 peers. The interval is about 200 slot times, or 40 seconds with 200 ms
slots.

| Message | Bytes per message | Messages per second | Bytes sent per second |
| --- | ---: | ---: | ---: |
| ContactInfo renewal, four IPv4 services | 2 + 4 × 8 = 34 | 3,999 / 120 | 1,133.05 |
| First repair message, 2,729 IPv4 sockets | 5 + 2,729 × 6 = 16,379 | 2 | 32,758 |
| Second repair message, 1,271 IPv4 sockets | 5 + 1,271 × 6 = 7,631 | 2 | 15,262 |
| Snapshot update, full and incremental snapshot | 1 + 40 + 1 + 40 = 82 | 3,999 / 40 | 8,197.95 |
| **Total** | | | **57,351.00** |

### Maximum per tick

On the busiest tick, the sender transmits 250 direct messages and one
maximum-size repair message. The largest direct message is a publication with
32 IPv6 services. A snapshot update takes at most 82 bytes.

| Message | Bytes per message | Messages per tick | Bytes sent per tick |
| --- | ---: | ---: | ---: |
| ContactInfo publication, 32 IPv6 services | 2 + 32 × 20 = 642 | 250 | 160,500 |
| Repair, 909 IPv6 sockets and 2 IPv4 sockets | 5 + 909 × 18 + 2 × 6 = 16,379 | 1 | 16,379 |
| **Total** | | | **176,879** |

## 6. Limits

An honest validator sends every message on its own timers, and no peer can
make it send more. The protocol therefore fixes the largest load that an
honest validator puts on a peer, and section 5 computes it. Each limit in this
section sits above that load. A receiver can then enforce the limits strictly.
An honest validator stays inside them without coordination, and a peer that
exceeds one has left the protocol.

The same holds for dials and handshakes. The roster bounds how many peers a
validator has, so it bounds how many dials and handshakes honest operation
needs. Section 11 lists the cases where a limit can still catch an honest
validator.

The tables below list every limit that an implementation needs, first the
rates and then the sizes. The status column has three values.

- **Set.** This document gives the value.
- **Open.** The value waits for a benchmark or a decision.
- **Missing.** No rule exists yet. Section 11 describes the gap.

`M` is the number of roster identities without a verified connection, as the
Repair hints subsection defines it. Deadlines and timeouts are listed in
sections 1 and 9.

### Rate limits

These are the limits a validator enforces on what it receives. A limit applies
to one peer, to one source address, or to all peers together.

**For each peer.** A peer is an authenticated roster identity. Keep each of
these limits for the identity across connections and reconnects.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Direct message bytes read | 16 bytes per second, burst 2,048 bytes | Set | 6 |
| Repair message bytes read | 256 bytes per second, burst 73,728 bytes | Set | 6 |
| New Beacon sockets dialed for the peer | 1 per 5 minutes, burst 2 | Set | 6 |
| Failed hint dials for the peer's hints | 16 in the first 60 s, then about 1 per 60 s | Set | 6 |
| Refusal of connections after a violation | 1 s, doubling to 5 minutes, reset after 15 minutes | Set | 9 |
| Suppression of the peer's hints after a penalty | No duration | Missing | 11 |
| Accepted connections without a violation | None | Missing | 11 |
| Changed records | None | Missing | 11 |
| QUIC packets on one connection | None | Missing | 11 |
| Key updates on one connection | None | Missing | 11 |

**For each source address.** These apply before the peer is authenticated, to
a source that a token has validated. Count IPv4 sources by address and IPv6
sources by /64.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Handshakes for a known source | Per second with a burst | Open | 6 |
| Handshakes for an unknown source | Per second with a burst | Open | 6 |
| Block of an unknown source that fails | 1 s, doubling to 5 minutes | Set | 6 |
| Ban of a source with a bad signature | 5 minutes, doubling to 1 hour | Set | 6 |
| Expiry of the doubling for blocks and bans | None | Missing | 11 |

**Across all peers.** These limits are global to the validator.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Initials without a token admitted | One budget | Open | 8 |
| Retry replies | 1 for each admitted Initial | Set | 8 |
| Closes for an invalid token | 1 per interval, interval not set | Open | 8 |
| Stateless resets | 1 per interval, interval not set | Open | 8 |
| Version Negotiation replies | Per second, not set | Open | 8 |
| Age of a Retry token it accepts | At most 10 s | Set | 8 |
| Age of a return token it accepts | At most 1 hour, accepted once | Set | 1 |
| Rotation of the token keys | No interval | Missing | 11 |
| Handshakes for all unknown sources | Per second | Open | 6 |
| Handshakes for all sources | Per second, at least 500 | Open | 6 |
| Failed hint dials | 64 per 60 s | Set | 6 |
| Failed hint dials into one destination prefix | 8 per 60 s | Set | 6 |
| Failed dials to published sockets in one destination prefix | 8 per 60 s | Set | 6 |
| Retry of a failed hinted socket | After 5 minutes, doubling to 1 hour | Set | 6 |

The two read budgets have no global counterpart. With 3,999 peers they add up
to at most 63,984 bytes of direct messages and 1,023,744 bytes of repair
messages per second.

**The validator's own pace.** A receiver does not enforce these directly.
They are the rates at which an honest validator sends and dials, and the
limits above are derived from them.

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| Direct messages queued per tick | 250 per 250 ms | Set | 2 |
| Repair messages queued per tick | 1 per 250 ms | Set | 4 |
| ContactInfo renewal to each peer | Every 2 minutes | Set | 1 |
| Return token after a lost return connection | 1 per 60 s | Set | 1 |
| Return token while the return connection stays missing | 1 per 30 minutes | Set | 1 |
| Keepalive on an idle connection | 1 per 20 s | Set | 9 |
| Copy of a recipient's repair budget | 250 bytes per second, burst 73,728 bytes | Set | 6 |
| Initial packets for one dial | 3 within 5 s | Set | 6 |
| Redial of a verified socket | 1 s apart, doubling to 5 minutes, then to 1 hour after the lease expires | Set | 6 |
| Reset of the redial backoff | None | Missing | 11 |

### Size limits

| Limit | Value | Status | Section |
| --- | --- | --- | --- |
| **Messages** | | | |
| One Beacon message | 16,384 bytes | Set | 1 |
| Services in a ContactInfo | 1 to 32 | Set | 2 |
| Sockets in a repair message | 2,729 IPv4 or 909 IPv6, checked before allocating | Set | 4, 9 |
| Incremental snapshots in a SnapshotHashes | 1 | Set | 3 |
| Return token | 1 to 128 bytes | Set | 1 |
| Certificate and handshake messages | None | Missing | 11 |
| **One connection** | | | |
| Streams from the dialer | 1 unidirectional, no bidirectional | Set | 8 |
| Streams from the accepting side | None | Set | 8 |
| Stream and connection receive windows | 16 KiB | Set | 8 |
| Connection IDs for the peer | 2 | Set | 8 |
| QUIC datagrams | Disabled | Set | 8 |
| Messages waiting unsent for one peer | 1, at most 16,384 bytes | Set | 1 |
| **State for one identity** | | | |
| Incoming connections | 1, a new one replaces the old | Set | 2 |
| Dials in flight | 1 | Set | 6 |
| Published socket waiting for a dial | 1, the newest | Set | 6 |
| ContactInfo records | 1 | Set | 2 |
| SnapshotHashes records | 1 | Set | 3 |
| Return tokens held | 1, the newest | Set | 1 |
| Last verified sockets, kept on disk | 1 | Set | 1 |
| Read budgets | 2, direct and repair | Set | 6 |
| Outgoing connections waiting for a return dial | 1, with no timeout | Missing | 11 |
| **Roster** | | | |
| Staked identities in one epoch | 2,000 | Set | 1 |
| Backups | 2,000 | Set | 1 |
| Identities admitted around an epoch boundary | No cap | Missing | 11 |
| **Repair hints** | | | |
| Queued candidates for one referrer | `M` | Set | 6 |
| Queued candidates in total | `2 × M` | Set | 6 |
| Hint dials in flight for one referrer | A window from 1 to `M`, starting at 16 | Set | 6 |
| Hint dials in flight in total | `M` | Set | 6 |
| Failed sockets remembered | 8,000 | Set | 6 |
| Dialed hints remembered for one referrer | 32 | Set | 9 |
| **Dial tokens for one prefix** | | | |
| Tokens for hint dials | 8, at most 2 for one referrer | Set | 6 |
| Tokens for dials to published sockets | 8 | Set | 6 |
| Prefixes with token state | No cap | Missing | 11 |
| **Handshake admission** | | | |
| Pending connection attempts | At most the handshakes in flight | Open | 8 |
| Bytes buffered for one pending attempt | 8 KiB | Set | 8 |
| Bytes buffered for all pending attempts | Pending attempts × 8 KiB | Open | 8 |
| Handshakes in flight | At least 5 s of the total handshake rate | Open | 6 |
| Banned sources | 65,536 | Set | 6 |
| Blocked sources | No cap | Missing | 11 |
| Sources with handshake limiter state | No cap | Missing | 11 |
| Used return tokens remembered | No cap | Missing | 11 |

### Direct messages accepted from one peer

The protocol fixes how often each direct message is due, so the largest
honest load is known.

| Message | Largest size in bytes | Shortest regular interval | Bytes per second |
| --- | ---: | ---: | ---: |
| Publication, 32 IPv6 services | 642 | 120 s | 5.35 |
| Snapshot update, full and incremental snapshot | 82 | 40 s | 2.05 |
| **Total** | | | **7.40** |

The snapshot interval is 200 blocks at 200 ms per slot. A typical peer with
four IPv4 services sends 34 / 120 + 82 / 40 = 2.33 bytes per second.

Accept direct messages from each authenticated peer at **16 bytes per second
with a 2,048-byte burst**.

- **Rate.** 16 bytes per second is about twice the largest honest load. The
  spare 8.6 bytes per second pays for publications that a peer sends early
  because its ContactInfo changed, at one largest publication every 75
  seconds.
- **Burst.** A new connection starts with a publication, a return token, and
  a snapshot update, 642 + 130 + 82 = 854 bytes at most. The burst covers that
  exchange twice, for a peer that reconnects or changes its ContactInfo right
  after connecting, and leaves 340 bytes spare. An empty budget refills in
  128 seconds.

A return token counts toward this budget as a direct message. While a return
connection stays missing, a token every 30 minutes adds less than 0.1 bytes
per second.

Count the complete encoded message, including its tag, and count duplicate and
invalid messages too. Keep one budget per identity across connections and
reconnects.

When the budget cannot cover the next direct message, stop reading from that
peer until it can. Do not close the connection, because a reconnect costs both
sides a handshake. Repair messages from that peer wait behind the stalled
message. Each socket also arrives from other peers, so discovery does not
depend on one sender.

A sender stays inside this budget by its own pacing. If its ContactInfo
changes faster than the budget allows, it sends only the newest record once
the budget refills.

With 3,999 peers, a validator accepts at most 3,999 × 16 = 63,984 bytes of
direct messages per second.

### Repair messages accepted from one peer

A sender queues at most one repair message per tick and sends each pass to one
recipient, chosen uniformly from its `k` writable outgoing connections. A pass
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

Accept repair messages from each authenticated peer at **256 bytes per second
with a 73,728-byte (72 KiB) burst**.

- **Rate.** 256 bytes per second is about 1.5 times the largest honest average
  and 21 times the average in the full IPv4 mesh.
- **Burst.** A sender picks recipients at random, so passes arrive in clumps.
  The burst holds one IPv6 pass over 4,000 sockets, or three IPv4 passes. An
  empty budget refills in 288 seconds.

Charge each byte of a repair message as it is read, including the tag. Keep
one budget per identity across connections and reconnects. When the budget is
empty, stop reading from that peer until it refills. Do not close the
connection.

A stalled repair message also holds back the direct messages behind it,
because both kinds share one stream. The sender prevents this stall by keeping
its own copy of each recipient's repair budget.

- **Copy.** For each outgoing peer, keep a budget with the same 73,728-byte
  burst that refills at 250 bytes per second. The slower refill keeps the copy
  below the recipient's budget when the two clocks drift. Keep the copy for
  the identity across connections and reconnects.
- **Choosing a recipient.** Start a pass only to a recipient whose copy covers
  every message of the pass.
- **Charging.** Charge each repair message to the copy when it is queued. If
  the copy cannot cover the next message of a pass, abandon the pass.

In the full IPv4 mesh a recipient can afford a pass every 96 seconds and is
picked about once every 2,000 seconds, so the copy rarely removes a recipient
from the choice.

A sender that restarts loses its copies while each recipient keeps its budget,
so its first pass to a recipient can stall. A full IPv4 pass behind an empty
budget takes 94 seconds to read, and a full IPv6 pass takes 281 seconds. Both
leave the next publication inside the 15-minute lease. A sender that ignores
the copy delays only its own direct messages.

The budget limits one peer to 42 IPv4 hints per second after the burst.
With 3,999 peers, a validator accepts at most 3,999 × 256 = 1,023,744 bytes of
repair messages per second. The honest load in the full IPv4 mesh is two
passes per second, 48,020 bytes.

These figures assume a roster of 4,000 identities. A larger roster needs a
larger burst, sized to one IPv6 pass over the roster.

### Dials

A peer can make a validator dial an address of the peer's choosing, either by
publishing a new Beacon socket or by sending a repair hint. Each dial sends
QUIC Initial packets of 1,200 bytes to that address, so an unlimited dial
trigger turns the mesh into a traffic reflector. One dial scheduler handles
both sources and applies every limit below.

**Socket checks.** Do not dial a socket that has port 0 or an address that is
unspecified, loopback, private, link-local, multicast, broadcast, or
IPv4-mapped IPv6. A test cluster can relax the address checks by
configuration. Do not dial a published socket that is already the verified
socket of another identity.

**Cost of one dial.** Send at most three Initial packets before the 5-second
handshake deadline, padded to 1,200 bytes each. An unanswered dial costs the
destination at most 3,600 bytes. The first flight takes two of the three
packets, as section 8 explains.

**One dial per identity.** Keep at most one dial in flight for each identity.
If the identity publishes another socket during the dial, remember only the
newest one and dial it after the current dial ends.

**Socket changes per identity.** Allow each identity **one new Beacon socket
every 5 minutes, with a burst of 2**. The first dial to an identity spends a
token, and so does a dial that fails. Keep the budget across connections and
reconnects. An honest validator changes its Beacon socket only when its
operator moves it, so this budget does not slow it down. While the budget is
empty, keep the newest published socket and dial it when a token arrives.

A redial of an already verified socket after its connection drops spends no
token. Back off between such redials, starting at 1 second and doubling up to
5 minutes. After the owner's lease expires, keep doubling up to 1 hour. Shorten
each delay by a random share of up to half, so that validators that lost a
peer at the same moment do not redial it in step.

The slowest redials are 30 to 60 minutes apart, 45 minutes on average. With
2,000 identities out of reach, a validator then sends 2,000 × 3,600 / 2,700 =
2,667 bytes per second. An address whose validator has gone for good receives
3,999 × 3,600 / 2,700 = 5,332 bytes per second from the whole mesh, until the
identity leaves the roster.

**Dials per destination prefix.** Group destinations by /24 for IPv4 and /48
for IPv6. A dial takes a token from its prefix when it starts. A dial that
verifies its peer returns the token at once, and a dial that fails returns it
60 seconds later.

A peer that aims bogus sockets at a prefix could use up its tokens and block
honest dials to the validators there. Three rules prevent that.

- **Redials take no token.** A redial targets a socket this validator has
  already verified and requires the same node key, so no peer chooses its
  destination. Only the backoff above limits redials.
- **Separate pools.** Each prefix has **8 tokens for hint dials** and
  **8 tokens for dials to published sockets**. Bogus hints cannot block a dial
  to a socket that its owner published.
- **Two hint tokens per referrer.** Hints from one referrer hold at most two
  of a prefix's eight hint tokens at a time.

Using up a prefix's hint tokens takes four colluding referrers, and the
referrer penalty in section 9 then suppresses them. The validators in that
prefix still connect. They learn the dialing validator's socket from repair,
dial it, and publish their own sockets. Using up a prefix's tokens for
published sockets takes 40 colluding identities, because each may publish one
new socket every 5 minutes.

| Attack | Dials per reflector | Bytes per second across 3,999 reflectors |
| --- | ---: | ---: |
| One identity keeps changing its socket | 1 per 300 s | 3,999 × 3,600 / 300 = 47,988 |
| Any number of identities and hints aim at one prefix | 16 per 60 s | 3,999 × 16 × 3,600 / 60 = 3,839,040 |

The burst lets one identity trigger 2 × 3,999 dials at once, 28.8 MB in
total. A validator that advertises its real socket receives the same dials
when it joins.

### Repair hints

`M` is the number of roster identities to which the validator lacks a
verified connection. At most `M` hints can be useful, however many arrive. In a settled mesh `M` counts only the validators
that are offline. At a cold join `M` is 3,999.

**Filter before queueing.** Drop a hint whose socket is the validator's own, is
already verified, has a dial in flight, or failed recently. When `M` is zero,
drop every hint. These checks cost no dial.

**Retries.** Remember a failed socket for 5 minutes and drop hints for it in
that time. Double the period on each further failure, up to 1 hour. Remember
at most 8,000 failed sockets and forget the oldest first.

**Queued candidates.** Queue at most `M` candidates for each referrer and
`2 × M` in total. When the total is reached, evict from the referrer that
holds the most. Take candidates for dialing from the referrers in turn, so one
referrer's backlog cannot delay the others. If several referrers list the same
socket, queue it once.

**Dial window for each referrer.** Limit the hint dials in flight for one
referrer with a window.

- The window starts at 16 dials.
- Each dial that verifies its peer widens the window by one, up to `M`.
- Each dial that fails halves the window, down to one, and keeps its place in
  the window for 60 seconds.

An honest seed doubles its window every round trip and reaches 4,000 dials in
eight round trips. A referrer that sends unusable sockets gets 16 failed dials
in the first minute and about one per minute after that. The referrer penalty
in section 9 then suppresses it.

**Limits across the validator.** Keep at most `M` hint dials in flight. Once
64 hint dials have failed in the past 60 seconds, start no new hint dial until
the count drops below 64. Redials and dials to published sockets do not count
toward either limit and are not paused, so validators still find each other
when hint dials stop.

| Attack | Failed hint dials per reflector | Bytes per second across 3,999 reflectors |
| --- | ---: | ---: |
| One referrer sends unusable sockets | 16 per 60 s | 3,999 × 16 × 3,600 / 60 = 3,839,040 |
| Any number of referrers send unusable sockets | 64 per 60 s | 3,999 × 64 × 3,600 / 60 = 15,356,160 |

The limit per destination prefix still applies, so no prefix receives more
than the Dials table allows.

The simulated times in section 7 assume that every hint is dialed at once.
The window delays a cold join by a few round trips while it widens.

### Handshakes

Any host that passes address validation can make a validator do a key
exchange and a signature without holding a roster key, as section 10
describes. The steps below bound that work. Apply them in this order and drop the
packet without a reply at the first step that fails.

1. **Validate the source.** Require a valid Retry token or return token. Every
   later step relies on the source address being genuine.
2. **Check for a ban.** Drop the packet if the source is banned or blocked.
3. **Classify the source.** A source is **known** if its address matches the
   Beacon socket in a live ContactInfo record or a last verified socket.
   Every other source is **unknown**.
4. **Limit each source.** Count IPv4 sources by address and IPv6 sources by
   /64.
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

**Constraints on the values.** Whatever the benchmark shows, the values must
meet these requirements.

- The total must admit the honest peak. When all 3,999 peers reconnect over
  8 seconds, as in a cold join, about 500 handshakes arrive per second.
- The unknown pool must be a small share of the total, so that unknown sources
  cannot crowd out known ones.
- The limit for one source must admit a primary and its backup behind one
  address, with retries.
- The number of handshakes in flight must cover the total rate for the
  5-second handshake deadline.

**After the dialer's certificate arrives.** Look up its key in the stake roster
before verifying its signature, and close the connection without verifying if
the key is absent.

**Blocking a source.** If a handshake from an unknown source ends without
authenticating a roster key, block that source for 1 second. Double the period
on each further failure, up to 5 minutes. This covers a handshake that times
out and a key that is not on the roster. Known sources are only rate-limited,
because a validator with an older roster can fail this way honestly.

**Banning a source.** If a source presents a certificate and its
`CertificateVerify` signature does not verify, ban that source for 5 minutes.
Double the ban on each repeat, up to 1 hour. The ban applies to known and
unknown sources alike, because no honest implementation sends a signature
that fails. The Retry token proves that the source received a packet at the
address, so a host cannot get another host's address banned by spoofing it.
Keep at most 65,536 banned sources and evict the ban that expires soonest.

An unknown address that never authenticates is soon blocked and then gets one
handshake every 5 minutes.

**Newcomers.** A newcomer is unknown to every validator at first, and only its
first contacts depend on the unknown pool. A validator that learns the
newcomer's socket from repair dials it and sends it a return token. The
newcomer dials back with the token, and its publication makes its address
known.

Two limits of this scheme remain.

- A newcomer's first contact with its seed carries no token and uses the
  seed's unknown pool. Section 10 describes the resulting attack.
- A validator whose outgoing address differs from its Beacon address stays
  unknown to a peer until that peer has dialed it.

## 7. Cold discovery

The mesh has 4,000 IPv4 Beacon sockets across 2,000 staked nodes and 2,000
online backups, including the newcomer. The other nodes already know one another.
Times are measured from the first seed dial, assuming a 100 ms round-trip time
and zero local processing delay.

### Simulated time to a complete Beacon peer list

| Seeds contacted at startup | Time to discover all sockets (median) | Time to verify all ContactInfo records (median) | Time to verify all records (95th percentile) |
| ---: | ---: | ---: | ---: |
| 1 | 8.08 s | 8.58 s | 10.45 s |
| 2 | 7.42 s | 7.92 s | 9.83 s |
| 3 | 7.06 s | 7.56 s | 9.44 s |
| 4 | 6.77 s | 7.27 s | 9.16 s |

Each row covers 10,000 simulated joins. Run `cargo run --release --locked`
from the repository root to reproduce the table with the default RNG seed of 42.

## 8. QUIC implementation

This chapter applies when QUIC is the authenticated channel. Every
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
| Signature | Falcon-512 with padded, fixed-length signatures |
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

Offer and accept only the key exchange, cipher suite, and signature scheme in
the table. A peer that offers anything else fails the handshake, so no attacker
can negotiate a connection down to a classical algorithm.

### Authentication

Each peer presents a certificate that carries its Falcon public key and proves
possession of the private key with a Falcon signature in `CertificateVerify`.
The accepting side looks the public key up in the stake roster, as section 6
describes. The dialer does the same and, when it expects a particular
identity, requires that identity's key. [Handshake](https://www.rfc-editor.org/rfc/rfc9001.html#section-4.1)

A TLS library with a custom certificate verifier lets the verifier accept any
`CertificateVerify` signature. Both sides must verify the Falcon signature
against the key in the certificate, then check that the key is on the stake
roster.

TLS has no assigned signature scheme for Falcon, and no certificate encoding
for a Falcon key is standardised. Both are open, and every implementation must
use the same choice.

### Handshake size

| Item | Bytes |
| --- | ---: |
| ML-KEM-768 key share from the dialer | 1,184 |
| ML-KEM-768 ciphertext from the accepting side | 1,088 |
| Falcon-512 public key | 897 |
| Falcon-512 padded signature | 666 |

- **The dialer's first flight spans two Initial packets.** Its key share alone
  nearly fills one 1,200-byte packet. The limit of three Initial packets for
  one dial in section 6 therefore covers the first flight and one
  retransmission.
- **The accepting side replies with several packets.** Its flight carries a
  ciphertext, a certificate, and a signature. It sends them only to a
  validated source, which a Retry or a return token provides.
- **Benchmark with these algorithms.** The benchmark in section 6 must
  measure the handshake with ML-KEM-768 and Falcon-512.

### Tokens

- **Retry tokens.** Bind each token to the client's IP address and port and to
  the original destination connection ID. Authenticate it with a key that only
  the validator holds, rotate that key, and reject a token older than 10
  seconds.
- **Return tokens.** The dialer carries a return token in the token field of
  its Initial packet. The stack must create a token for a given IP address,
  accept it once in an Initial from that address as address validation, and
  treat an invalid, expired, or reused token as absent. A dialer must be able
  to attach a token it was given to a dial.

### Work before validation

The limits in section 6 start once a token has validated the source. Anyone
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
  open and belongs to the benchmark in section 6.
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

| Limit | Value |
| --- | --- |
| Pending attempts | No more than the limit on handshakes in flight in section 6, which is open |
| Bytes buffered for one pending attempt | 8 KiB |
| Bytes buffered for all pending attempts | The two limits above multiplied |

A Beacon handshake fits in a few datagrams, so 8 KiB for one attempt leaves
room to spare.

### Streams and flow control

The read budgets in section 6 count message bytes. The transport must stop a
peer from consuming memory or work outside them.

- **Streams.** The accepting side allows the dialer one unidirectional stream
  and never grants another. It allows no bidirectional streams. The dialer
  allows the accepting side no streams. Close the connection if the stream is
  reset or finished.
- **Flow control.** Set the stream and connection receive windows to 16 KiB,
  the size of one message. Enforce a read budget by leaving data unread, so
  the window stays closed. Do not read into a queue and throttle afterwards.
- **Unsent bytes.** The stack must report whether a stream holds bytes that
  it has not yet sent. Section 1 defines a writable connection by that test.
- **Connection IDs.** Because migration is disabled, allow the peer two
  connection IDs at most.

## 9. Implementation traps

Each rule below closes a gap that a straightforward implementation can leave
open.

### Authenticating the peer

- **Pin the key when the identity is known.** A dial to a published socket,
  and a redial of a verified socket, must fail unless the peer presents the
  expected node key. Only a hint dial accepts any roster key.
- **A hint dial can reach the validator itself.** A repair pass lists the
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
- **Check a count before allocating for it.** A repair count is a `u16`, so it
  can claim 65,535 entries. Before reserving memory, check that the entries
  fit in what remains of the 16 KiB message. The IPv6 count follows the IPv4
  entries, so check it when it arrives.
- **Invalid counts.** Close the connection if a ContactInfo lists no services
  or more than 32, if a return token is empty or longer than 128 bytes, or if
  a repair message lists no sockets. An honest repair
  message always carries the sender's own socket. Ignore a socket that appears
  twice in one repair message.

### Connection deadlines

| Timer | Value | Action |
| --- | --- | --- |
| First publication | 5 s after the handshake completes | The accepting side closes a connection that has not delivered a valid publication. |
| Keepalive | Every 20 s | The dialer sends a PING on an otherwise idle connection. |
| Idle timeout | 60 s | Either side closes a connection that has delivered no packets. |
| Lease expiry | 15 min after the last valid publication | The accepting side closes the owner's incoming connection when it removes the entry. |

The handshake deadline in section 1 ends when the peer is authenticated. These
timers keep an authenticated peer from holding a connection that carries no
publications.

### Repair passes

- **A stalled recipient.** A pass stays with one recipient across ticks. A
  recipient can stop reading after it is chosen, or grant flow-control credit
  one byte at a time. If the sender waits for it, all repair from the
  validator stops. At each tick, continue the pass only if the previous
  repair message has left the stream in full. Otherwise abandon the pass and
  choose a new recipient on the next tick. Never test for available credit
  instead, because one byte of credit passes that test. A stalling recipient
  then costs one tick each time it is chosen, and its unsent message keeps it
  out of the choice until the message drains.
- **No repair on connect.** Only the tick starts a pass, and it chooses the
  recipient at random. A new connection must not trigger a pass, or a peer
  that reconnects in a loop would claim every pass.

### Penalising a referrer

A node that refuses dials makes every referrer that lists its socket look
unreliable. A penalty based on the number of failed hints lets a few such
nodes turn a validator against its honest referrers.

Judge a referrer by the share of its hints that failed. Penalise it only when
more than half of its last 32 dialed hints failed. Do not count a failure for
a socket that another referrer also listed in the same period.

### Admitting handshakes

- **Validate before counting.** Apply the handshake limits, blocks, and bans
  in section 6 only to a source that a Retry token has validated. A limit
  keyed by an unvalidated address lets anyone exhaust another host's budget.
- **IPv6 sources.** One host can use every address in its /64. Count
  handshakes, blocks, and bans by /64 for IPv6 and by address for IPv4.
- **Shared addresses.** A ban covers every host behind the address. An
  attacker that shares an address with a validator, or sits on the path to it,
  can get that address banned for up to an hour.

### Reconnecting after a violation

A peer whose connection was closed for a protocol violation can dial again at
once, and each attempt costs the accepting side a handshake.

After closing a connection for a violation, refuse that identity's incoming
connections for a penalty period. Start at 1 second and double the period on
each further violation, up to 5 minutes. Reset it after 15 minutes without a
violation. The handshake must complete before the identity is known, so close
a refused connection as soon as the peer is authenticated. The per-source
handshake limit bounds the cost of those handshakes.

An honest dialer backs off on the same schedule, as section 6 requires for
redials, so the penalty does not lock it out.

## 10. Design decisions

Each decision below is deliberate. Each entry states its cost and the reason
the design accepts it.

### Records carry no signature

A ContactInfo or SnapshotHashes record is authenticated only by the channel it
arrives on. Three costs follow.

- **No forwarding.** A validator cannot pass a record on, because the next
  receiver could not check it. Every pair of validators must connect directly.
- **No proof of misbehaviour.** An owner can send different records to
  different peers, and no peer can show another what it received. A validator
  can penalise a peer locally and cannot prove the abuse to anyone else.
- **No verifiable copy for outsiders.** A node outside the mesh that obtains a
  record must trust whoever relayed it.

In return, no validator can alter or replay another validator's record, and no
receiver spends time verifying signatures on relayed data.

### Only staked nodes and their backups participate

An unstaked node, such as an RPC node, cannot join the mesh and learns nothing
from Beacon. It needs another service to find validators. The restriction
bounds the state and the connections of every validator by the stake roster,
and it puts a stake cost on every identity that can send messages.

### Every participant is a full participant

Any key on the roster can connect to every validator and use every budget in
section 6. The limits bound what one identity can do. An attacker who holds
many roster keys multiplies each bound by the number of keys. SIMD-0357 sets
the price of a key: enough stake to rank among the 2,000 admitted vote
accounts, and a ticket burned every epoch.

### The mesh dials wherever a participant points

A validator that publishes a new Beacon socket draws one dial from each of its
3,999 peers, 3,999 × 3,600 = 14.4 MB at most. It can name an address it does
not own. The same dials reach an honest validator when it joins, so no
receiver can tell the two cases apart before dialing. Section 6 limits how
often one identity can do this and cannot remove it.

### The full mesh grows with the roster

Each validator holds two connections to every other participant, 7,998 in the
4,000-node mesh. Connections, keepalives, and direct messages all grow in
proportion to the roster. After a restart of the whole cluster, every pair
handshakes again. The design accepts this cost to avoid relaying records.

### The newest record wins

Records have no version or timestamp. The latest record on the owner's current
connection replaces the previous one.

- **Two machines with one node key.** Each machine's new connection displaces
  the other's at every peer, and its record replaces the other's. The stored
  record, including the Beacon socket, alternates between the two machines.
  The socket-change budget in section 6 slows the resulting dials and does not
  stop them.
- **Lower snapshot slots.** A SnapshotHashes record with lower slots replaces
  one with higher slots.

The stream already orders the records of one connection. Ordering records
across connections or machines would need synchronised wall clocks or a
counter that the owner never loses, and the design uses neither.

### A record outlives its validator

A validator that stops keeps a live record at its peers for up to 15 minutes,
and its services stay listed for that time. A shorter lease would need more
frequent renewals from every validator.

After the lease expires, peers keep redialing the last verified socket until
the identity leaves the roster. If that address passes to another host, it
receives about 5 KB per second of redials from the mesh. These redials let a
partition heal without operator action.

### Direct and repair messages share one stream

A peer that exceeds either read budget delays its own messages of the other
kind. An honest sender avoids this with its copy of the repair budget, except
once after a restart, when a pass can stall for up to 281 seconds. Separate
streams would remove the stall. One ordered channel keeps the protocol
independent of the transport.

### A newcomer trusts its seeds

A newcomer learns its first sockets from the seeds it is configured with. A
malicious seed can list only the sockets of colluding nodes, and a newcomer
with that one seed then connects only to them. Any roster key can act as a
seed, because the newcomer dials an address and accepts whichever roster
identity answers.

This document deliberately leaves the defence open. It does not require any of
the following.

- A share of roster stake that must have live records before a validator
  counts as joined.
- A configured identity that a seed must present.
- More than one seed.

A validator reports the share of roster stake with a live record, as section 1
describes, and an operator can act on it. Two effects weaken that signal.

- The figure is unreliable while a newcomer's roster is still old.
- A newcomer's first packet to its seed carries no token, and its handshake
  then uses the seed's pool for unknown sources. An attacker that floods the
  seed with such packets, or keeps the pool full, delays joins through that
  seed.

### The accepting side signs first

TLS 1.3 makes the accepting side sign before the dialer proves anything. Each
admitted handshake costs a key exchange and a Falcon signature, whoever sent
it. The
handshake limits in section 6 bound how often this happens and cannot remove
it.

### Anyone can learn which identity uses a socket

The accepting side presents its certificate before the dialer authenticates.
Any host that completes address validation learns the node key behind a Beacon
socket, even though the handshake then fails. Gossip already publishes this
mapping.

## 11. Open issues

The issues below still need a decision, a rule, a value, or a check.

### Attacks without a defence

- **Other service sockets are never verified.** A validator dials and checks
  only the Beacon socket. An identity can point its other services at any
  address, and every validator then sends that service's traffic there. The
  direct message budget lets the target change more than once per second, and
  no limit counts changed records.
- **Limiter state has no size bound.** The handshake limits keep state for
  every validated source, and the block list has no cap and no expiry for its
  doubling. An attacker with a large IPv6 allocation can validate from
  millions of /64 prefixes. Blocks keyed by /64 also do little against one
  /48.
- **Reconnects without a violation are unlimited.** An identity can connect,
  publish, close, and repeat. Each round costs a handshake, and the penalty in
  section 9 applies only after a violation. The redial backoff also has no
  rule for when it resets, so a peer that accepts and closes at once is
  redialed every second.
- **QUIC traffic inside a connection is not counted.** The read budgets count
  stream bytes. An authenticated peer can still send floods of PINGs,
  acknowledgements, key updates, path challenges, or small overlapping stream
  frames. Nothing limits the size of a certificate or a handshake message in
  either direction.
- **Reflected dials can reach other services.** The socket checks refuse only
  another identity's Beacon socket. A hint or a published socket can name
  another service of a validator. ALPN lets that service reject the handshake
  cheaply, but the attempt still uses any handshake budget that the service
  applies before TLS.

### Rules that conflict

- **First publication deadline and read stall.** The accepting side closes a
  connection that delivers no valid publication within 5 seconds. It also
  stops reading while the direct message budget is empty. A peer with large
  records that reconnects several times in two minutes is stalled past the
  deadline and closed.
- **Repair burst and roster size.** A pass starts only if the recipient's
  budget covers all of it. If an IPv6 pass outgrows the 72 KiB burst, for
  example near an epoch boundary, no recipient qualifies and repair stops.

### Left open on purpose

- **Backup binding.** The vote account will record the backup's node key in
  the future. Section 1 leaves the details of that record open, and backups
  cannot be authenticated until it exists.
- **Old checkpoints.** A validator with an old roster has no protection until
  its stake tracking catches up.
- **Seeds.** Section 10 leaves open the defence against a malicious or flooded
  seed.
- **Handshake and packet budgets.** The limits on handshakes, on pending
  connection attempts, and on Initials without a token wait for the benchmark
  in section 6.

### Rules not yet written

- **Violations.** No list says which events count as a protocol violation for
  the reconnect penalty. A missed first publication deadline is one unlisted
  case.
- **Malformed ContactInfo.** Only an invalid count closes the connection.
  Services out of order, duplicate IDs, and a missing Beacon entry have no
  stated action.
- **Unverified records.** No rule says whether other components may use a
  record whose Beacon socket has never verified.
- **Referrer suppression.** The penalty has no duration and no way back.
- **Hints that fail the socket checks.** They are dropped at no cost to the
  referrer and do not count toward its penalty, although no honest referrer
  sends them.
- **Missing return dial.** An outgoing connection whose peer never dials back
  has no timeout.
- **Known sources.** The handshake limits do not say whether a known source
  matches by IP address alone or by address and port.
- **Destination ports.** A dial can target any port, including those of
  well-known UDP services.
- **Falcon in TLS.** The signature scheme code point and the certificate
  encoding for a Falcon key are not chosen.
- **Several vote accounts for one identity.** No rule says which Falcon key
  authenticates a node identity that has more than one vote account.
- **Return token state.** The record of used tokens has no size, and the
  rotation of the token key is not specified.
- **Dial token state.** Nothing bounds the number of prefixes for which a
  validator keeps dial tokens.
- **Changed records and key rotation.** No limit counts how often an identity
  changes its record. The key for Retry tokens has no rotation interval
  either.

### Residual risks of the fixes

- **Bans on shared addresses.** Section 9 describes how an attacker gets a
  validator's address banned.
- **Hint failure budget.** Colluding referrers can keep the budget of 64
  failed hint dials per minute used up and pause hint dialing. Redials and
  dials to published sockets continue.
- **Token replay on the path.** A return token travels unencrypted in the
  first packet. An observer on the path can use it before the peer does, and
  the peer then starts without a token.

### Values chosen without derivation

None of these values follows from a measurement or a calculation.

| Area | Values |
| --- | --- |
| Read budgets | The factor of two on the direct rate and burst, the 256-byte repair rate, the 250-byte sender copy |
| Dials | Socket changes every 5 minutes with a burst of 2, three Initials per dial, 8 + 8 tokens per prefix, two hint tokens per referrer, the redial backoff and its 1-hour cap |
| Repair hints | The window of 16, the 60-second hold, 64 failures per minute, `2 × M` candidates, 8,000 failed sockets |
| Handshakes | Block and ban durations, 65,536 banned sources |
| Connections | The 5-second, 20-second, and 60-second timers, the penalty schedule, 8 KiB per pending attempt |
| Referrers | More than half of the last 32 hints |
| Return tokens | 1-hour lifetime, 30-minute renewal, 128-byte maximum |

### Not yet verified

- **Executable checks.** The example covers publication pacing, lease
  renewal, repair batching, the read budgets, and the sender's budget copy. It
  does not model dials, hints, redials, handshakes, return tokens, or any rule
  in sections 8 and 9.
- **Simulator.** The cold-join times in section 7 ignore the prefix limit, the
  hint dial window, and the sender's budget copy, which makes them too short.
  They also charge a Retry round trip on every return dial, which return
  tokens remove.
- **QUIC stack.** No implementation has been checked against the requirements
  in section 8. Creating a token for a given address and attaching one to a
  dial are new requirements on the stack.
- **Roster near an epoch boundary.** Stake tracking can admit the identities
  of two epochs around a boundary. The roster can then exceed 4,000
  identities, the size that the repair burst and the hint limits assume.
