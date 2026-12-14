//! Scoped partial downloads for the supported MDT System 7 application profiles.
//!
//! The profile constants come from the manufacturer's load procedure. See
//! https://github.com/tmbo/bussard/issues/469 for the observed partial-load order
//! and https://github.com/tmbo/bussard/blob/0.12.0/dev/system7-spec.md for the
//! System 7 load records. Only explicitly selected status LED modes can change
//! in the existing parameter segment.

use std::{collections::BTreeSet, io, io::Write, net::SocketAddr, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::{
    commission::lock_gateway,
    system7_image::{
        self, Baseline, DownloadImages, EIGHT_FOLD, FOUR_FOLD, GROUP_ADDRESS_ENTRIES_START,
        GROUP_OBJECT_TABLE_START, ParameterChange, Profile, StatusLedDiagnostics,
    },
    system7_readback::System7Session,
    system7_tables::{
        ADDRESS_TABLE_SIZE, ADDRESS_TABLE_START, ASSOCIATION_TABLE_SIZE, ASSOCIATION_TABLE_START,
        NewLink,
    },
    telegram::hex,
    tunnel::format_address,
};

const ADDRESS_LSM: u8 = 1;
const ASSOCIATION_LSM: u8 = 2;
const APPLICATION_LSM: u8 = 3;
const PID_LOAD_STATE: u8 = 5;
const STATE_LOADED: u8 = 1;
const STATE_LOADING: u8 = 2;
const STATE_UNLOADED: u8 = 0;
const START_LOADING: u8 = 1;
const LOAD_COMPLETED: u8 = 2;
const UNLOAD: u8 = 4;
const RESTART_VERIFICATION_DELAYS: [Duration; 6] = [
    Duration::from_millis(1500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(8),
];

pub(crate) struct Request<'a> {
    pub gateway: SocketAddr,
    pub tunnel_address: u16,
    pub target: u16,
    pub serial: Option<[u8; 6]>,
    pub links: &'a [NewLink],
    pub unavailable_groups: &'a BTreeSet<u16>,
    pub configure_status_leds: bool,
    pub replace_status_led_from: Option<u16>,
}

#[derive(Debug, Serialize)]
pub(crate) struct DownloadReport {
    pub individual_address: String,
    pub application: &'static str,
    pub plan_id: String,
    pub links: Vec<NewLink>,
    pub images: DownloadImages,
    pub verified: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct StatusLedReport {
    individual_address: String,
    application: &'static str,
    parameter_hash: String,
    diagnostics: StatusLedDiagnostics,
}

#[derive(Debug, Serialize)]
struct DeviceImage {
    #[serde(skip)]
    profile: &'static Profile,
    serial: Option<[u8; 6]>,
    address_table: Vec<u8>,
    association_table: Vec<u8>,
    group_object_table: Vec<u8>,
    #[serde(skip)]
    parameters: Vec<u8>,
    parameter_hash: String,
}

impl DeviceImage {
    fn baseline(&self) -> Baseline<'_> {
        Baseline {
            address_table: &self.address_table,
            association_table: &self.association_table,
            group_object_table: &self.group_object_table,
            parameters: &self.parameters,
        }
    }
}

/// Reads only the known application's status LED configuration and associations.
pub(crate) async fn read_status_leds(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
    serial: Option<[u8; 6]>,
) -> Result<StatusLedReport> {
    verify_management_address(tunnel_address, target)?;
    let _gateway_lock = lock_gateway(gateway)?;
    let mut session = open_management(gateway, tunnel_address, target).await?;
    let report: Result<_> = async {
        let (profile, serial) = verify_device(&mut session, serial, None).await?;
        let before = capture(&mut session, profile, serial).await?;
        let diagnostics =
            system7_image::status_led_diagnostics(profile, &before.baseline(), target)?;
        Ok(StatusLedReport {
            individual_address: format_address(target),
            application: profile.application_id,
            parameter_hash: before.parameter_hash,
            diagnostics,
        })
    }
    .await;
    let closed = session.close().await;
    let report = report?;
    closed.context("Close status LED readback session")?;
    Ok(report)
}

/// Preview or execute the exact plan against a freshly read, identified device.
pub(crate) async fn download(
    request: Request<'_>,
    apply: Option<(&str, &Path)>,
) -> Result<DownloadReport> {
    verify_management_address(request.tunnel_address, request.target)?;
    let _gateway_lock = lock_gateway(request.gateway)?;
    let mut session = open(&request).await?;
    let prepared = async {
        let (profile, serial) = verify_device(&mut session, request.serial, None).await?;
        let before = capture(&mut session, profile, serial).await?;
        let images = system7_image::prepare(
            profile,
            &before.baseline(),
            request.target,
            request.links,
            request.unavailable_groups,
            request.configure_status_leds,
            request.replace_status_led_from,
        )?;
        let desired_parameters = parameters_after(&before, &images.parameter_changes)?;
        let plan_id = fingerprint(&(request.target, &before, &images))?;
        if let Some((expected_id, backup)) = apply {
            ensure!(expected_id == plan_id, "The device or the requested links changed since preview. No configuration was written");
            if !images.parameter_changes.is_empty() {
                verify_parameters(&mut session, profile, &before.parameters).await
                    .context("Recheck the parameter baseline before writing")?;
            }
            save_backup(backup, request.target, &plan_id, &before, &images)?;
        }
        Ok::<_, anyhow::Error>((before, desired_parameters, DownloadReport {
            individual_address: format_address(request.target),
            application: profile.application_id,
            plan_id,
            links: request.links.to_vec(),
            images,
            verified: false,
        }))
    }.await;
    let (before, desired_parameters, mut report) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            let _ = session.close().await;
            return Err(error);
        }
    };
    let Some((_, backup)) = apply else {
        session.close().await.context("Close preview session")?;
        return Ok(report);
    };

    let desired = TableWrites {
        count: &report.images.address_count,
        addresses: &report.images.address_entries,
        associations: &report.images.association_table,
        objects: &report.images.group_object_table,
    };
    let parameter_addresses: Vec<_> = report
        .images
        .parameter_changes
        .iter()
        .map(|change| change.address)
        .collect();
    let parameter_writes = (!parameter_addresses.is_empty()).then_some(ParameterWrites {
        before: &before.parameters,
        after: &desired_parameters,
        addresses: &parameter_addresses,
    });
    let change = program(
        &mut session,
        &desired,
        STATE_LOADED,
        before.profile,
        parameter_writes,
    )
    .await;
    let _ = session.close().await;
    let verified = match change {
        Ok(()) => verify_after_restart(&request, &desired, &before, &desired_parameters).await,
        Err(error) => Err(error),
    };
    if let Err(error) = verified {
        let recovery = recover(&request, &before, &desired, &desired_parameters).await;
        match recovery {
            Ok(()) => bail!(
                "Partial download failed. The original tables and parameters were verified after recovery. {error:#}"
            ),
            Err(restore) => bail!(
                "Partial download failed and recovery could not be verified. Backup {}. Download error: {error:#}. Recovery error: {restore:#}",
                backup.display()
            ),
        }
    }
    report.verified = true;
    Ok(report)
}

fn verify_management_address(tunnel_address: u16, target: u16) -> Result<()> {
    ensure!(
        target & 0xff != 0 && target != u16::MAX,
        "Specify an assigned TP device address"
    );
    ensure!(
        tunnel_address >> 8 == target >> 8,
        "The management tunnel must be on the target device's line"
    );
    Ok(())
}

async fn open(request: &Request<'_>) -> Result<System7Session> {
    open_management(request.gateway, request.tunnel_address, request.target).await
}

async fn open_management(
    gateway: SocketAddr,
    tunnel_address: u16,
    target: u16,
) -> Result<System7Session> {
    let mut session = System7Session::connect(gateway, tunnel_address, target).await?;
    if let Err(error) = session.authorize_free_access().await {
        let _ = session.close().await;
        return Err(error).context("Authorize standard System 7 management access");
    }
    Ok(session)
}

async fn verify_device(
    session: &mut System7Session,
    expected_serial: Option<[u8; 6]>,
    expected_profile: Option<&Profile>,
) -> Result<(&'static Profile, Option<[u8; 6]>)> {
    // PID_HARDWARE_TYPE is six octets. The MDT product XML pads InlineData to ten.
    let hardware = session
        .read_property(0, 78, 1, 1, 6)
        .await
        .context("Read MDT hardware identity")?;
    let application = session
        .read_property_bounded(3, 13, 1, 1, 10)
        .await
        .context("Read installed application identity")?;
    let profile = identify_profile(&hardware, &application)?;
    if let Some(expected) = expected_profile {
        ensure!(
            profile.application_id == expected.application_id,
            "The device application changed from {} to {}",
            expected.application_id,
            profile.application_id
        );
    }
    let serial: [u8; 6] = session
        .read_property(0, 11, 1, 1, 6)
        .await
        .context("Read device serial number")?
        .try_into()
        .expect("read_property validates the value length");
    let serial = if serial == [0; 6] || serial == [0xff; 6] {
        None
    } else {
        Some(serial)
    };
    ensure!(
        expected_serial.is_none() || expected_serial == serial,
        "The device serial number differs from the requested target"
    );
    Ok((profile, serial))
}

fn identify_profile(hardware: &[u8], application: &[u8]) -> Result<&'static Profile> {
    let profile = [&EIGHT_FOLD, &FOUR_FOLD]
        .into_iter()
        .find(|profile| hardware == profile.hardware)
        .with_context(|| {
            format!(
                "The reported hardware ({}) differs from supported MDT profiles",
                hex(hardware)
            )
        })?;
    ensure!(
        application == profile.application,
        "The loaded application ({}) differs from {}",
        hex(application),
        profile.application_id
    );
    Ok(profile)
}

async fn capture(
    session: &mut System7Session,
    profile: &'static Profile,
    serial: Option<[u8; 6]>,
) -> Result<DeviceImage> {
    check_loaded(session).await?;
    for (object, base) in [
        (ADDRESS_LSM, ADDRESS_TABLE_START),
        (ASSOCIATION_LSM, ASSOCIATION_TABLE_START),
    ] {
        ensure!(
            session
                .read_property(object, 7, 1, 1, 2)
                .await
                .context("Read table reference")?
                == base.to_be_bytes(),
            "Load-state machine {object} does not reference the supported table address"
        );
    }
    let parameters = read_parameters(session, profile).await?;
    Ok(DeviceImage {
        profile,
        serial,
        address_table: session
            .read_memory(ADDRESS_TABLE_START, ADDRESS_TABLE_SIZE)
            .await
            .context("Read full address table segment")?,
        association_table: session
            .read_memory(ASSOCIATION_TABLE_START, ASSOCIATION_TABLE_SIZE)
            .await
            .context("Read full association table segment")?,
        group_object_table: session
            .read_memory(GROUP_OBJECT_TABLE_START, profile.group_object_size())
            .await
            .context("Read full group object table segment")?,
        parameter_hash: hex(&Sha256::digest(&parameters)),
        parameters,
    })
}

async fn read_parameters(session: &mut System7Session, profile: &Profile) -> Result<Vec<u8>> {
    session
        .read_memory(profile.parameter_start, profile.parameter_size)
        .await
        .context("Read parameter segment for change detection")
}

fn parameter_offset(profile: &Profile, address: u16) -> Result<usize> {
    address
        .checked_sub(profile.parameter_start)
        .map(usize::from)
        .filter(|&offset| offset < profile.parameter_size)
        .with_context(|| {
            format!("LED mode address 0x{address:04x} is outside the parameter segment")
        })
}

fn parameters_after(before: &DeviceImage, changes: &[ParameterChange]) -> Result<Vec<u8>> {
    let mut parameters = before.parameters.clone();
    let mut seen = BTreeSet::new();
    for change in changes {
        let offset = parameter_offset(before.profile, change.address)?;
        ensure!(
            seen.insert(change.address) && parameters[offset] == change.before,
            "Invalid captured LED mode at 0x{:04x}",
            change.address
        );
        parameters[offset] = change.after;
    }
    Ok(parameters)
}

fn fingerprint(value: &impl Serialize) -> Result<String> {
    Ok(hex(&Sha256::digest(serde_json::to_vec(value)?)))
}

fn save_backup(
    path: &Path,
    target: u16,
    plan_id: &str,
    before: &DeviceImage,
    images: &DownloadImages,
) -> Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary = NamedTempFile::new_in(directory).context("Create private device backup")?;
    serde_json::to_writer_pretty(
        &mut temporary,
        &serde_json::json!({
            "application": before.profile.application_id,
            "individual_address": format_address(target),
            "plan_id": plan_id,
            "before": before,
            "desired": images,
        }),
    )?;
    temporary.write_all(b"\n")?;
    temporary.as_file().sync_all()?;
    temporary
        .persist_noclobber(path)
        .with_context(|| format!("Save device backup at {}", path.display()))?;
    Ok(())
}

trait DownloadWire {
    async fn event(&mut self, object: u8, event: &[u8; 10]) -> io::Result<u8>;
    async fn read_state(&mut self, object: u8) -> io::Result<u8>;
    async fn read(&mut self, address: u16, len: usize) -> io::Result<Vec<u8>>;
    async fn write(&mut self, address: u16, bytes: &[u8]) -> io::Result<()>;
    async fn enable_led_write_verification(&mut self) -> io::Result<()>;
    async fn write_led_mode(&mut self, address: u16, byte: u8) -> io::Result<()>;
    async fn restart(&mut self) -> io::Result<()>;
}

impl DownloadWire for System7Session {
    async fn event(&mut self, object: u8, event: &[u8; 10]) -> io::Result<u8> {
        self.write_property(object, PID_LOAD_STATE, 1, 1, event, 1)
            .await
            .map(|value| value[0])
    }

    async fn read_state(&mut self, object: u8) -> io::Result<u8> {
        self.read_property(object, PID_LOAD_STATE, 1, 1, 1)
            .await
            .map(|value| value[0])
    }

    async fn read(&mut self, address: u16, len: usize) -> io::Result<Vec<u8>> {
        self.read_memory(address, len).await
    }

    async fn write(&mut self, address: u16, bytes: &[u8]) -> io::Result<()> {
        self.write_memory(address, bytes).await
    }

    async fn enable_led_write_verification(&mut self) -> io::Result<()> {
        self.enable_memory_write_verification().await
    }

    async fn write_led_mode(&mut self, address: u16, byte: u8) -> io::Result<()> {
        self.write_memory_verified(address, &[byte]).await
    }

    async fn restart(&mut self) -> io::Result<()> {
        System7Session::restart(self).await
    }
}

struct TableWrites<'a> {
    count: &'a [u8],
    addresses: &'a [u8],
    associations: &'a [u8],
    objects: &'a [u8],
}

impl TableWrites<'_> {
    fn regions(&self) -> [(u16, &[u8]); 4] {
        [
            (ADDRESS_TABLE_START, self.count),
            (GROUP_ADDRESS_ENTRIES_START, self.addresses),
            (ASSOCIATION_TABLE_START, self.associations),
            (GROUP_OBJECT_TABLE_START, self.objects),
        ]
    }
}

#[derive(Clone, Copy)]
struct ParameterWrites<'a> {
    before: &'a [u8],
    after: &'a [u8],
    addresses: &'a [u16],
}

async fn program(
    wire: &mut impl DownloadWire,
    tables: &TableWrites<'_>,
    app_state: u8,
    profile: &Profile,
    parameters: Option<ParameterWrites<'_>>,
) -> Result<()> {
    ensure!(
        [STATE_LOADED, STATE_LOADING].contains(&app_state),
        "Application load state {app_state} prevents a partial download"
    );
    for object in [ADDRESS_LSM, ASSOCIATION_LSM] {
        control(wire, object, simple_event(UNLOAD), STATE_UNLOADED).await?;
    }
    let regions = tables.regions();
    load_table(
        wire,
        ADDRESS_LSM,
        ADDRESS_TABLE_START,
        ADDRESS_TABLE_SIZE as u16,
        &regions[..2],
        &profile.application,
    )
    .await?;
    load_table(
        wire,
        ASSOCIATION_LSM,
        ASSOCIATION_TABLE_START,
        ASSOCIATION_TABLE_SIZE as u16,
        &regions[2..3],
        &profile.application,
    )
    .await?;
    if app_state == STATE_LOADED {
        control(
            wire,
            APPLICATION_LSM,
            simple_event(START_LOADING),
            STATE_LOADING,
        )
        .await?;
    }
    // The System 7 partial procedure also writes changed parameter octets
    // inside the application LSM bracket without allocating or changing tasks.
    // https://github.com/tmbo/bussard/blob/0.12.0/crates/bussard-download/src/flash/partial.rs#L47-L57
    wire.write(GROUP_OBJECT_TABLE_START, tables.objects)
        .await
        .context("Write group object table")?;
    if let Some(parameters) = parameters {
        write_led_modes(wire, profile, parameters).await?;
    }
    control(
        wire,
        APPLICATION_LSM,
        simple_event(LOAD_COMPLETED),
        STATE_LOADED,
    )
    .await?;

    verify_tables(wire, tables).await?;
    if let Some(parameters) = parameters {
        verify_parameters(wire, profile, parameters.after).await?;
    }
    wire.restart()
        .await
        .context("Send basic restart after verifying the download")?;
    Ok(())
}

async fn write_led_modes(
    wire: &mut impl DownloadWire,
    profile: &Profile,
    parameters: ParameterWrites<'_>,
) -> Result<()> {
    if !parameters.addresses.is_empty() {
        wire.enable_led_write_verification()
            .await
            .context("Enable System 7 verification for the LED mode writes")?;
    }
    for &address in parameters.addresses {
        let offset = parameter_offset(profile, address)?;
        let actual = wire
            .read(address, 1)
            .await
            .with_context(|| format!("Recheck LED mode at 0x{address:04x}"))?;
        ensure!(
            actual == [parameters.before[offset]],
            "LED mode at 0x{address:04x} changed since capture"
        );
        wire.write_led_mode(address, parameters.after[offset])
            .await
            .with_context(|| format!("Write LED mode at 0x{address:04x}"))?;
    }
    Ok(())
}

async fn load_table(
    wire: &mut impl DownloadWire,
    object: u8,
    base: u16,
    capacity: u16,
    regions: &[(u16, &[u8])],
    application: &[u8; 5],
) -> Result<()> {
    let [high, low] = base.to_be_bytes();
    let [size_high, size_low] = capacity.to_be_bytes();
    control(wire, object, simple_event(START_LOADING), STATE_LOADING).await?;
    control(
        wire,
        object,
        [3, 0, high, low, size_high, size_low, 0xff, 3, 0x80, 0],
        STATE_LOADING,
    )
    .await?;
    for &(address, bytes) in regions {
        if !bytes.is_empty() {
            wire.write(address, bytes)
                .await
                .with_context(|| format!("Write table bytes at 0x{address:04x}"))?;
        }
    }
    let mut task = [3, 2, high, low, 0, 0, 0, 0, 0, 0];
    task[5..].copy_from_slice(application);
    control(wire, object, task, STATE_LOADING).await?;
    control(wire, object, simple_event(LOAD_COMPLETED), STATE_LOADED).await
}

fn simple_event(operation: u8) -> [u8; 10] {
    let mut event = [0; 10];
    event[0] = operation;
    event
}

async fn control(
    wire: &mut impl DownloadWire,
    object: u8,
    event: [u8; 10],
    expected: u8,
) -> Result<()> {
    let mut state = wire
        .event(object, &event)
        .await
        .with_context(|| format!("Send load-state event {} to object {object}", event[0]))?;
    for _ in 0..4 {
        if (state, expected) != (4, STATE_UNLOADED) && (state, expected) != (5, STATE_LOADED) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        state = wire
            .read_state(object)
            .await
            .context("Poll transitional load state")?;
    }
    ensure!(
        state == expected,
        "Load-state object {object} reported state {state} after event {}. Expected {expected}",
        event[0]
    );
    Ok(())
}

async fn check_loaded(wire: &mut impl DownloadWire) -> Result<()> {
    for object in [ADDRESS_LSM, ASSOCIATION_LSM, APPLICATION_LSM] {
        let status = wire
            .read_state(object)
            .await
            .with_context(|| format!("Read load state for object {object}"))?;
        ensure!(
            status == STATE_LOADED,
            "Load-state object {object} must be Loaded. The device reports state {status}"
        );
    }
    Ok(())
}

async fn verify_tables(wire: &mut impl DownloadWire, tables: &TableWrites<'_>) -> Result<()> {
    check_loaded(wire).await?;
    for (location, expected) in tables.regions() {
        if !expected.is_empty() {
            let actual = wire
                .read(location, expected.len())
                .await
                .with_context(|| format!("Verify table at 0x{location:04x}"))?;
            ensure!(
                actual == expected,
                "Verification differs at configuration table 0x{location:04x}"
            );
        }
    }
    Ok(())
}

async fn verify_parameters(
    wire: &mut impl DownloadWire,
    profile: &Profile,
    expected: &[u8],
) -> Result<()> {
    let actual = wire
        .read(profile.parameter_start, profile.parameter_size)
        .await
        .context("Read full parameter segment for verification")?;
    ensure!(
        actual == expected,
        "The device parameter segment differs from the expected image"
    );
    Ok(())
}

async fn verify_after_restart(
    request: &Request<'_>,
    expected: &TableWrites<'_>,
    before: &DeviceImage,
    expected_parameters: &[u8],
) -> Result<()> {
    verify_with_restart_backoff(&RESTART_VERIFICATION_DELAYS, async || {
        let mut session = open(request)
            .await
            .context("Reconnect after device restart")?;
        let result = async {
            verify_device(&mut session, before.serial, Some(before.profile)).await?;
            verify_tables(&mut session, expected).await?;
            verify_individual_address(&mut session, request.target).await?;
            verify_parameters(&mut session, before.profile, expected_parameters).await?;
            Ok(())
        }
        .await;
        let _ = session.close().await;
        result
    })
    .await
}

async fn verify_with_restart_backoff(
    delays: &[Duration],
    mut verify: impl AsyncFnMut() -> Result<()>,
) -> Result<()> {
    let mut attempts = delays.iter().peekable();
    while let Some(&delay) = attempts.next() {
        tokio::time::sleep(delay).await;
        match verify().await {
            Err(error) if attempts.peek().is_some() && temporary_restart_error(&error) => {}
            result => return result,
        }
    }
    bail!("No post-restart verification attempt was configured")
}

fn temporary_restart_error(error: &anyhow::Error) -> bool {
    let Some(error) = error.downcast_ref::<io::Error>() else {
        return false;
    };
    match error.kind() {
        io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::NotConnected
        | io::ErrorKind::TimedOut
        | io::ErrorKind::UnexpectedEof => true,
        // A TCP refusal can be temporary. An explicit KNX refusal such as
        // T_NACK is a protocol result, so it remains terminal.
        io::ErrorKind::ConnectionRefused => error.raw_os_error().is_some(),
        _ => false,
    }
}

async fn verify_individual_address(session: &mut System7Session, target: u16) -> Result<()> {
    ensure!(
        session.read_memory(ADDRESS_TABLE_START + 1, 2).await? == target.to_be_bytes(),
        "The individual address stored in the table differs from the target"
    );
    Ok(())
}

async fn reconnect(request: &Request<'_>) -> Result<System7Session> {
    let mut last = open(request).await;
    for _ in 0..2 {
        if last.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        last = open(request).await;
    }
    last
}

async fn recover(
    request: &Request<'_>,
    before: &DeviceImage,
    attempted: &TableWrites<'_>,
    attempted_parameters: &[u8],
) -> Result<()> {
    let original = TableWrites {
        count: &before.address_table[..1],
        addresses: &before.address_table[3..3 + attempted.addresses.len()],
        associations: &before.association_table[..attempted.associations.len()],
        objects: &before.group_object_table[..attempted.objects.len()],
    };
    let mut session = reconnect(request).await.context("Open recovery session")?;
    let restored = async {
        verify_device(&mut session, before.serial, Some(before.profile)).await?;
        verify_individual_address(&mut session, request.target).await?;
        let active_parameters = read_parameters(&mut session, before.profile).await?;
        let rollback = parameter_rollback(before, attempted_parameters, &active_parameters)?;
        if rollback.is_empty() && verify_tables(&mut session, &original).await.is_ok() {
            return Ok(false);
        }
        let mut state = session
            .read_state(APPLICATION_LSM)
            .await
            .context("Read application recovery state")?;
        for _ in 0..4 {
            if !matches!(state, 4 | 5) {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            state = session
                .read_state(APPLICATION_LSM)
                .await
                .context("Wait for application load state before recovery")?;
        }
        let rollback_parameters =
            (attempted_parameters != before.parameters).then_some(ParameterWrites {
                before: &active_parameters,
                after: &before.parameters,
                addresses: &rollback,
            });
        program(
            &mut session,
            &original,
            state,
            before.profile,
            rollback_parameters,
        )
        .await?;
        Ok::<_, anyhow::Error>(true)
    }
    .await;
    let _ = session.close().await;
    if restored? {
        verify_after_restart(request, &original, before, &before.parameters).await?;
    }
    Ok(())
}

fn parameter_rollback(before: &DeviceImage, attempted: &[u8], active: &[u8]) -> Result<Vec<u16>> {
    ensure!(
        active.len() == before.parameters.len() && active.len() == attempted.len(),
        "The parameter segment length differs from the backup"
    );
    let mut addresses = Vec::new();
    for (offset, ((&actual, &original), &expected)) in active
        .iter()
        .zip(&before.parameters)
        .zip(attempted)
        .enumerate()
    {
        if actual != original {
            let address = before.profile.parameter_start + offset as u16;
            ensure!(
                actual == expected,
                "Unexpected parameter byte at 0x{address:04x}. Recovery cannot safely restore the configuration"
            );
            addresses.push(address);
        }
    }
    Ok(addresses)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[tokio::test]
    async fn fresh_verification_recovers_from_consecutive_transport_resets() {
        let mut attempts = 0;
        verify_with_restart_backoff(&[Duration::ZERO; 4], async || {
            attempts += 1;
            match attempts {
                1 => Err(io::Error::new(io::ErrorKind::ConnectionReset, "gateway reset").into()),
                2 => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "gateway closed").into()),
                _ => Ok(()),
            }
        })
        .await
        .unwrap();
        assert_eq!(attempts, 3);
    }

    #[tokio::test]
    async fn fresh_verification_does_not_retry_a_readback_mismatch_or_protocol_refusal() {
        for error in [
            anyhow::anyhow!("The device parameter segment differs from the expected image"),
            io::Error::new(io::ErrorKind::ConnectionRefused, "device returned T_NACK").into(),
            io::Error::new(io::ErrorKind::PermissionDenied, "incorrect tunnel address").into(),
        ] {
            let mut attempts = 0;
            let expected = error.to_string();
            let mut error = Some(error);
            let observed = verify_with_restart_backoff(&[Duration::ZERO; 3], async || {
                attempts += 1;
                Err(error.take().unwrap())
            })
            .await
            .unwrap_err();
            assert_eq!(attempts, 1);
            assert_eq!(observed.to_string(), expected);
        }
    }

    #[tokio::test]
    async fn fresh_verification_preserves_the_final_error_after_the_bounded_attempts() {
        let mut attempts = 0;
        let error = verify_with_restart_backoff(&[Duration::ZERO; 3], async || {
            attempts += 1;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("attempt {attempts}"),
            ))
            .context("Reconnect after device restart")
        })
        .await
        .unwrap_err();
        assert_eq!(attempts, 3);
        assert_eq!(
            format!("{error:#}"),
            "Reconnect after device restart: attempt 3"
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Operation {
        Event(u8, u8),
        Write(u16, usize),
        EnableLedWriteVerification,
        LedWrite(u16, u8),
        Restart,
    }

    struct TestDevice {
        states: [u8; 4],
        tables: BTreeMap<u16, Vec<u8>>,
        operations: Vec<Operation>,
        task_records: Vec<(u8, [u8; 10])>,
        corrupt_readback: bool,
        parameters: Vec<u8>,
        corrupt_parameter_readback: bool,
        verifies_led_writes: bool,
    }

    impl TestDevice {
        fn new() -> Self {
            Self {
                states: [STATE_LOADED; 4],
                tables: BTreeMap::new(),
                operations: Vec::new(),
                task_records: Vec::new(),
                corrupt_readback: false,
                parameters: vec![0; EIGHT_FOLD.parameter_size],
                corrupt_parameter_readback: false,
                verifies_led_writes: false,
            }
        }
    }

    impl DownloadWire for TestDevice {
        async fn event(&mut self, object: u8, event: &[u8; 10]) -> io::Result<u8> {
            self.operations.push(Operation::Event(object, event[0]));
            if event[..2] == [3, 2] {
                self.task_records.push((object, *event));
            }
            let state = &mut self.states[object as usize];
            *state = match (event[0], *state) {
                (UNLOAD, _) => STATE_UNLOADED,
                (START_LOADING, STATE_UNLOADED | STATE_LOADED) => STATE_LOADING,
                (3, STATE_LOADING) => STATE_LOADING,
                (LOAD_COMPLETED, STATE_LOADING) => STATE_LOADED,
                _ => return Err(io::Error::other("Unexpected test load-state transition")),
            };
            Ok(*state)
        }

        async fn read_state(&mut self, object: u8) -> io::Result<u8> {
            Ok(self.states[object as usize])
        }

        async fn read(&mut self, address: u16, len: usize) -> io::Result<Vec<u8>> {
            if let Ok(offset) = parameter_offset(&EIGHT_FOLD, address) {
                let mut bytes = self.parameters[offset..offset + len].to_vec();
                if len == EIGHT_FOLD.parameter_size && self.corrupt_parameter_readback {
                    bytes[0] ^= 1;
                }
                return Ok(bytes);
            }
            let mut bytes = self.tables[&address].clone();
            assert_eq!(bytes.len(), len);
            if self.corrupt_readback && address == GROUP_OBJECT_TABLE_START {
                bytes[0] ^= 1;
            }
            Ok(bytes)
        }

        async fn write(&mut self, address: u16, bytes: &[u8]) -> io::Result<()> {
            let object = match address {
                ADDRESS_TABLE_START | GROUP_ADDRESS_ENTRIES_START => ADDRESS_LSM,
                ASSOCIATION_TABLE_START => ASSOCIATION_LSM,
                GROUP_OBJECT_TABLE_START => APPLICATION_LSM,
                _ => panic!("Write outside supported table regions"),
            };
            assert_eq!(self.states[object as usize], STATE_LOADING);
            self.tables.insert(address, bytes.to_vec());
            self.operations.push(Operation::Write(address, bytes.len()));
            Ok(())
        }

        async fn enable_led_write_verification(&mut self) -> io::Result<()> {
            assert_eq!(self.states[APPLICATION_LSM as usize], STATE_LOADING);
            assert!(!self.verifies_led_writes);
            self.verifies_led_writes = true;
            self.operations.push(Operation::EnableLedWriteVerification);
            Ok(())
        }

        async fn write_led_mode(&mut self, address: u16, byte: u8) -> io::Result<()> {
            assert_eq!(self.states[APPLICATION_LSM as usize], STATE_LOADING);
            assert!(self.verifies_led_writes);
            assert!([P8_LED96, P8_LED99].contains(&address));
            self.parameters[parameter_offset(&EIGHT_FOLD, address).unwrap()] = byte;
            self.operations.push(Operation::LedWrite(address, byte));
            Ok(())
        }

        async fn restart(&mut self) -> io::Result<()> {
            self.operations.push(Operation::Restart);
            Ok(())
        }
    }

    const TEST_WRITES: TableWrites<'static> = TableWrites {
        count: &[3],
        addresses: &[0x12, 0x34, 0x12, 0x35],
        associations: &[2, 1, 1, 2, 2],
        objects: &[0x02, 0x07, 0x00, 0x05],
    };

    const P8_LED96: u16 = 0x478a;
    const P8_LED99: u16 = 0x47a8;

    fn parameter_fixture() -> (DeviceImage, [ParameterChange; 2]) {
        let changes = [
            ParameterChange {
                asap: 96,
                address: P8_LED96,
                before: 0x2b,
                after: 0x1b,
            },
            ParameterChange {
                asap: 99,
                address: P8_LED99,
                before: 0x4d,
                after: 0x1d,
            },
        ];
        let mut parameters = vec![0x61; EIGHT_FOLD.parameter_size];
        for change in &changes {
            parameters[parameter_offset(&EIGHT_FOLD, change.address).unwrap()] = change.before;
        }
        (
            DeviceImage {
                profile: &EIGHT_FOLD,
                serial: None,
                address_table: Vec::new(),
                association_table: Vec::new(),
                group_object_table: Vec::new(),
                parameter_hash: hex(&Sha256::digest(&parameters)),
                parameters,
            },
            changes,
        )
    }

    #[tokio::test]
    async fn partial_loads_tables_in_order_without_writing_the_individual_address_or_other_memory()
    {
        let mut device = TestDevice::new();
        program(&mut device, &TEST_WRITES, STATE_LOADED, &EIGHT_FOLD, None)
            .await
            .unwrap();
        use Operation::{Event, Restart, Write};
        assert_eq!(
            device.operations,
            [
                Event(1, UNLOAD),
                Event(2, UNLOAD),
                Event(1, START_LOADING),
                Event(1, 3),
                Write(0x4000, 1),
                Write(0x4003, 4),
                Event(1, 3),
                Event(1, LOAD_COMPLETED),
                Event(2, START_LOADING),
                Event(2, 3),
                Write(0x4201, 5),
                Event(2, 3),
                Event(2, LOAD_COMPLETED),
                Event(3, START_LOADING),
                Write(0x4400, 4),
                Event(3, LOAD_COMPLETED),
                Restart,
            ]
        );
    }

    #[tokio::test]
    async fn refuses_an_unknown_application_state_and_checks_readback_before_restart() {
        let mut device = TestDevice::new();
        assert!(
            program(&mut device, &TEST_WRITES, 3, &EIGHT_FOLD, None)
                .await
                .is_err()
        );
        assert!(device.operations.is_empty());

        device.corrupt_readback = true;
        let error = program(&mut device, &TEST_WRITES, STATE_LOADED, &EIGHT_FOLD, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("0x4400"));
        assert!(!device.operations.contains(&Operation::Restart));
    }

    #[tokio::test]
    async fn recovery_can_restore_the_object_table_with_the_application_already_loading() {
        let mut device = TestDevice::new();
        device.states[APPLICATION_LSM as usize] = STATE_LOADING;
        program(&mut device, &TEST_WRITES, STATE_LOADING, &EIGHT_FOLD, None)
            .await
            .unwrap();
        assert!(
            !device
                .operations
                .contains(&Operation::Event(APPLICATION_LSM, START_LOADING))
        );
        assert!(
            device
                .operations
                .contains(&Operation::Event(APPLICATION_LSM, LOAD_COMPLETED))
        );
        assert_eq!(device.operations.last(), Some(&Operation::Restart));
    }

    #[tokio::test]
    async fn led_modes_use_verified_one_byte_writes_in_the_existing_application_bracket() {
        let (before, changes) = parameter_fixture();
        let after = parameters_after(&before, &changes).unwrap();
        let mut device = TestDevice::new();
        device.parameters.clone_from(&before.parameters);
        program(
            &mut device,
            &TEST_WRITES,
            STATE_LOADED,
            &EIGHT_FOLD,
            Some(ParameterWrites {
                before: &before.parameters,
                after: &after,
                addresses: &[P8_LED96, P8_LED99],
            }),
        )
        .await
        .unwrap();

        use Operation::{EnableLedWriteVerification, Event, LedWrite, Restart, Write};
        assert!(device.operations.ends_with(&[
            Event(3, START_LOADING),
            Write(GROUP_OBJECT_TABLE_START, TEST_WRITES.objects.len()),
            EnableLedWriteVerification,
            LedWrite(P8_LED96, 0x1b),
            LedWrite(P8_LED99, 0x1d),
            Event(3, LOAD_COMPLETED),
            Restart,
        ]));
        assert_eq!(device.parameters, after);
        assert_eq!(device.parameters[0], before.parameters[0]);
    }

    #[tokio::test]
    async fn refuses_parameter_drift_and_detects_changed_untouched_bytes_before_restart() {
        let (before, changes) = parameter_fixture();
        let after = parameters_after(&before, &changes).unwrap();
        let parameters = ParameterWrites {
            before: &before.parameters,
            after: &after,
            addresses: &[P8_LED96, P8_LED99],
        };
        let mut device = TestDevice::new();
        device.parameters.clone_from(&before.parameters);
        device.parameters[parameter_offset(&EIGHT_FOLD, P8_LED96).unwrap()] = 0x27;
        let error = program(
            &mut device,
            &TEST_WRITES,
            STATE_LOADED,
            &EIGHT_FOLD,
            Some(parameters),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("changed since capture"));
        assert!(
            !device
                .operations
                .iter()
                .any(|operation| matches!(operation, Operation::LedWrite(..) | Operation::Restart))
        );

        let mut device = TestDevice::new();
        device.parameters.clone_from(&before.parameters);
        device.corrupt_parameter_readback = true;
        let error = program(
            &mut device,
            &TEST_WRITES,
            STATE_LOADED,
            &EIGHT_FOLD,
            Some(parameters),
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("differs from the expected image")
        );
        assert!(!device.operations.contains(&Operation::Restart));
    }

    #[tokio::test]
    async fn rollback_reverses_only_applied_led_modes_and_refuses_any_other_changes() {
        let (before, changes) = parameter_fixture();
        let attempted = parameters_after(&before, &changes).unwrap();
        let mut active = before.parameters.clone();
        let first = parameter_offset(&EIGHT_FOLD, P8_LED96).unwrap();
        let second = parameter_offset(&EIGHT_FOLD, P8_LED99).unwrap();
        active[second] = attempted[second];
        assert!(
            parameter_rollback(&before, &attempted, &before.parameters)
                .unwrap()
                .is_empty()
        );
        let addresses = parameter_rollback(&before, &attempted, &active).unwrap();
        assert_eq!(addresses, [P8_LED99]);

        let mut device = TestDevice::new();
        device.parameters.clone_from(&active);
        device.states[APPLICATION_LSM as usize] = STATE_LOADING;
        program(
            &mut device,
            &TEST_WRITES,
            STATE_LOADING,
            &EIGHT_FOLD,
            Some(ParameterWrites {
                before: &active,
                after: &before.parameters,
                addresses: &addresses,
            }),
        )
        .await
        .unwrap();
        assert_eq!(device.parameters, before.parameters);
        assert!(
            device
                .operations
                .contains(&Operation::LedWrite(P8_LED99, 0x4d))
        );

        active[0] ^= 1;
        assert!(parameter_rollback(&before, &attempted, &active).is_err());
        active[0] = before.parameters[0];
        active[first] = 0x31;
        assert!(parameter_rollback(&before, &attempted, &active).is_err());
    }

    #[test]
    fn selects_only_an_exact_hardware_app_pair() {
        for profile in [&EIGHT_FOLD, &FOUR_FOLD] {
            assert_eq!(
                identify_profile(&profile.hardware, &profile.application)
                    .unwrap()
                    .application_id,
                profile.application_id
            );
        }
        assert!(identify_profile(&FOUR_FOLD.hardware, &EIGHT_FOLD.application).is_err());
        assert!(identify_profile(&EIGHT_FOLD.hardware, &FOUR_FOLD.application).is_err());
        assert!(identify_profile(&FOUR_FOLD.hardware[..5], &FOUR_FOLD.application).is_err());
    }

    #[tokio::test]
    async fn four_fold_uses_its_own_task_records_and_group_object_write_span() {
        let mut device = TestDevice::new();
        let objects = vec![0x05; 271];
        let tables = TableWrites {
            objects: &objects,
            ..TEST_WRITES
        };
        program(&mut device, &tables, STATE_LOADED, &FOUR_FOLD, None)
            .await
            .unwrap();
        assert_eq!(
            device.task_records,
            [
                (1, [3, 2, 0x40, 0x00, 0, 0, 0x83, 0x02, 0x26, 0x20]),
                (2, [3, 2, 0x42, 0x01, 0, 0, 0x83, 0x02, 0x26, 0x20]),
            ]
        );
        assert!(
            device
                .operations
                .contains(&Operation::Write(GROUP_OBJECT_TABLE_START, 271))
        );
        assert_eq!(device.operations.last(), Some(&Operation::Restart));
    }
}
