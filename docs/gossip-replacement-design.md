# Gossip Replacement Design

The proposed directory uses two push messages. A **publication** carries the
dialer's own ContactInfo over mutually authenticated QUIC. **Repair** carries
Directory listening sockets a peer can dial to discover other validators.
Each validator keeps one live ContactInfo per known staked identity.

## 1. Building and maintaining the validator mesh

Load the latest verified stake roster (up to 2,000 identities) from the ledger
or a trusted checkpoint. On restart, use this cluster's saved sockets as dial
hints until their owners republish. If the directory is empty, dial one or
more configured staked seeds. Seeds follow the same protocol as other validators.

Validators use local timers and the last verified roster while Alpenglow is
stalled. When the roster changes, drop ineligible records and connections and
dial newly eligible peers with known addresses.

### One outgoing and one incoming connection per peer

A dials B and sends its own ContactInfo as the first message. B dials A's
advertised Directory socket to send its own ContactInfo. Reuse an existing
connection to the same peer and socket. Both connections stay open, and each
validator pushes on the connection it dialed. In a full mesh of 2,000
validators, each maintains **3,998 connections** (1,999 outgoing and 1,999
incoming).

![Validator A opens a connection to validator B and sends its ContactInfo in the first packet. B independently dials A to send its own ContactInfo.](images/replacement-join.svg)

### Connection lifecycle

Use QUIC v1 with Retry, mutual TLS 1.3 and ALPN `solana-directory/1/<cluster>`.
Encode `<cluster>` as the lowercase hex of the 32-byte genesis hash followed
by the 32-byte network domain. Disable early data, resumption and migration.
Before address validation, cap bytes sent at bytes received. Both endpoints
require a cheap, replay-resistant return-path check before public-key work.
Bound concurrent handshakes and stagger retries.

Each peer proves possession of the Ed25519 node key in its TLS certificate
with `CertificateVerify`. A separate signer can construct the client or server
input from the transcript hash. Before accepting directory messages, check
the negotiated ALPN against the configured cluster and the peer's key against
the stake roster. For a known peer or pinned seed, also require the expected
key. During rollout, validators can publish on both listeners and verify each
protocol independently.

Each validator uses its local monotonic clock.

| Timer | When it fires | Action |
| --- | --- | --- |
| Directory send tick | Every 250 ms | Queue due publications for up to 250 peers and at most one repair message. |
| Handshake deadline | 5 s after admission starts | Release resources held by an incomplete handshake. |
| QUIC keepalive | After 30 s of inactivity on an outgoing connection | Send a PING. Stagger probes across peers. An ACK confirms the current path. |
| QUIC idle timeout | After 90 s idle at either endpoint | Close the connection. Stop advertising a socket whose verified path is down. Keep its live ContactInfo for redial. [QUIC idle timeout](https://www.rfc-editor.org/rfc/rfc9000.html#section-10.1) |
| ContactInfo renewal | Every 2 min per outgoing peer | Resend the owner's current ContactInfo, even when its contents are identical. |
| ContactInfo lease | 15 min after the last valid publication received from the owner | Remove the entry from lookup, dialing and repair. Only a valid owner publication resets the timer. A later socket hint can trigger a new check. |

If a peer publishes a new Directory socket, keep the working connection
while verifying the new socket against the owner's identity. Advertise the
new socket once verified.

### Directory messages

The dialer writes consecutive wincode-encoded `DirectoryMessage` values to
one ordered QUIC stream. The tag selects the payload, and its schema tells
the receiver where the next message begins.

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
#[wincode(tag_encoding = "u8")]
enum DirectoryMessage {
    #[wincode(tag = 1)]
    Publication(ContactInfo),
    #[wincode(tag = 2)]
    Repair(Repair),
}
```

Decode one value at a time with a **16 KiB limit per message**, including the
tag. A stream read can contain part of a message or several messages. Check
counts before allocating or scheduling work. Close the connection on an
unknown tag, wrong direction, invalid count, oversized message or stream
ending mid-message. [wincode reader API](https://docs.rs/wincode/0.6.3/wincode/config/fn.deserialize_from.html)

Limit reads to **64 KiB/s per authenticated peer with a 16 KiB burst**. Charge
all bytes, including duplicates and invalid messages, across connections and
reconnects. Pause reads when credit runs out. Bound reads and verification
per peer and across the validator.

## 2. Broadcasting ContactInfos

### Sending ContactInfos

Send the current ContactInfo first on each new outgoing connection and resend
it to each peer every **two minutes**. Reuse the encoded bytes until the
contents change, then queue the updated ContactInfo for all dialed peers.
Send to at most 250 peers per 250 ms directory tick. With all 1,999 peers
writable, eight ticks queue a full broadcast within **two seconds**.

![A publishes its new port to B and C. B later pushes A's Directory socket to D so D can connect to A.](images/replacement-propagation.svg)

Repair lets other validators discover the owner's Directory socket and
connect to receive its ContactInfo.

### Receiving ContactInfos

1. Decode the service list as `ContactInfo`. Use the staked node key
   authenticated by the incoming QUIC connection as the directory entry's key.
2. Require 1–32 services in strictly increasing ID order, starting with
   Directory (ID 0). Validate each socket.
3. Apply valid publications in stream order on the owner's active incoming
   connection. Discard pending updates from a superseded connection. Store
   the record and reset its lease to 15 minutes from receipt, even for an
   identical record. Check reachability for a new or changed Directory socket.

![A valid publication from A renews the receiver's local ContactInfo lease.](images/replacement-caches.svg)

### Wire format

The schemas use wincode's default fixed-width, little-endian integer encoding.
IP addresses use their standard octet order. [wincode configuration](https://docs.rs/wincode/0.6.3/wincode/config/struct.Configuration.html)

```rust,ignore
use wincode::{containers, len::UseIntLen, SchemaRead, SchemaWrite};

#[derive(SchemaWrite, SchemaRead)]
struct ContactInfo {
    #[wincode(with = "containers::Vec<_, UseIntLen<u8>>")]
    services: Vec<Service>,
}
```

### Service endpoints

List 1–32 services in strictly increasing ID order, starting with Directory
(ID 0). Other service IDs remain unspecified.

```rust,ignore
use std::net::{SocketAddrV4, SocketAddrV6};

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

## 3. Pushing verified Directory sockets

### One recipient at a time

On each **250 ms** local tick, queue at most **one repair message**. Discard
missed ticks. At the start of a pass, choose one recipient uniformly at random
from authenticated, writable outgoing connections. Skip the tick if none are
available. Peers cannot request repair or gain priority by sending hints.

Walk the directory in validator-key order. Include the sender's own Directory
socket and at most one socket per other staked validator. A peer's socket is
eligible only while a working authenticated outbound path and a live
ContactInfo from its owner both identify that socket.

Fill each message within the size limit and the recipient's remaining byte
credit. Advance the cursor only after queuing the message. Continue with the
same recipient on subsequent ticks until the pass ends, then choose again.
If the recipient disconnects or its path blocks, abandon the pass and sample
again on a later tick.

### Repair payload

```rust,ignore
#[derive(SchemaWrite, SchemaRead)]
struct Repair {
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv4: Vec<SocketAddrV4>,
    #[wincode(with = "containers::Vec<_, UseIntLen<u16>>")]
    ipv6: Vec<SocketAddrV6>,
}
```

Either address list may be empty. Together they hold at most 2,000 sockets.
With full credit, a 2,000-socket directory fits in one message with up to
364 IPv6 sockets (16,373 bytes). A 365th IPv6 socket in place of an IPv4
socket raises the size to 16,385 bytes, one byte over the limit.
An all-IPv6 pass sends 909 sockets on each of the first two ticks and 182
on the third, for **36,015 bytes** in total.

### From hint to verified peer

1. **B refers a socket to A.** A attributes it to B's authenticated connection.
   Require a nonzero port and an address allowed by cluster policy. Skip A's
   own socket and any already verified, queued, in flight or in backoff.
2. **A dials the socket.** A checks the return path, authenticates C as a
   staked validator in the cluster and sends A's ContactInfo first.
3. **C connects back.** After validating A's publication, C dials A's
   advertised Directory socket and sends its own ContactInfo. A can forward
   the socket once the return connection authenticates the same node key and
   the live ContactInfo lists the Directory socket A dialed. The inbound
   connection's source port is unsuitable as a hint.

Coalesce hints by socket and back off failed dials. Bound queued candidates,
concurrent checks and retries per referring identity and across the validator.
Repeated unusable hints can reduce the referrer's local dial budget or
temporarily suppress its hints. Timeouts can also reflect a partition.
Apply penalties only to processing hints from that referrer.

<details>
<summary>Example of forwarding a peer's socket after verification</summary>

```rust
{{#rustdoc_include checks/cache-pass.rs:example}}
```

</details>

## 4. Traffic per validator

### Encoded message sizes

The **16,384-byte limit** applies to one wincode `DirectoryMessage`,
including its one-byte tag. QUIC can split a message across UDP datagrams or
carry parts of several messages together. On-wire packet sizes also depend
on the path MTU and transport headers.

| Message contents | Payload bytes | Complete message bytes |
| --- | ---: | ---: |
| Publication, one IPv4 Directory service | 9 | 10 |
| Publication, one IPv6 Directory service | 21 | 22 |
| Publication, two IPv4 services | 17 | **18** |
| Publication, one IPv4 and one IPv6 service | 29 | 30 |
| Publication, two IPv6 services | 41 | 42 |
| Publication, 32 IPv4 services (IPv4-only maximum) | 257 | **258** |
| Publication, 32 IPv6 services (maximum) | 641 | **642** |
| Repair, 2,000 IPv4 sockets | 12,004 | **12,005** |
| Repair, 909 IPv6 sockets | 16,366 | 16,367 |
| Repair, 2 IPv4 and 909 IPv6 sockets (largest valid message) | 16,378 | **16,379** |

For `v4` IPv4 entries and `v6` IPv6 entries, a complete publication takes
`2 + 8 × v4 + 20 × v6` bytes. A complete repair takes
`5 + 6 × v4 + 18 × v6` bytes.

### Steady state

Assume 2,000 validators with two IPv4 services each, including Directory.
Each validator sends four full-directory repairs per second.

| Per-validator traffic | Outbound | Inbound |
| --- | --- | --- |
| Two-minute ContactInfo renewal | 35,982 bytes / 120 s = **299.85 bytes/s** or **2.4 kbit/s** | Same when all peers renew |
| Socket repair | 4 × 12,005 = **48,020 bytes/s** or **384.2 kbit/s** | Same on average |
| One local endpoint change | **35,982 bytes** across 1,999 peers | **18 bytes** per receiving peer |
| All connections idle | **≈67 PINGs/s** on outgoing and **≈67 ACKs/s** on incoming connections | **≈67 of each per second** |

With stable endpoints, publication and repair average **48,319.85 bytes/s**
(**0.387 Mbit/s**) each way per validator.
These application rates exclude headers, keepalives, reachability checks,
handshakes and retransmissions. The idle row assumes one ACK per PING.

A tick with 250 publications and one full repair sends **16,505 bytes** in
the two-service IPv4 example.

### Maximum outbound traffic per validator

At four ticks per second, each tick can send up to 250 publications of 32
services each and one repair. Using the largest valid messages for each
address-family case gives these application traffic bounds.

| Address families | Bytes per tick (publications + repair) | Bytes/s | Approx. Mbit/s |
| --- | ---: | ---: | ---: |
| IPv4 only | 250 × 258 + 12,005 = **76,505** | 306,020 | **2.45** |
| IPv4 and IPv6 allowed | 250 × 642 + 16,379 = **176,879** | 707,516 | **5.66** |

Share 16 KiB of credit per peer per tick across both connections and pace
total wire egress, including headers, handshakes and retransmissions, under
**16 Mbit/s**.

### Restart and cold discovery

A full rejoin takes 1,999 handshakes in each direction and exchanges
**35,982 bytes** of first publications each way (71,964 bytes in total).
If one successful client and one successful server handshake together cost
the restarting validator *H* outbound bytes including Retry, successful
handshakes account for **1,999 × H** of egress. Each KiB of *H* adds
**2,046,976 bytes** (2.05 MB). Count failed attempts separately.

A newcomer can learn every IPv4 socket from one fully connected peer's repair
message. It still needs a verified ContactInfo from each owner.

### Simulated time to a full directory

Start the clock when the newcomer dials its seeds. The other 1,999 validators
are healthy and have complete IPv4 directories. Each chooses one recipient
uniformly at random per 250 ms tick. Validators start their timers at
independently sampled offsets within that interval. The experiment assumes
a symmetric **100 ms RTT** between every pair. A repair takes **50 ms** to arrive.

Seed connections and subsequent socket checks run concurrently. For each fresh
dial the model allows one RTT for Retry, one RTT for the handshake, and half an
RTT for the first ContactInfo to arrive. The dial and return dial together take
**500 ms**, with zero local processing delay. After that exchange a resident
can forward the newcomer's socket or choose it as a repair recipient.
Handshake limits, failures and backoff can extend these times.

| Seeds contacted at startup | Median to all sockets | Median to all verified ContactInfos | 95th percentile to all verified |
| ---: | ---: | ---: | ---: |
| 1 | 4.89 s | 5.39 s | 6.51 s |
| 2 | 4.48 s | 4.98 s | 6.09 s |
| 3 | 4.21 s | 4.71 s | 5.85 s |
| 4 | 4.05 s | 4.55 s | 5.67 s |

Each row covers 10,000 simulated joins. Run `cargo run --release --locked`
from the repository root to reproduce the table.
