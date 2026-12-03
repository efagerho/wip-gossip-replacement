# Beacon, a replacement for gossip

We propose **Beacon**, a protocol in which nodes push updates on their own
timers. This limits how much work a malicious peer can trigger. Each node sends
its own ContactInfo record directly to every other node on the network. The
mutually authenticated channel identifies the sender, so the record needs no
separate signature.

Beacon uses two message types.

1. A **publication** carries the dialer's ContactInfo record over a mutually authenticated channel.
2. A **repair** message carries socket addresses a peer can dial to discover other validators.

Each validator keeps a live ContactInfo record for every known staked identity.
If that identity has a backup, the validator keeps a separate record for it.

## 1. Building and maintaining the validator mesh

Only staked nodes and their backups participate in Beacon.
A validator loads the latest verified stake roster from the ledger or a trusted
checkpoint. To join the network, a validator needs the address of just one
participant.

When the stake roster changes, the validator drops connections to nodes and
backups that are no longer eligible.

### Connections

A dials B and opens a reliable, ordered channel. Each peer authenticates the
other's node key and verifies that both belong to the same cluster. Any transport
that provides these guarantees can carry Beacon. A sends its own
ContactInfo in the first message. After receiving it, B dials A back, opens a
second authenticated channel, and sends its own ContactInfo. Both connections
stay open. In a full mesh of 4,000 nodes (2,000 staked nodes and 2,000 backups),
each validator maintains 7,998 connections.

![Validator A opens an authenticated channel to B and sends its ContactInfo first. B dials A to send its own ContactInfo.](images/beacon-join.svg)

### Proposed transport

The proposed transport uses QUIC v1 with Retry, mutual TLS 1.3, and the ALPN
identifier `solana-beacon/1/<cluster>`. To form `<cluster>`, concatenate the
32-byte genesis hash and the 32-byte network domain in that order, then encode
the result in lowercase hexadecimal. The dialer sends all Beacon messages on
one stream. Keepalive probes use PING frames and their
ACKs. Disable early data, resumption, and migration. [Address validation](https://www.rfc-editor.org/rfc/rfc9000.html#section-8.1.2) · [Idle timeout](https://www.rfc-editor.org/rfc/rfc9000.html#section-10.1)

Each peer proves possession of the Ed25519 node key in its TLS certificate
with `CertificateVerify`. This authentication mechanism must eventually be
replaced with a post-quantum mechanism. [Handshake](https://www.rfc-editor.org/rfc/rfc9001.html#section-4.1)

### Connection lifecycle

On an incoming connection, the validator verifies the return path before
performing expensive cryptographic operations or allocating buffers. With QUIC,
the validator uses Retry tokens for this check. Return-path validation protects
against address spoofing and lets the validator rate-limit handshake operations
by source IP address. It adds a round trip to connection setup.

Each validator uses its local monotonic clock.

| Timer | When it fires | Action |
| --- | --- | --- |
| Beacon send tick | Every 250 ms | Queue due publications for up to 250 peers and at most one repair message. |
| Handshake deadline | 5 s after admission starts | Release resources held by an incomplete handshake. |
| ContactInfo renewal | Every 2 min for each outgoing peer | Resend the owner's current ContactInfo, even if it has not changed. |
| ContactInfo lease | 15 min after the last valid publication from the owner | Remove the entry from lookup, dialing, and repair. Only a valid publication from the owner resets the timer. A later socket hint can trigger a new check. |

If a verified path goes down, stop advertising its socket and keep the peer's
live ContactInfo for redialing. If a peer publishes a new Beacon socket, keep the
working connection while verifying the new socket against the owner's identity.
Advertise the new socket once verification succeeds.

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
}
```

Decode one value at a time with a **16 KiB limit per message**, including the
tag. Close the connection if a message has an unknown tag or an invalid count,
arrives in the wrong direction, or exceeds the size limit. Also close the
connection if the channel ends mid-message. [wincode reader API](https://docs.rs/wincode/0.6.3/wincode/config/fn.deserialize_from.html)

Limit reads to **64 KiB/s per authenticated peer with a 16 KiB burst**. Count
every byte toward that peer's limit across connections and reconnects, including
bytes from duplicate or invalid messages.

## 2. Broadcasting ContactInfo records

### Sending ContactInfo records

A validator sends its ContactInfo when it opens a connection to a peer and
refreshes the record every **two minutes**. A validator can send up to 250
publications per 250 ms Beacon tick. With all connections writable, the validator
can queue a refresh for all 1,999 peers in **8 ticks (2 seconds)**, or all
3,999 peers in **16 ticks (4 seconds)** when every staked node has a backup.

![A refreshes its ContactInfo with B and C. B later pushes A's Beacon socket to D so D can connect to A.](images/beacon-propagation.svg)

Repair lets other validators discover the owner's Beacon socket. When a
validator connects to that socket, the two peers exchange ContactInfo records.

### Receiving ContactInfo records

If the receiving validator has never dialed the publisher, it validates the
ContactInfo record before dialing the advertised Beacon address.

If the validator has already dialed the publisher, it compares the advertised
Beacon address with the address it dialed. If they differ, it dials the new
address and closes the old connection once the attempt succeeds or fails.

![The receiver keeps separate ContactInfo records for 2,000 staked nodes and up to 2,000 backups. A valid publication renews only the publisher's 15-minute lease.](images/beacon-caches.svg)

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

## 3. Repair

### Repair messages

Repair messages group socket addresses by IP version. Each entry contains an
IP address and a port.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct Repair {
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv4: Vec<SocketAddrV4>,
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv6: Vec<SocketAddrV6>,
}
```

A 16 KiB repair message holds up to 2,729 IPv4 sockets. A full pass over
2,000 eligible IPv4 sockets therefore takes one message. With 4,000 eligible
IPv4 sockets, it takes two.

### Encoded message sizes

The **16,384-byte limit** applies to one wincode `BeaconMessage`,
including its one-byte tag. A message can span several network packets, and a
packet can carry parts of several messages. Packet sizes depend on the path MTU
and transport headers.

| Message | Address family | Maximum contents | Payload bytes | Complete message bytes |
| --- | --- | ---: | ---: | ---: |
| Publication (ContactInfo) | IPv4 only | 32 services | 257 | 258 |
| Publication (ContactInfo) | IPv6 only | 32 services | 641 | 642 |
| Repair | IPv4 only | 2,729 sockets | 16,378 | 16,379 |
| Repair | IPv6 only | 909 sockets | 16,366 | 16,367 |

For `v4` IPv4 entries and `v6` IPv6 entries, a complete publication takes
`2 + 8 × v4 + 20 × v6` bytes. A complete repair message takes
`5 + 6 × v4 + 18 × v6` bytes.

### Beacon tick

On each **250 ms** tick, queue at most **one repair message**.

At the start of a repair pass, choose an authenticated, writable outgoing
connection uniformly at random. Skip the tick if none are available.

Walk the Beacon peer list in node-key order. Include the sender's own
Beacon socket and at most one socket for each other participating node,
including each backup under its own key. A peer's socket
is eligible only while both a working, authenticated outgoing connection and
the owner's live ContactInfo record identify that socket.

Send to the same recipient on subsequent ticks until the pass ends. Then
choose a recipient for the next pass.

### From hint to verified peer

1. **B sends A a socket hint.** A attributes the hint to B's authenticated connection.
2. **A dials the socket.** A checks the return path, authenticates C as a
   staked validator in the cluster, and sends its own ContactInfo first.
3. **C connects back.** After validating A's publication, C dials A's
   advertised Beacon socket and sends its own ContactInfo.

A can forward the socket once the return connection authenticates the same node
key and the live ContactInfo lists the Beacon socket A dialed.

Coalesce hints by socket and back off before retrying a failed dial. Limit
queued candidates, concurrent checks, and retries both per referring identity
and across the validator as a whole. If a referrer repeatedly sends unusable
hints, the validator can reduce its local dial budget for that referrer or
temporarily suppress the referrer's hints. Timeouts can also indicate a network
partition. Apply any penalty only to the processing of hints from that referrer.

<details>
<summary>Example of forwarding a peer's socket after verification</summary>

```rust
{{#rustdoc_include checks/cache-pass.rs:example}}
```

</details>

## 4. Traffic per validator

### Average per second

In the 4,000-node mesh, validators advertise four IPv4 services on average.
Each node sends its ContactInfo to its 3,999 peers every 120 seconds. A repair
pass sends all 4,000 Beacon sockets in two messages on consecutive 250 ms
ticks, so each node sends two complete passes per second.

| Message | Bytes per message | Messages per second | Bytes sent per second |
| --- | ---: | ---: | ---: |
| ContactInfo renewal, four IPv4 services | 2 + 4 × 8 = 34 | 3,999 / 120 | 1,133.05 |
| First repair message, 2,729 IPv4 sockets | 5 + 2,729 × 6 = 16,379 | 2 | 32,758 |
| Second repair message, 1,271 IPv4 sockets | 5 + 1,271 × 6 = 7,631 | 2 | 15,262 |
| **Total** | | | **49,153.05** |

### Maximum per tick

On the busiest tick, the sender transmits 250 publications with 32 IPv6
services each and one maximum-size repair message.

| Message | Bytes per message | Messages per tick | Bytes sent per tick |
| --- | ---: | ---: | ---: |
| ContactInfo publication, 32 IPv6 services | 2 + 32 × 20 = 642 | 250 | 160,500 |
| Repair, 909 IPv6 sockets and 2 IPv4 sockets | 5 + 909 × 18 + 2 × 6 = 16,379 | 1 | 16,379 |
| **Total** | | | **176,879** |

## 5. Cold discovery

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
