# Beacon - A Gossip Replacement

[Beacon](docs/gossip-replacement-design.md) is a push-only protocol for validator discovery. The book has three chapters: the [protocol](docs/gossip-replacement-design.md), its [limits](docs/beacon-limits.md), and an [implementation on QUIC](docs/beacon-implementation.md). The Rust simulator measures how long a joining validator takes to learn every Beacon socket and verify every owner's ContactInfo.

## Read the book

With mdBook installed, run `mdbook serve --open` from the repository root. To generate the static book, run `mdbook build` and open `book/index.html`.

## Run the simulator

Run the experiment from the book with Cargo.

```sh
cargo run --release --locked
```

The default mesh has 4,000 IPv4 Beacon sockets, one for each of 2,000 staked nodes and 2,000 backups, including the newcomer. The defaults are one through four bootstrap peers, 250 ms referral ticks, a 100 ms round-trip time (RTT) between all pairs, and zero local processing delay. The simulator runs 10,000 joins per seed count and reports the median time to all sockets, the median time to all verified ContactInfo records, and the 95th percentile to full verification. The default RNG seed is 42.

This example runs 1,000 trials per seed count with a smaller network and a 40 ms RTT.

```sh
cargo run --release --locked -- --validators 1000 --seeds 1,4 --tick-ms 125 --rtt-ms 40 --trials 1000
```

The `--validators` count includes participating backups. Use `--validators 2000` to simulate the mesh with only the staked nodes online. Run `cargo run --release -- --help` for all options.

## Model

The clock starts when the newcomer dials its seed peers. All other nodes know every resident’s IPv4 Beacon socket. Each resident has an independent referral timer phase and chooses one writable peer uniformly per pass. It sends up to 2,729 sockets in node-key order per tick. A pass over 4,000 sockets sends the remaining 1,271 to the same recipient on the next tick. Each message arrives after half an RTT.

Checks run concurrently. Every connection is set up with a QUIC handshake that yields a mutually authenticated channel. For each fresh dial the model charges one RTT for the Retry, one RTT for the Initial and the accepting side's handshake flight, which authenticates the accepting side, and half an RTT for the dialer's handshake flight, which authenticates the dialer and carries its first ContactInfo. The return dial starts on receipt. It presents the return token from that publication, so it skips the validation RTT and takes 1.5 RTT. At the default RTT, the pair completes in 400 ms, all network time. A resident can then advertise the newcomer or select it as a referral destination. [QUIC implementation](docs/beacon-implementation.md#2-quic-implementation)

`--verify-ms` optionally adds a fixed local delay before the first publication in a pair of dials. The newcomer learns a resident's socket as soon as it receives that resident's publication or a referral containing the socket. Verification finishes when both dials complete. To reproduce the earlier experiment with instantaneous referral delivery and a fixed 500 ms check, use `--rtt-ms 0 --verify-ms 500`.

The simulator samples the newcomer's key position and seed peers for each split-pass trial. At verification, a resident can be midway through a pass to an existing peer. It can forward the newcomer's socket on that pass if the key is still ahead of the cursor. The newcomer starts checks as soon as each chunk arrives. Checks already in progress keep their original completion times. The newcomer's hint dials draw on one bucket of `--hint-burst` tokens, 64 by default. A dial takes a token when it starts and returns it when it authenticates its peer, two RTT later. Each token goes to the referrer with the fewest dials in flight, and a socket that several referrers list is dialed for whichever is chosen first. The bucket's capacity shrinks with the share of stake the newcomer has still to verify, down to 2. Dials by residents and dials to seeds take no token. Without an attack every dial succeeds and the bucket's refill plays no part. With `--attack`, a referrer of dead sockets has emptied every validator's bucket and always has another hint queued: its dials keep their tokens, a bucket refills in proportion to the share of stake its validator has not verified, from one token every `--hint-refill-ms` down to one every `--settled-refill-ms`, and each resident waits for its next token before it dials the newcomer. Every resident holds equal stake and the newcomer holds none. The model omits transport loss, bandwidth contention, partitions, and handshake queues.

## Check the repository

```sh
cargo test --locked
cargo run --locked --example cache-pass
mdbook build
mdbook test
```

The executable book example checks publication pacing, lease renewal, IPv4/IPv6 referral batching, and the read budgets.
