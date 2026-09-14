//! A thin driver for the timing diagnostics inside `solana-tpu-client-next`.
mod cli;

use {
    async_trait::async_trait,
    clap::Parser,
    cli::Cli,
    solana_cli_config::ConfigInput,
    solana_keypair::Keypair,
    solana_rpc_client::nonblocking::rpc_client::RpcClient,
    solana_signer::EncodableKey,
    solana_tpu_client_next::{
        ConnectionWorkersScheduler, ConnectionWorkersSchedulerError, WireTransaction,
        connection_workers_scheduler::{
            BindTarget, ConnectionWorkersSchedulerConfig, Fanout, StakeIdentity, WorkersBroadcaster,
        },
        node_address_service::LeaderTpuCacheServiceConfig,
        workers_cache::WorkersCache,
    },
    solana_tpu_tools_common::leader_updater::{LeaderUpdaterFactory, create_leader_updater},
    std::{error::Error, io, net::SocketAddr, sync::Arc, time::Duration},
    tokio::{
        sync::{mpsc, watch},
        time::{MissedTickBehavior, interval, sleep},
    },
    tokio_util::sync::CancellationToken,
};

/// Never enqueue diagnostic messages into connection workers, including empty payloads.
struct DiscardBroadcaster;

#[async_trait]
impl WorkersBroadcaster for DiscardBroadcaster {
    async fn send_to_workers(
        &self,
        _workers: &mut WorkersCache,
        _leaders: &[SocketAddr],
        _transaction: WireTransaction,
    ) -> Result<(), ConnectionWorkersSchedulerError> {
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();
    agave_logger::setup_with_default("info,solana_tpu_client_next::leader_timing=info");

    let connect_fanout = cli.send_fanout.saturating_add(1);
    if cli.num_max_open_connections.get() < usize::from(connect_fanout) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--num-max-open-connections must be at least --send-fanout + 1",
        )
        .into());
    }
    let identity = cli
        .staked_identity_file
        .as_ref()
        .map(Keypair::read_from_file)
        .transpose()?;
    let scheduler_config = ConnectionWorkersSchedulerConfig {
        bind: BindTarget::Address(cli.bind),
        stake_identity: identity.as_ref().map(StakeIdentity::new),
        num_connections: cli.num_max_open_connections,
        worker_channel_size: 1,
        max_reconnect_attempts: 5,
        leaders_fanout: Fanout {
            send: usize::from(cli.send_fanout),
            connect: usize::from(connect_fanout),
        },
        override_initial_congestion_window: None,
        skip_current_leader_if_late: true,
        slot_update_latency: 5,
    };
    let (_, websocket_url) =
        ConfigInput::compute_websocket_url_setting("", "", &cli.json_rpc_url, "");
    let rpc_client = Arc::new(RpcClient::new_with_commitment(
        cli.json_rpc_url,
        cli.commitment_config,
    ));
    let cancel = CancellationToken::new();
    let factory = create_leader_updater(
        rpc_client,
        cli.leader_tracker,
        LeaderTpuCacheServiceConfig {
            lookahead_leaders: connect_fanout.max(4),
            refresh_nodes_info_every: Duration::from_secs(30),
            max_consecutive_failures: 5,
        },
        websocket_url,
        cancel.child_token(),
    )
    .await?;

    let result = run_scheduler(
        &factory,
        scheduler_config,
        Duration::from_millis(cli.tick_interval_ms.get()),
        cli.duration
            .map(|seconds| Duration::from_secs(seconds.get())),
        cancel.clone(),
    )
    .await;
    cancel.cancel();
    let shutdown_result = factory.shutdown().await;
    result?;
    shutdown_result?;
    Ok(())
}

async fn run_scheduler(
    factory: &LeaderUpdaterFactory,
    config: ConnectionWorkersSchedulerConfig,
    tick_interval: Duration,
    duration: Option<Duration>,
    cancel: CancellationToken,
) -> Result<(), Box<dyn Error>> {
    let updater = factory.create_updater().await?;
    let (sender, receiver) = mpsc::channel(1);
    let (_, identity_receiver) = watch::channel(None);
    let scheduler =
        ConnectionWorkersScheduler::new(updater, receiver, identity_receiver, cancel.clone());
    let scheduler_run = scheduler.run_with_broadcaster(config, Box::new(DiscardBroadcaster));
    tokio::pin!(scheduler_run);

    tokio::select! {
        result = &mut scheduler_run => {
            result?;
        }
        result = drive_ticks(sender, tick_interval, duration) => {
            cancel.cancel();
            let scheduler_result = scheduler_run.await;
            result?;
            scheduler_result?;
        }
    }
    Ok(())
}

async fn drive_ticks(
    sender: mpsc::Sender<WireTransaction>,
    tick_interval: Duration,
    duration: Option<Duration>,
) -> io::Result<()> {
    let mut ticks = interval(tick_interval);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let stop = async {
        let duration_elapsed = async {
            match duration {
                Some(duration) => sleep(duration).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            () = duration_elapsed => Ok(()),
        }
    };
    tokio::pin!(stop);

    loop {
        tokio::select! {
            biased;
            result = &mut stop => return result,
            _ = ticks.tick() => {
                // Each message triggers real leader selection, then the broadcaster discards it.
                // Skip ticks when busy so they cannot form an unbounded backlog.
                match sender.try_send(WireTransaction::new()) {
                    Ok(()) | Err(mpsc::error::TrySendError::Full(_)) => {}
                    Err(mpsc::error::TrySendError::Closed(_)) => return Ok(()),
                }
            }
        }
    }
}
