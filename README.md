# Gossip Replacement Design

The [protocol](docs/gossip-replacement-design.md) describes the push-only validator directory. The Rust simulator measures how long a joining validator takes to learn every Directory socket and verify every owner's ContactInfo.

## Read the book

With mdBook installed, run `mdbook serve --open` from the repository root. To generate the static book, run `mdbook build` and open `book/index.html`.

## Run the simulator

Run the experiment from the book with Cargo.

```sh
cargo run --release --locked
```

The defaults are 2,000 validators including the newcomer, one through four bootstrap nodes, 250 ms repair ticks, 500 ms verification, and 10,000 independent joins per seed count. The simulator prints median times to all sockets and all verified ContactInfos, plus the 95th percentile to full verification. The default RNG seed is 42. The same seed and ordered list of bootstrap counts reproduce the same results.

This example runs 1,000 trials per seed count with a smaller network and shorter verification delay.

```sh
cargo run --release --locked -- --validators 1000 --seeds 1,4 --tick-ms 125 --verify-ms 250 --trials 1000
```

Use `cargo run --release -- --help` for all options.

## Model

The clock starts when the newcomer dials its configured seeds. All other validators have complete IPv4 directories, so one repair carries every eligible socket. Each resident has an independent repair timer phase and samples one writable peer uniformly per tick. Verification models a successful dial and return ContactInfo exchange in a fixed time, with concurrent checks. A resident becomes eligible to advertise the newcomer and to choose it as a repair destination once that exchange completes.

The simulator schedules a resident's repair sends starting at verification. Earlier sends exchange information the residents already have. A full push to the newcomer starts verification for all remaining sockets. Checks already in progress keep their original completion times. Transport loss, bandwidth contention, partitions and handshake queues are outside this experiment.

## Check the repository

```sh
cargo test --locked
cargo run --locked --example cache-pass
mdbook build
mdbook test
```

The executable book example checks publication pacing, lease renewal, and IPv4/IPv6 repair batching.
