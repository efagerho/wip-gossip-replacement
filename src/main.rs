mod simulation;

use clap::Parser;
use clap::error::ErrorKind;
use rand_mt::Mt64;
use simulation::{Network, experiment};

#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Total Beacon nodes, counting active validators, backups, and the newcomer once each.
    #[arg(long, default_value_t = 4000, value_parser = clap::value_parser!(u16).range(2..=4000))]
    validators: u16,

    /// Comma-separated bootstrap node counts (defaults to 1 through 4, up to the resident count).
    #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u16).range(1..))]
    seeds: Vec<u16>,

    /// Referral period for each validator in milliseconds.
    #[arg(long, default_value_t = 250, value_parser = clap::value_parser!(u32).range(1..))]
    tick_ms: u32,

    /// Symmetric network round-trip time between any two validators in milliseconds.
    #[arg(long, default_value_t = 100)]
    rtt_ms: u32,

    /// Optional local processing delay per peer check in milliseconds, added once across both dials.
    #[arg(long, default_value_t = 0)]
    verify_ms: u32,

    /// Capacity of the newcomer's bucket for hint dials. A dial holds a token until it authenticates its peer.
    #[arg(long, default_value_t = 64, value_parser = clap::value_parser!(u32).range(1..))]
    hint_burst: u32,

    /// Time for the bucket for hint dials to gain one token while its validator has verified no stake, in milliseconds. It matters only with --attack.
    #[arg(long, default_value_t = 1000, value_parser = clap::value_parser!(u32).range(1..))]
    hint_refill_ms: u32,

    /// Longest time for a bucket for hint dials to gain one token, in milliseconds. A settled validator refills at this rate.
    #[arg(long, default_value_t = 60000, value_parser = clap::value_parser!(u32).range(1..))]
    settled_refill_ms: u32,

    /// A referrer of dead sockets keeps every validator's bucket for hint dials empty.
    #[arg(long)]
    attack: bool,

    /// Independent joins to simulate per bootstrap node count.
    #[arg(long, default_value_t = 10_000, value_parser = clap::value_parser!(u32).range(1..))]
    trials: u32,

    /// Seed for the experiment's pseudorandom number generator.
    #[arg(long, default_value_t = 42)]
    rng_seed: u64,
}

fn main() {
    let args = Args::parse();
    let residents = args.validators - 1;
    let seeds = if args.seeds.is_empty() {
        (1..=4.min(residents)).collect()
    } else {
        args.seeds
    };
    if seeds.iter().any(|&count| count > residents) {
        clap::Error::raw(
            ErrorKind::ValueValidation,
            format!("--seeds must contain counts from 1 through {residents} for this network\n"),
        )
        .exit();
    }
    let network = Network {
        validators: usize::from(args.validators),
        tick_ms: args.tick_ms,
        rtt_ms: args.rtt_ms,
        verification_ms: args.verify_ms,
        hint_burst: args.hint_burst as usize,
        hint_refill_ms: args.hint_refill_ms,
        settled_refill_ms: args.settled_refill_ms,
        attack: args.attack,
    };
    let mut rng = Mt64::new(args.rng_seed);
    println!(
        "{} Beacon sockets, {} ms ticks, {} ms RTT, {} ms local processing per check, hint burst {}, hint refill {} ms to {} ms, attack {}, {} trials per seed count, RNG seed {}\n",
        args.validators,
        args.tick_ms,
        args.rtt_ms,
        args.verify_ms,
        args.hint_burst,
        args.hint_refill_ms,
        args.settled_refill_ms,
        args.attack,
        args.trials,
        args.rng_seed
    );
    println!(
        "| Seeds | Median to all sockets | Median to all verified ContactInfos | 95th percentile to all verified |"
    );
    println!("| ---: | ---: | ---: | ---: |");
    for count in seeds {
        let stats = experiment(&network, usize::from(count), args.trials, &mut rng);
        println!(
            "| {count} | {:.2} s | {:.2} s | {:.2} s |",
            stats.median_sockets_s, stats.median_verified_s, stats.p95_verified_s
        );
    }
}
