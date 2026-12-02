# Gossip Replacement Design

The [protocol](docs/gossip-replacement-design.md) describes the push-only validator directory. The Rust simulator measures how long a joining validator takes to learn every Directory socket and verify every owner's ContactInfo.

## Read the book

With mdBook installed, run `mdbook serve --open` from the repository root. To generate the static book, run `mdbook build` and open `book/index.html`.

## Run the simulator

Run the experiment from the book with Cargo.

```sh
cargo run --release --locked
```

The defaults are 2,000 validators including the newcomer, one through four bootstrap nodes, 250 ms repair ticks, a 100 ms round-trip time (RTT) between all pairs, and zero local processing delay. The simulator runs 10,000 joins per seed count and reports the median time to all sockets, the median time to all verified ContactInfos, and the 95th percentile to full verification. The default RNG seed is 42.

This example runs 1,000 trials per seed count with a smaller network and a 40 ms RTT.

```sh
cargo run --release --locked -- --validators 1000 --seeds 1,4 --tick-ms 125 --rtt-ms 40 --trials 1000
```

Use `cargo run --release -- --help` for all options.

## Model

The clock starts when the newcomer dials its configured seeds. All other validators have complete IPv4 directories, so one repair carries every eligible socket. Each resident has an independent repair timer phase and samples one writable peer uniformly per tick. A repair on an established connection arrives after half an RTT.

Checks run concurrently. For each fresh dial the model charges one RTT for QUIC Retry, one RTT for the TLS handshake, and half an RTT to deliver the dialer's first ContactInfo. The return dial starts on receipt and takes the same time. At the default RTT, the pair completes in 500 ms, all network time. A resident can then advertise the newcomer or select it as a repair destination. [QUIC Retry exchange](https://www.rfc-editor.org/rfc/rfc9000.html#section-8.1.2), [QUIC and TLS handshake](https://www.rfc-editor.org/rfc/rfc9001.html#section-4.1)

`--verify-ms` optionally adds a fixed local delay before the first publication in a pair of dials. The newcomer learns a resident's socket as soon as it receives that resident's publication or a repair containing the socket. Verification finishes when both dials complete. To reproduce the earlier experiment with instantaneous repair delivery and a fixed 500 ms check, use `--rtt-ms 0 --verify-ms 500`.

The simulator schedules a resident's repair sends starting at verification. Earlier sends exchange information the residents already have. A full push to the newcomer starts verification for all remaining sockets. Checks already in progress keep their original completion times. Transport loss, bandwidth contention, partitions and handshake queues are outside this experiment.

## Check the repository

```sh
cargo test --locked
cargo run --locked --example cache-pass
mdbook build
mdbook test
```

The executable book example checks publication pacing, lease renewal, and IPv4/IPv6 repair batching.
