use std::{
    collections::BTreeMap,
    fmt,
    net::SocketAddr,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, ensure};
use serde::Serialize;
use tokio::sync::{mpsc, watch};

use crate::{
    project::Project,
    telegram::{self, Telegram},
    tunnel::{self, TunnelEvent},
};

#[derive(Clone, Copy)]
pub struct Connection {
    pub(crate) gateway: SocketAddr,
    pub(crate) individual_address: u16,
}

impl Connection {
    pub fn new(gateway: SocketAddr, address: &str) -> Result<Self> {
        ensure!(
            gateway.is_ipv4(),
            "Das KNX-Gateway braucht eine IPv4-Adresse."
        );
        ensure!(gateway.port() != 0, "Der Port des KNX-Gateways fehlt.");
        let individual_address = parse_individual_address(address)?;
        ensure!(
            individual_address & 255 != 0,
            "Die Tunneladresse braucht eine Teilnehmernummer von 1 bis 255."
        );
        Ok(Self {
            gateway,
            individual_address,
        })
    }

    pub async fn run(
        self,
        events: mpsc::Sender<TunnelEvent>,
        shutdown: watch::Receiver<bool>,
    ) -> std::io::Result<()> {
        tunnel::run_tunnel(self.gateway, self.individual_address, events, shutdown).await
    }
}

pub fn parse_individual_address(address: &str) -> Result<u16> {
    let fields: Vec<_> = address.split('.').collect();
    ensure!(
        fields.len() == 3
            && fields
                .iter()
                .all(|field| !field.is_empty() && field.bytes().all(|byte| byte.is_ascii_digit())),
        "Die Individualadresse muss die Form Bereich.Linie.Teilnehmer haben."
    );
    let (area, line, device) = (
        fields[0].parse::<u8>()?,
        fields[1].parse::<u8>()?,
        fields[2].parse::<u8>()?,
    );
    ensure!(
        area <= 15 && line <= 15,
        "Bereich und Linie müssen zwischen 0 und 15 liegen."
    );
    Ok((u16::from(area) << 12) | (u16::from(line) << 8) | u16::from(device))
}

fn individual_address(address: u16) -> String {
    format!(
        "{}.{}.{}",
        address >> 12,
        (address >> 8) & 15,
        address & 255
    )
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Offline,
    Connecting,
    Connected {
        channel_id: u8,
        individual_address: String,
    },
    Disconnected {
        error: String,
    },
    Telegram {
        timestamp_unix_ms: u64,
        group_name: Option<String>,
        telegram: Box<Telegram>,
    },
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => write!(f, "Offline"),
            Self::Connecting => write!(f, "KNX-Tunnel wird geöffnet."),
            Self::Connected {
                channel_id,
                individual_address,
            } => {
                write!(
                    f,
                    "Verbunden · Tunnel {individual_address} · Kanal {channel_id}"
                )
            }
            Self::Disconnected { error } => write!(f, "KNX-Tunnel getrennt · {error}"),
            Self::Telegram {
                timestamp_unix_ms,
                group_name,
                telegram,
            } => {
                let source = telegram.source.as_deref().unwrap_or("?");
                let destination = telegram.destination.as_deref().unwrap_or("?");
                let service = telegram
                    .service
                    .or(telegram.message_type)
                    .unwrap_or("Unbekannt");
                write!(
                    f,
                    "{timestamp_unix_ms}  {source} → {destination}  {service}"
                )?;
                if let Some(name) = group_name {
                    write!(f, "  {name}")?;
                }
                if let Some(dpt) = &telegram.dpt {
                    write!(f, "  DPT {dpt}")?;
                }
                if let Some(value) = &telegram.value {
                    write!(f, "  {value}")?;
                    if let Some(unit) = &telegram.unit {
                        write!(f, " {unit}")?;
                    }
                }
                write!(f, "  [{}]", telegram.raw_hex)?;
                if let Some(detail) = &telegram.detail {
                    write!(f, "  {detail}")?;
                }
                Ok(())
            }
        }
    }
}

pub struct Decoder {
    groups: BTreeMap<u16, (String, Option<String>)>,
}

impl Decoder {
    pub fn new(project: Option<&Project>) -> Result<Self> {
        let groups = project
            .map(Project::group_address_context)
            .transpose()?
            .into_iter()
            .flatten()
            .map(|(address, group)| (address, (group.name.clone(), group.dpt.clone())))
            .collect();
        Ok(Self { groups })
    }

    pub fn event(&self, event: TunnelEvent) -> Event {
        match event {
            TunnelEvent::Connected {
                channel_id,
                individual_address: address,
            } => Event::Connected {
                channel_id,
                individual_address: individual_address(address),
            },
            TunnelEvent::Disconnected { error } => Event::Disconnected { error },
            TunnelEvent::Telegram(frame) => {
                let mut group_name = None;
                let telegram = telegram::decode(&frame, |address| {
                    let (name, dpt) = self.groups.get(&address)?;
                    group_name = Some(name.clone());
                    dpt.clone()
                });
                Event::Telegram {
                    timestamp_unix_ms: SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                        .try_into()
                        .unwrap_or(u64::MAX),
                    group_name,
                    telegram: Box::new(telegram),
                }
            }
        }
    }
}
