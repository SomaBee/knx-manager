mod commission;
mod device;
mod ets_archive_crypto;
mod ets_import;
mod home_import;
mod manufacturer;
mod monitor;
mod project;
mod project_merge;
mod store;
mod system7_download;
mod system7_image;
mod system7_readback;
mod system7_tables;
mod telegram;
mod tunnel;
mod web;

use std::{
    collections::BTreeSet,
    fs,
    future::pending,
    io::{self, BufRead, Read, Write},
    net::SocketAddr,
    num::NonZeroU64,
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use monitor::{Connection, Decoder, Event, parse_individual_address};
use project::{Project, parse_group_address};
use tokio::sync::{mpsc, watch};

#[derive(Parser)]
#[command(
    version,
    about = "Local KNX project manager and passive telegram monitor"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new YAML project.
    Init {
        #[arg(default_value = "project.yaml")]
        project: PathBuf,
        #[arg(long, default_value = "KNX project")]
        name: String,
    },
    /// Validate a project file.
    Validate {
        #[arg(default_value = "project.yaml")]
        project: PathBuf,
    },
    /// Import Home Assistant KNX configuration and bus observations.
    ImportHome {
        #[arg(default_value = "zuhause.yaml")]
        project: PathBuf,
        #[arg(long, default_value = "Home")]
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
    /// Convert an ETS .knxproj export to a new native YAML project.
    ImportEts {
        #[arg(value_name = "SOURCE")]
        source: PathBuf,
        #[arg(value_name = "DESTINATION", default_value = "project.yaml")]
        destination: PathBuf,
        /// Read the ETS6 project password from standard input.
        #[arg(long)]
        password_stdin: bool,
    },
    /// Inspect a manufacturer product package without installing it.
    InspectCatalog {
        #[arg(value_name = "PACKAGE")]
        package: PathBuf,
    },
    /// Compare two native projects by stable ID.
    Diff { before: PathBuf, after: PathBuf },
    /// Merge two native projects with a shared base into a new file.
    Merge {
        base: PathBuf,
        ours: PathBuf,
        theirs: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Read the device descriptor of one KNX participant.
    DeviceInfo {
        #[arg(value_name = "DEVICE_ADDRESS")]
        address: String,
        /// Also request a bounded set of standard device properties.
        #[arg(long)]
        properties: bool,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Read address and association tables from the supported KNX System 7 layout.
    ReadSystem7Tables {
        #[arg(value_name = "DEVICE_ADDRESS")]
        address: String,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Read status LED parameters and installed links on a supported MDT keypad.
    ReadSystem7Leds {
        #[arg(value_name = "DEVICE_ADDRESS")]
        address: String,
        /// The expected six-byte serial number, if the device reports one.
        #[arg(long)]
        serial: Option<String>,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Plan new links from a System 7 table snapshot and existing project addresses.
    PlanSystem7Links {
        #[arg(value_name = "DEVICE_ADDRESS")]
        address: String,
        #[arg(long, value_name = "JSON")]
        readback: PathBuf,
        #[arg(long, required = true, value_name = "PROJECT")]
        baseline_project: Vec<PathBuf>,
        /// Exact application ID verified for the target device.
        #[arg(long)]
        application: String,
        #[arg(long, required = true, value_name = "OBJECT=ADDRESS", value_parser = parse_system7_link)]
        link: Vec<system7_tables::NewLink>,
    },
    /// Preview or apply a partial link download for a supported MDT keypad.
    DownloadSystem7Links {
        #[arg(value_name = "DEVICE_ADDRESS")]
        address: String,
        /// The expected six-byte serial number, if the device reports one.
        #[arg(long)]
        serial: Option<String>,
        #[arg(long, required = true, value_name = "PROJECT")]
        baseline_project: Vec<PathBuf>,
        #[arg(long, required = true, value_name = "OBJECT=ADDRESS", value_parser = parse_system7_link)]
        link: Vec<system7_tables::NewLink>,
        /// Also configure the explicitly linked status LEDs to follow their KNX objects.
        #[arg(long)]
        configure_status_leds: bool,
        /// Replace the supported status LED's single current association to this group.
        #[arg(long, value_name = "GROUP_ADDRESS", value_parser = parse_group_address)]
        replace_status_led_from: Option<u16>,
        /// Apply only if a fresh preview produces this exact plan ID.
        #[arg(long, requires = "backup", value_name = "PLAN_ID")]
        apply: Option<String>,
        /// A new file for the private recovery snapshot.
        #[arg(long, requires = "apply", value_name = "JSON")]
        backup: Option<PathBuf>,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Plan or program the individual address of a device identified by serial number.
    ProgramAddress {
        #[arg(long)]
        serial: String,
        #[arg(long)]
        current: String,
        #[arg(long)]
        to: String,
        /// Apply the verified plan to the installation.
        #[arg(long, requires_all = ["gateway", "tunnel_address", "target_verified_free"])]
        apply: bool,
        /// Confirm that the target address was verified free on its line.
        #[arg(long, requires = "apply")]
        target_verified_free: bool,
        #[command(flatten)]
        connection: ConnectionArgs,
    },
    /// Receive KNX telegrams passively and display them in the terminal.
    Monitor {
        #[command(flatten)]
        connection: ConnectionArgs,
        #[arg(long)]
        project: Option<PathBuf>,
        /// Stop receiving after this many seconds.
        #[arg(long, value_name = "SECONDS")]
        duration: Option<NonZeroU64>,
        /// Output one JSON object per event.
        #[arg(long)]
        json: bool,
    },
    /// Open the project and optional live monitor in a local browser.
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
    /// IPv4 address and port of the KNXnet/IP gateway.
    #[arg(long, requires = "tunnel_address", value_name = "IP:PORT")]
    gateway: Option<SocketAddr>,
    /// Dedicated, available individual address for this tunnel.
    #[arg(long, requires = "gateway", value_name = "AREA.LINE.DEVICE")]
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
                .with_context(|| format!("Create project {}", project.display()))?;
            println!("Project created at {}", project.display());
        }
        Command::Validate { project } => {
            let data = Project::load(&project)?;
            println!(
                "{} · Schema {} · {} group addresses",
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
        Command::ImportEts {
            source,
            destination,
            password_stdin,
        } => {
            let password = if password_stdin {
                let mut input = zeroize::Zeroizing::new(String::new());
                io::stdin()
                    .lock()
                    .take(4098)
                    .read_line(&mut input)
                    .context("Read the ETS project password from standard input")?;
                Some(input)
            } else {
                None
            };
            let password = password.as_deref().map(|input| {
                input.strip_suffix('\n').map_or(input.as_str(), |line| {
                    line.strip_suffix('\r').unwrap_or(line)
                })
            });
            let imported = ets_import::read_project(&source, password)?;
            imported.project.write_new(&destination)?;
            println!("{}", serde_json::to_string_pretty(&imported.report)?);
        }
        Command::InspectCatalog { package } => {
            let catalog = manufacturer::read_catalog(&package)?;
            println!("{}", serde_json::to_string_pretty(&catalog)?);
        }
        Command::Diff { before, after } => {
            let changes = project_merge::diff(&Project::load(&before)?, &Project::load(&after)?)?;
            println!("{}", serde_json::to_string_pretty(&changes)?);
        }
        Command::Merge {
            base,
            ours,
            theirs,
            output,
        } => {
            match project_merge::merge(
                &Project::load(&base)?,
                &Project::load(&ours)?,
                &Project::load(&theirs)?,
            )? {
                project_merge::MergeOutcome::Merged(project) => {
                    project.write_new(&output)?;
                    println!("Merged project created at {}", output.display());
                }
                project_merge::MergeOutcome::Conflicts(conflicts) => {
                    println!("{}", serde_json::to_string_pretty(&conflicts)?);
                    bail!("Project merge has {} conflicts.", conflicts.len());
                }
            }
        }
        Command::DeviceInfo {
            address,
            properties,
            connection,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("Device inspection requires --gateway and --tunnel-address.");
            };
            let target = parse_individual_address(&address)?;
            let output = if properties {
                let inspection = device::inspect_device(
                    connection.gateway,
                    connection.individual_address,
                    target,
                )
                .await
                .with_context(|| format!("Inspect device {address}"))?;
                serde_json::to_string_pretty(&inspection)?
            } else {
                let info =
                    device::read_device(connection.gateway, connection.individual_address, target)
                        .await
                        .with_context(|| format!("Read device {address}"))?;
                serde_json::to_string_pretty(&info)?
            };
            println!("{output}");
        }
        Command::ReadSystem7Tables {
            address,
            connection,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("Table readback requires --gateway and --tunnel-address.");
            };
            let target = parse_individual_address(&address)?;
            let tables = system7_readback::read_tables(
                connection.gateway,
                connection.individual_address,
                target,
            )
            .await
            .with_context(|| format!("Read configuration tables from {address}"))?;
            tables.decoded()?;
            println!("{}", serde_json::to_string_pretty(&tables)?);
        }
        Command::ReadSystem7Leds {
            address,
            serial,
            connection,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("System 7 LED diagnostics require --gateway and --tunnel-address.");
            };
            let report = system7_download::read_status_leds(
                connection.gateway,
                connection.individual_address,
                parse_individual_address(&address)?,
                serial
                    .as_deref()
                    .map(commission::parse_serial)
                    .transpose()?,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Command::PlanSystem7Links {
            address,
            readback,
            baseline_project,
            application,
            link,
        } => {
            anyhow::ensure!(
                application == system7_tables::APPLICATION_ID,
                "No System 7 link planning profile is available for application {application:?}"
            );
            let target = parse_individual_address(&address)?;
            let snapshot: system7_readback::TableReadback =
                serde_json::from_reader(io::BufReader::new(
                    fs::File::open(&readback)
                        .with_context(|| format!("Open table snapshot {}", readback.display()))?,
                ))
                .with_context(|| format!("Parse table snapshot {}", readback.display()))?;
            let unavailable = existing_groups(&baseline_project)?;
            let plan =
                system7_tables::plan_new_links(&snapshot.decoded()?, target, &link, &unavailable)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
        }
        Command::DownloadSystem7Links {
            address,
            serial,
            baseline_project,
            link,
            configure_status_leds,
            replace_status_led_from,
            apply,
            backup,
            connection,
        } => {
            let Some(connection) = connection.connection()? else {
                bail!("A System 7 download preview requires --gateway and --tunnel-address.");
            };
            let unavailable = existing_groups(&baseline_project)?;
            let request = system7_download::Request {
                gateway: connection.gateway,
                tunnel_address: connection.individual_address,
                target: parse_individual_address(&address)?,
                serial: serial
                    .as_deref()
                    .map(commission::parse_serial)
                    .transpose()?,
                links: &link,
                unavailable_groups: &unavailable,
                configure_status_leds,
                replace_status_led_from,
            };
            let report =
                system7_download::download(request, apply.as_deref().zip(backup.as_deref()))
                    .await?;
            println!("{}", serde_json::to_string_pretty(&report)?);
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
                    bail!("Address programming requires a dedicated management tunnel.");
                };
                let outcome = commission::program_address(
                    connection.gateway,
                    connection.individual_address,
                    &plan,
                    target_verified_free,
                )
                .await
                .context("Program the individual address and verify it by serial number")?;
                println!(
                    "{}",
                    match outcome {
                        commission::AddressOutcome::AlreadyAssigned =>
                            "The serial number already matched the target address.",
                        commission::AddressOutcome::Verified =>
                            "The device confirmed the new address for its serial number.",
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
                bail!("The monitor requires --gateway and --tunnel-address.");
            };
            let project = project.as_deref().map(Project::load).transpose()?;
            terminal_monitor(connection, project.as_ref(), duration, json).await?;
        }
        Command::Serve {
            project,
            listen,
            connection,
        } => {
            let data = Project::load(&project)?;
            web::serve(listen, project, data, connection.connection()?).await?;
        }
    }
    Ok(())
}

fn parse_system7_link(value: &str) -> Result<system7_tables::NewLink> {
    let (object, address) = value
        .split_once('=')
        .context("Expected an object number and group address as OBJECT=ADDRESS")?;
    Ok(system7_tables::NewLink {
        asap: object
            .parse()
            .context("Object number must be between 0 and 255")?,
        group_address: parse_group_address(address)?,
    })
}

fn existing_groups(project_files: &[PathBuf]) -> Result<BTreeSet<u16>> {
    let mut group_addresses = BTreeSet::new();
    for path in project_files {
        for group in Project::load(path)?.group_addresses {
            group_addresses.insert(parse_group_address(&group.address)?);
        }
    }
    Ok(group_addresses)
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
    transport.await.context("Monitor task failed")??;
    result?;
    eprintln!("Received {telegrams} telegrams.");
    if duration.is_some() && !connected {
        bail!("The KNX tunnel did not connect within the monitoring period.");
    }
    Ok(())
}
