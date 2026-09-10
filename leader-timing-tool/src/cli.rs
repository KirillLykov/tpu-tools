use {
    clap::Parser,
    solana_commitment_config::CommitmentConfig,
    solana_tpu_tools_common::cli::{LeaderTracker, parse_and_normalize_url},
    std::{
        net::SocketAddr,
        num::{NonZeroU64, NonZeroUsize},
        path::PathBuf,
    },
};

#[derive(Parser)]
#[command(version, about)]
pub struct Cli {
    /// Solana JSON RPC URL or moniker (mainnet-beta, testnet, devnet, localhost).
    #[arg(long = "url", short = 'u', value_parser = parse_and_normalize_url)]
    pub json_rpc_url: String,

    /// Commitment used by the RPC client.
    #[arg(long, default_value = "confirmed")]
    pub commitment_config: CommitmentConfig,

    /// Local address for the scheduler's QUIC endpoint.
    #[arg(long, default_value = "0.0.0.0:0")]
    pub bind: SocketAddr,

    /// Optional validator identity keypair for the QUIC connection.
    #[arg(long)]
    pub staked_identity_file: Option<PathBuf>,

    /// Interval between diagnostic scheduler ticks, in milliseconds.
    #[arg(long, default_value = "25")]
    pub tick_interval_ms: NonZeroU64,

    /// Stop after this many seconds; otherwise run until Ctrl-C.
    #[arg(long)]
    pub duration: Option<NonZeroU64>,

    /// Maximum number of connections to keep open.
    #[arg(long, default_value = "16")]
    pub num_max_open_connections: NonZeroUsize,

    /// Leader selection fanout; connection fanout is this value plus one.
    #[arg(long, default_value = "1", value_parser = clap::value_parser!(u8).range(1..=254))]
    pub send_fanout: u8,

    #[command(subcommand)]
    pub leader_tracker: LeaderTracker,
}
