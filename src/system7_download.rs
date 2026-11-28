//! Table-only partial downloads for the supported MDT System 7 application profiles.
//!
//! The profile constants come from the manufacturer's load procedure. See
//! https://github.com/tmbo/bussard/issues/469 for the observed partial-load order
//! and https://github.com/tmbo/bussard/blob/0.12.0/dev/system7-spec.md for the
//! System 7 load records. The application and parameter segments are read-only.

use std::{collections::BTreeSet, io, io::Write, net::SocketAddr, path::Path, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::{
    commission::lock_gateway,
    system7_image::{
        self, Baseline, DownloadImages, EIGHT_FOLD, FOUR_FOLD, GROUP_ADDRESS_ENTRIES_START,
        GROUP_OBJECT_TABLE_START, Profile,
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

pub(crate) struct Request<'a> {
    pub gateway: SocketAddr,
    pub tunnel_address: u16,
    pub target: u16,
    pub serial: Option<[u8; 6]>,
    pub links: &'a [NewLink],
    pub unavailable_groups: &'a BTreeSet<u16>,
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

/// Preview or execute the exact plan against a freshly read, identified device.
pub(crate) async fn download(
    request: Request<'_>,
    apply: Option<(&str, &Path)>,
) -> Result<DownloadReport> {
    ensure!(
        request.target & 0xff != 0 && request.target != u16::MAX,
        "Specify an assigned TP device address"
    );
    ensure!(
        request.tunnel_address >> 8 == request.target >> 8,
        "The management tunnel must be on the target device's line"
    );
    let _gateway_lock = lock_gateway(request.gateway)?;
    let mut session = open(&request).await?;
    let prepared = async {
        let (profile, serial) = verify_device(&mut session, request.serial, None).await?;
        let before = capture(&mut session, profile, serial).await?;
        let images = system7_image::prepare(profile, &before.baseline(), request.target, request.links, request.unavailable_groups)?;
        let plan_id = fingerprint(&(request.target, &before, &images))?;
        if let Some((expected_id, backup)) = apply {
            ensure!(expected_id == plan_id, "The device or the requested links changed since preview. No configuration was written");
            save_backup(backup, request.target, &plan_id, &before, &images)?;
        }
        Ok::<_, anyhow::Error>((before, DownloadReport {
            individual_address: format_address(request.target),
            application: profile.application_id,
            plan_id,
            links: request.links.to_vec(),
            images,
            verified: false,
        }))
    }.await;
    let (before, mut report) = match prepared {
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
    let change = program(&mut session, &desired, STATE_LOADED, before.profile).await;
    let _ = session.close().await;
    let verified = match change {
        Ok(()) => verify_after_restart(&request, &desired, &before).await,
        Err(error) => Err(error),
    };
    if let Err(error) = verified {
        let recovery = recover(&request, &before, &desired).await;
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

async fn open(request: &Request<'_>) -> Result<System7Session> {
    let mut session =
        System7Session::connect(request.gateway, request.tunnel_address, request.target).await?;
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

async fn parameters(session: &mut System7Session, profile: &Profile) -> Result<String> {
    Ok(hex(&Sha256::digest(
        read_parameters(session, profile).await?,
    )))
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

async fn program(
    wire: &mut impl DownloadWire,
    tables: &TableWrites<'_>,
    app_state: u8,
    profile: &Profile,
) -> Result<()> {
    ensure!(
        [STATE_LOADED, STATE_LOADING].contains(&app_state),
        "Application load state {app_state} prevents a table-only operation"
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
    // ETS brackets the object table with the application's LSM, without
    // unloading it or allocating any RAM, application or parameter segment.
    wire.write(GROUP_OBJECT_TABLE_START, tables.objects)
        .await
        .context("Write group object table")?;
    control(
        wire,
        APPLICATION_LSM,
        simple_event(LOAD_COMPLETED),
        STATE_LOADED,
    )
    .await?;

    verify_tables(wire, tables).await?;
    wire.restart()
        .await
        .context("Send basic restart after table verification")?;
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

async fn verify_after_restart(
    request: &Request<'_>,
    expected: &TableWrites<'_>,
    before: &DeviceImage,
) -> Result<()> {
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let mut session = reconnect(request)
        .await
        .context("Reconnect after device restart")?;
    let result = async {
        verify_device(&mut session, before.serial, Some(before.profile)).await?;
        verify_tables(&mut session, expected).await?;
        verify_individual_address(&mut session, request.target).await?;
        ensure!(
            parameters(&mut session, before.profile).await? == before.parameter_hash,
            "The device parameter segment differs from the original snapshot"
        );
        Ok(())
    }
    .await;
    let _ = session.close().await;
    result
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
        ensure!(parameters(&mut session, before.profile).await? == before.parameter_hash, "The parameter segment differs from the backup. Recovery cannot safely restore its links");
        if verify_tables(&mut session, &original).await.is_ok() {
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
        program(&mut session, &original, state, before.profile).await?;
        Ok::<_, anyhow::Error>(true)
    }
    .await;
    let _ = session.close().await;
    if restored? {
        verify_after_restart(request, &original, before).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum Operation {
        Event(u8, u8),
        Write(u16, usize),
        Restart,
    }

    struct TestDevice {
        states: [u8; 4],
        tables: BTreeMap<u16, Vec<u8>>,
        operations: Vec<Operation>,
        task_records: Vec<(u8, [u8; 10])>,
        corrupt_readback: bool,
    }

    impl TestDevice {
        fn new() -> Self {
            Self {
                states: [STATE_LOADED; 4],
                tables: BTreeMap::new(),
                operations: Vec::new(),
                task_records: Vec::new(),
                corrupt_readback: false,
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

    #[tokio::test]
    async fn partial_loads_tables_in_order_without_writing_the_individual_address_or_other_memory()
    {
        let mut device = TestDevice::new();
        program(&mut device, &TEST_WRITES, STATE_LOADED, &EIGHT_FOLD)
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
            program(&mut device, &TEST_WRITES, 3, &EIGHT_FOLD)
                .await
                .is_err()
        );
        assert!(device.operations.is_empty());

        device.corrupt_readback = true;
        let error = program(&mut device, &TEST_WRITES, STATE_LOADED, &EIGHT_FOLD)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("0x4400"));
        assert!(!device.operations.contains(&Operation::Restart));
    }

    #[tokio::test]
    async fn recovery_can_restore_the_object_table_with_the_application_already_loading() {
        let mut device = TestDevice::new();
        device.states[APPLICATION_LSM as usize] = STATE_LOADING;
        program(&mut device, &TEST_WRITES, STATE_LOADING, &EIGHT_FOLD)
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
        program(&mut device, &tables, STATE_LOADED, &FOUR_FOLD)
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
