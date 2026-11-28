mod commission;
mod device;
mod home_import;
mod monitor;
mod project;
mod store;
mod telegram;
mod tunnel;
mod web;

use std::{
    future::pending,
    io::{self, Write},
    net::SocketAddr,
    num::NonZeroU64,
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use monitor::{Connection, Decoder, Event, parse_individual_address};
use project::Project;
use tokio::sync::{mpsc, watch};

#[derive(Parser)]
#[command(
    version,
    about = "Lokale KNX-Projektverwaltung und lesender Telegrammmonitor"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Neues YAML-Projekt anlegen.
    Init {
        #[arg(default_value = "project.yaml")]
        project: PathBuf,
        #[arg(long, default_value = "KNX-Projekt")]
        name: String,
    },
    /// Projektdatei prüfen.
    Validate {
        #[arg(default_value = "project.yaml")]
        project: PathBuf,
    },
    /// Home-Assistant-KNX-Konfiguration und Busbeobachtungen als natives Projekt importieren.
    ImportHome {
        #[arg(default_value = "zuhause.yaml")]
        project: PathBuf,
        #[arg(long, default_value = "Zuhause")]
        name: String,
        #[arg(long)]
        ha_knx: PathBuf,
        #[arg(long)]
        areas: Option<PathBuf>,
        #[arg(long)]
        ha_context: Option<PathBuf>,
        #[arg(long)]
        bus: Option<PathBuf>,
    },
    /// Den Gerätedeskriptor eines einzelnen KNX-Teilnehmers aktiv lesen.
    DeviceInfo {
        #[arg(value_name = "GERÄTEADRESSE")]
        address: String,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Die Individualadresse eines exakt per Seriennummer identifizierten Geräts planen oder setzen.
    ProgramAddress {
        #[arg(long)]
        serial: String,
        #[arg(long)]
        current: String,
        #[arg(long)]
        to: String,
        /// Den geprüften Plan auf der Anlage ausführen.
        #[arg(long, requires_all = ["gateway", "tunnel_address", "target_verified_free"])]
        apply: bool,
        /// Die Zieladresse wurde für die betroffene Linie als frei überprüft.
        #[arg(long, requires = "apply")]
        target_verified_free: bool,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// KNX-Telegramme passiv empfangen und im Terminal anzeigen.
    Monitor {
        #[command(flatten)]
        connection: ConnectionArgs,
        #[arg(long)]
        project: Option<PathBuf>,
        /// Empfang nach dieser Anzahl Sekunden beenden.
        #[arg(long, value_name = "SEKUNDEN")]
        duration: Option<NonZeroU64>,
        /// Ein JSON-Objekt pro Ereignis ausgeben.
        #[arg(long)]
        json: bool,
    },
    /// Projekt und optionalen Live-Monitor im lokalen Browser öffnen.
    Serve {
        #[arg(default_value = "project.yaml")]
        project: PathBuf,
        #[arg(long, default_value = "127.0.0.1:8787")]
        listen: SocketAddr,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
}

#[derive(Args)]
struct ConnectionArgs {
    /// KNXnet/IP-Gateway als IPv4-Adresse mit Port.
    #[arg(long, requires = "tunnel_address", value_name = "IP:PORT")]
    gateway: Option<SocketAddr>,
    /// Eigene, freie Individualadresse des Tunnels.
    #[arg(long, requires = "gateway", value_name = "BEREICH.LINIE.TEILNEHMER")]
    tunnel_address: Option<String>,
}

impl ConnectionArgs {
    fn connection(self) -> Result<Option<Connection>> {
        self.gateway
            .zip(self.tunnel_address)
            .map(|(gateway, address)| Connection::new(gateway, &address))
            .transpose()
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Init { project, name } => {
            Project::new(&name)?
                .write_new(&project)
                .with_context(|| format!("Projekt anlegen: {}", project.display()))?;
            println!("Projekt angelegt: {}", project.display());
        }
        Command::Validate { project } => {
            let data = Project::load(&project)
                .with_context(|| format!("Projekt lesen: {}", project.display()))?;
            println!(
                "{} · Schema {} · {} Gruppenadressen",
                data.name,
                data.schema_version,
                data.group_addresses.len()
            );
        }
        Command::ImportHome {
            project,
            name,
            ha_knx,
            areas,
            ha_context,
            bus,
        } => {
            let report = home_import::import_home(
                &name,
                &ha_knx,
                areas.as_deref(),
                bus.as_deref(),
                ha_context.as_deref(),
                &project,
            )?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Command::DeviceInfo {
            address,
            connection,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("Die Geräteabfrage benötigt --gateway und --tunnel-address.");
            };
            let target = parse_individual_address(&address)?;
            let info =
                device::read_device(connection.gateway, connection.individual_address, target)
                    .await
                    .with_context(|| format!("Gerät {address} lesen"))?;
            println!("{}", serde_json::to_string_pretty(&info)?);
        }
        Command::ProgramAddress {
            serial,
            current,
            to,
            apply,
            target_verified_free,
            connection,
        } => {
            let plan = commission::AddressPlan::new(&serial, &current, &to)?;
            println!("{plan}");
            if apply {
                let Some(connection) = connection.connection()? else {
                    bail!("Die Adressprogrammierung benötigt einen eigenen Managementtunnel.");
                };
                let outcome = commission::program_address(
                    connection.gateway,
                    connection.individual_address,
                    &plan,
                    target_verified_free,
                )
                .await
                .context("Individualadresse programmieren und per Seriennummer zurücklesen")?;
                println!(
                    "{}",
                    match outcome {
                        commission::AddressOutcome::AlreadyAssigned =>
                            "Seriennummer und Zieladresse waren bereits bestätigt.",
                        commission::AddressOutcome::Verified =>
                            "Die programmierte Adresse wurde für die Seriennummer bestätigt.",
                    }
                );
            }
        }
        Command::Monitor {
            connection,
            project,
            duration,
            json,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("Der Monitor benötigt --gateway und --tunnel-address.");
            };
            let project = project.as_deref().map(Project::load).transpose()?;
            terminal_monitor(connection, project.as_ref(), duration, json).await?;
        }
        Command::Serve {
            project,
            listen,
            connection,
        } => {
            let data = Project::load(&project)
                .with_context(|| format!("Projekt lesen: {}", project.display()))?;
            web::serve(listen, project, data, connection.connection()?).await?;
        }
    }
    Ok(())
}

async fn terminal_monitor(
    connection: Connection,
    project: Option<&Project>,
    duration: Option<NonZeroU64>,
    json: bool,
) -> Result<()> {
    let decoder = Decoder::new(project)?;
    let (sender, mut events) = mpsc::channel(128);
    let (shutdown, stop) = watch::channel(false);
    let transport = tokio::spawn(connection.run(sender, stop));
    let mut connected = false;
    let mut telegrams = 0_u64;
    let mut stdout = io::stdout().lock();
    let signal = tokio::signal::ctrl_c();
    let deadline = async {
        if let Some(seconds) = duration {
            tokio::time::sleep(Duration::from_secs(seconds.get())).await;
        } else {
            pending::<()>().await;
        }
    };
    tokio::pin!(signal, deadline);

    let result = loop {
        let event = tokio::select! {
            result = &mut signal => break result.map_err(anyhow::Error::from),
            _ = &mut deadline => break Ok(()),
            event = events.recv() => match event {
                Some(event) => decoder.event(event),
                None => break Ok(()),
            },
        };
        connected |= matches!(&event, Event::Connected { .. });
        telegrams += u64::from(matches!(&event, Event::Telegram { .. }));
        let written = if json {
            serde_json::to_writer(&mut stdout, &event)
                .map_err(anyhow::Error::from)
                .and_then(|()| writeln!(stdout).map_err(anyhow::Error::from))
        } else {
            writeln!(stdout, "{event}").map_err(anyhow::Error::from)
        };
        if let Err(error) = written.and_then(|()| stdout.flush().map_err(anyhow::Error::from)) {
            break Err(error);
        }
    };

    let _ = shutdown.send(true);
    drop(events);
    transport.await.context("Monitorprozess ausgefallen")??;
    result?;
    eprintln!("{telegrams} Telegramme empfangen.");
    if duration.is_some() && !connected {
        bail!("Im Testzeitraum konnte kein KNX-Tunnel geöffnet werden.");
    }
    Ok(())
}
