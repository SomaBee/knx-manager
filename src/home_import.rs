use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use serde_yaml_ng::{Mapping, Value};

use crate::project::{
    GroupAddress, HaAddressRole, HaEntityMatch, HaRoomMatch, HomeInventory, ImportedHaBinding,
    ImportedHaTarget, ImportedRoom, ObservedDevice, ObservedGroup, Project, RegisteredKnxDevice,
    RegisteredKnxGroup, RegisteredKnxObject, format_group_address, parse_group_address,
};

const HA_PLATFORMS: &[&str] = &[
    "event",
    "switch",
    "light",
    "expose",
    "binary_sensor",
    "sensor",
];
const HA_SETTINGS: &[&str] = &[
    "type",
    "device_class",
    "attribute",
    "invert",
    "ignore_internal_state",
    "sync_state",
    "respond_to_read",
    "always_callback",
    "unique_id",
    "color_temperature_mode",
];

#[derive(Debug, Default, Serialize)]
pub struct HomeImportReport {
    pub configured_group_addresses: usize,
    pub observed_group_addresses: usize,
    pub imported_bindings: usize,
    pub matched_entities: usize,
    pub rooms: usize,
    pub observed_devices: usize,
    pub registered_devices: usize,
    pub registered_group_addresses: usize,
    pub registered_objects: usize,
    pub warnings: Vec<String>,
}

#[derive(Default)]
struct GroupEvidence {
    configured: bool,
    names: BTreeSet<(u8, String)>,
    configured_dpts: BTreeSet<String>,
    registered_dpts: BTreeSet<(u16, Option<u16>)>,
    observations: Observation,
}

#[derive(Default)]
struct DeviceEvidence {
    observations: Observation,
    group_addresses: BTreeSet<u16>,
}

#[derive(Default)]
struct Observation {
    count: usize,
    first_seen: Option<u64>,
    last_seen: Option<u64>,
}

impl Observation {
    fn record(&mut self, timestamp: Option<u64>) {
        self.count += 1;
        if let Some(timestamp) = timestamp {
            self.first_seen = Some(
                self.first_seen
                    .map_or(timestamp, |seen| seen.min(timestamp)),
            );
            self.last_seen = Some(self.last_seen.map_or(timestamp, |seen| seen.max(timestamp)));
        }
    }
}

#[derive(Default, Deserialize)]
struct Registry {
    #[serde(default)]
    areas: Vec<Area>,
    #[serde(default)]
    devices: Vec<Device>,
    #[serde(default)]
    entities: Vec<Entity>,
}

#[derive(Deserialize)]
struct Area {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct Device {
    id: String,
    name: Option<String>,
    area_id: Option<String>,
}

#[derive(Deserialize)]
struct Entity {
    entity_id: String,
    name: Option<String>,
    area_id: Option<String>,
    device_id: Option<String>,
    platform: Option<String>,
}

#[derive(Deserialize)]
struct HaContext {
    #[serde(default)]
    devices: Vec<RegisteredKnxDevice>,
    #[serde(default)]
    groups: Vec<HaContextGroup>,
    #[serde(default)]
    objects: Vec<RegisteredKnxObject>,
    topology: Option<JsonValue>,
    group_ranges: Option<JsonValue>,
}

#[derive(Deserialize)]
struct HaContextGroup {
    address: Option<String>,
    name: Option<String>,
    raw_address: Option<u16>,
    dpt: Option<JsonValue>,
    data_secure: Option<bool>,
}

#[derive(Deserialize)]
struct EventRecord {
    #[serde(rename = "type")]
    kind: String,
    timestamp_unix_ms: Option<u64>,
    telegram: Option<PassiveTelegram>,
}

#[derive(Deserialize)]
struct PassiveTelegram {
    message_type: Option<String>,
    status: Option<String>,
    source: Option<String>,
    destination: Option<String>,
    destination_raw: Option<u16>,
    destination_kind: Option<String>,
}

/// Import source evidence into a new native project. Existing files are left intact.
pub fn import_home(
    name: &str,
    ha_yaml: &Path,
    areas_json: Option<&Path>,
    passive_jsonl: Option<&Path>,
    ha_context: Option<&Path>,
    output: &Path,
) -> Result<HomeImportReport> {
    let mut project = Project::new(name)?;
    let mut report = HomeImportReport::default();
    let mut evidence = BTreeMap::new();
    let registry = areas_json
        .map(read_registry)
        .transpose()?
        .unwrap_or_default();
    let rooms = imported_rooms(&registry, &mut report.warnings);
    let source = fs::read_to_string(ha_yaml)
        .with_context(|| format!("Read Home Assistant KNX YAML {}", ha_yaml.display()))?;
    let yaml: Value = serde_yaml_ng::from_str(&source).context("Parse Home Assistant KNX YAML")?;
    let config = yaml
        .get("knx")
        .unwrap_or(&yaml)
        .as_mapping()
        .context("Home Assistant KNX YAML must map platform names to configurations")?;
    let (bindings, matched_entities) = import_bindings(
        config,
        &registry,
        &rooms,
        &mut evidence,
        &mut report.warnings,
    );
    let observed_devices = match passive_jsonl {
        Some(path) => import_observations(path, &mut evidence, &mut report.warnings)?,
        None => Vec::new(),
    };
    let mut inventory = HomeInventory {
        home_assistant_bindings: bindings,
        rooms,
        observed_devices,
        ..HomeInventory::default()
    };
    if let Some(path) = ha_context {
        import_ha_context(path, &mut inventory, &mut evidence, &mut report.warnings)?;
    }
    for (address, data) in evidence {
        let id = group_id(address);
        let address = format_group_address(address);
        report.configured_group_addresses += usize::from(data.configured);
        if data.observations.count > 0 {
            inventory.observed_groups.push(ObservedGroup {
                group_address_id: id.clone(),
                telegram_count: data.observations.count,
                first_seen_unix_ms: data.observations.first_seen,
                last_seen_unix_ms: data.observations.last_seen,
            });
        }
        let dpt = reconcile_dpt(&data, &address, &mut report.warnings);
        let name = data
            .names
            .into_iter()
            .next()
            .map(|(_, name)| name)
            .unwrap_or_else(|| format!("Group address {address}"));
        project.group_addresses.push(GroupAddress {
            id,
            address,
            name,
            dpt,
        });
    }
    report.observed_group_addresses = inventory.observed_groups.len();
    report.imported_bindings = inventory.home_assistant_bindings.len();
    report.matched_entities = matched_entities;
    report.rooms = inventory.rooms.len();
    report.observed_devices = inventory.observed_devices.len();
    report.registered_devices = inventory.registered_devices.len();
    report.registered_group_addresses = inventory
        .registered_groups
        .iter()
        .map(|group| &group.group_address_id)
        .collect::<BTreeSet<_>>()
        .len();
    report.registered_objects = inventory.registered_objects.len();
    project.home_inventory = Some(inventory);
    project.write_new(output)?;
    Ok(report)
}

fn read_registry(path: &Path) -> Result<Registry> {
    let file = File::open(path)
        .with_context(|| format!("Read Home Assistant area registry {}", path.display()))?;
    serde_json::from_reader(BufReader::new(file)).context("Parse Home Assistant area registry")
}

fn import_ha_context(
    path: &Path,
    inventory: &mut HomeInventory,
    evidence: &mut BTreeMap<u16, GroupEvidence>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let file = File::open(path)
        .with_context(|| format!("Read Home Assistant KNX project context {}", path.display()))?;
    let context: HaContext = serde_json::from_reader(BufReader::new(file))
        .context("Parse Home Assistant KNX project context")?;
    let mut devices = BTreeMap::new();
    for mut device in context.devices {
        let Some(address) = parse_individual_address(&device.individual_address) else {
            warnings.push(
                "Skipped a device with an invalid individual address in the Home Assistant KNX context".to_owned(),
            );
            continue;
        };
        device.individual_address = format_individual_address(address);
        redact_context(device.application.as_mut());
        match devices.entry(address) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(device);
            }
            std::collections::btree_map::Entry::Occupied(_) => warnings.push(format!(
                "Home Assistant KNX context contains multiple devices for {}",
                device.individual_address
            )),
        }
    }

    for mut group in context.groups {
        let parsed = group
            .address
            .as_deref()
            .and_then(|address| parse_group_address(address).ok());
        if let (Some(raw), Some(address)) = (group.raw_address, parsed)
            && raw != address
        {
            warnings.push(
                "Home Assistant KNX context contains conflicting group address fields".to_owned(),
            );
            continue;
        }
        let Some(address) = parsed.or(group.raw_address).filter(|address| *address != 0) else {
            warnings
                .push("Home Assistant KNX context contains an invalid group address".to_owned());
            continue;
        };
        let group_evidence = evidence.entry(address).or_default();
        if let Some(name) = group.name.as_ref().filter(|name| !name.trim().is_empty()) {
            group_evidence.names.insert((0, name.clone()));
        }
        redact_context(group.dpt.as_mut());
        if let Some(dpt) = group.dpt.as_ref().and_then(context_dpt) {
            group_evidence.registered_dpts.insert(dpt);
        }
        inventory.registered_groups.push(RegisteredKnxGroup {
            group_address_id: group_id(address),
            name: group.name,
            declared_dpt: group.dpt,
            data_secure: group.data_secure,
        });
    }

    inventory.registered_devices = devices.into_values().collect();
    inventory
        .registered_groups
        .sort_by(|left, right| left.group_address_id.cmp(&right.group_address_id));
    inventory.registered_objects = context.objects;
    for object in &mut inventory.registered_objects {
        if let Some(address) = parse_individual_address(&object.device_address) {
            object.device_address = format_individual_address(address);
        }
        redact_context(Some(&mut object.id));
        for value in [
            &mut object.number,
            &mut object.object_size,
            &mut object.flags,
            &mut object.group_address_links,
            &mut object.dpts,
            &mut object.channel,
        ] {
            redact_context(value.as_mut());
        }
    }
    inventory.registered_topology = context.topology;
    inventory.registered_group_ranges = context.group_ranges;
    redact_context(inventory.registered_topology.as_mut());
    redact_context(inventory.registered_group_ranges.as_mut());
    Ok(())
}

fn redact_context(value: Option<&mut JsonValue>) {
    match value {
        Some(JsonValue::Object(fields)) => {
            fields.retain(|key, value| {
                let normalized: String = key
                    .chars()
                    .filter(|character| character.is_ascii_alphanumeric())
                    .map(|character| character.to_ascii_lowercase())
                    .collect();
                if normalized.contains("password")
                    || normalized.contains("secret")
                    || normalized.contains("token")
                    || matches!(
                        normalized.as_str(),
                        "key"
                            | "keys"
                            | "keyring"
                            | "toolkey"
                            | "devicekey"
                            | "backbonekey"
                            | "groupkey"
                            | "privatekey"
                            | "authenticationcode"
                            | "fdsk"
                            | "credentials"
                    )
                {
                    return false;
                }
                redact_context(Some(value));
                true
            });
        }
        Some(JsonValue::Array(items)) => {
            for item in items {
                redact_context(Some(item));
            }
        }
        _ => {}
    }
}

fn reconcile_dpt(
    data: &GroupEvidence,
    address: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let mut mains = BTreeSet::new();
    let mut full = data.configured_dpts.clone();
    for dpt in &data.configured_dpts {
        if let Some(main) = dpt
            .split_once('.')
            .and_then(|(main, _)| main.parse::<u16>().ok())
        {
            mains.insert(main);
        }
    }
    for &(main, sub) in &data.registered_dpts {
        mains.insert(main);
        if let Some(sub) = sub {
            full.insert(format!("{main}.{sub:03}"));
        }
    }
    if mains.len() > 1 || full.len() > 1 {
        let configured = data
            .configured_dpts
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let registered = data
            .registered_dpts
            .iter()
            .map(|(main, sub)| match sub {
                Some(sub) => format!("{main}.{sub:03}"),
                None => main.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ");
        warnings.push(format!("Conflicting DPT declarations for {address} (Home Assistant YAML {configured}, KNX catalog {registered})"));
        None
    } else {
        full.into_iter().next()
    }
}

fn context_dpt(value: &JsonValue) -> Option<(u16, Option<u16>)> {
    let decode = |number: &JsonValue| {
        number
            .as_u64()
            .and_then(|raw| u16::try_from(raw).ok())
            .or_else(|| number.as_str().and_then(|text| text.parse().ok()))
    };
    let main = value
        .get("main")
        .and_then(decode)
        .filter(|main| *main != 0)?;
    let sub = value.get("sub").and_then(decode);
    Some((main, sub))
}

fn imported_rooms(registry: &Registry, warnings: &mut Vec<String>) -> Vec<ImportedRoom> {
    let mut rooms = BTreeMap::new();
    for area in &registry.areas {
        if area.id.trim().is_empty() || area.name.trim().is_empty() {
            warnings.push("Skipped a Home Assistant area with no ID or name".to_owned());
        } else if rooms.insert(area.id.clone(), area.name.clone()).is_some() {
            warnings.push(format!(
                "Duplicate Home Assistant area ID {:?} in the registry",
                area.id
            ));
        }
    }
    rooms
        .into_iter()
        .map(|(id, name)| ImportedRoom { id, name })
        .collect()
}

fn import_bindings(
    config: &Mapping,
    registry: &Registry,
    rooms: &[ImportedRoom],
    groups: &mut BTreeMap<u16, GroupEvidence>,
    warnings: &mut Vec<String>,
) -> (Vec<ImportedHaBinding>, usize) {
    let room_ids: BTreeSet<_> = rooms.iter().map(|room| room.id.as_str()).collect();
    let mut bindings = Vec::new();
    let mut matched = BTreeSet::new();
    for (key, entries) in config {
        let Some(platform) = key.as_str() else {
            warnings.push("Skipped a Home Assistant KNX section with a non-text key".to_owned());
            continue;
        };
        if !HA_PLATFORMS.contains(&platform) {
            warnings.push(format!(
                "Skipped unsupported Home Assistant KNX section {platform:?}"
            ));
            continue;
        }
        let Some(entries) = entries.as_sequence() else {
            warnings.push(format!(
                "Home Assistant KNX section {platform:?} must be a list"
            ));
            continue;
        };
        for (index, entry) in entries.iter().enumerate() {
            let yaml_item = index + 1;
            let Some(entry) = entry.as_mapping() else {
                warnings.push(format!(
                    "Home Assistant KNX {platform} entry #{yaml_item} must be a mapping"
                ));
                continue;
            };
            let name = scalar_text(entry.get("name"));
            let explicit_id = scalar_text(entry.get("entity_id"));
            let provenance = format!("Home Assistant KNX {platform} entry #{yaml_item}");
            let (entity, entity_match) = match_entity(
                registry,
                platform,
                name.as_deref(),
                explicit_id.as_deref(),
                &provenance,
                warnings,
            );
            let device = entity
                .and_then(|entity| entity.device_id.as_ref())
                .and_then(|device_id| registry.devices.iter().find(|item| item.id == *device_id));
            let room = match entity.and_then(|entity| entity.area_id.as_deref()) {
                Some(area) if room_ids.contains(area) => Some((area, HaRoomMatch::EntityArea)),
                Some(area) => {
                    warnings.push(format!(
                        "{provenance} points to an unknown Home Assistant area ID {area:?}"
                    ));
                    None
                }
                None => device
                    .and_then(|device| device.area_id.as_deref())
                    .filter(|area| room_ids.contains(area))
                    .map(|area| (area, HaRoomMatch::DeviceArea)),
            };
            if let Some(entity) = entity {
                matched.insert(entity.entity_id.as_str());
            }
            let entity_id = explicit_id.or_else(|| entity.map(|entity| entity.entity_id.clone()));
            let registry_name = entity.and_then(|entity| entity.name.clone());
            let settings = entry
                .iter()
                .filter_map(|(key, value)| {
                    let key = key.as_str()?;
                    (HA_SETTINGS.contains(&key)
                        && matches!(value, Value::String(_) | Value::Bool(_) | Value::Number(_)))
                    .then(|| (key.to_owned(), value.clone()))
                })
                .collect();
            let labels = [
                name.as_deref(),
                registry_name.as_deref(),
                entity_id.as_deref(),
            ];
            let targets = import_targets(platform, entry, &labels, &provenance, groups, warnings);
            if targets.is_empty() {
                warnings.push(format!("{provenance} contains no importable group address"));
            }
            let (room_id, room_match) = match room {
                Some((id, provenance)) => (Some(id.to_owned()), Some(provenance)),
                None => (None, None),
            };
            bindings.push(ImportedHaBinding {
                platform: platform.to_owned(),
                yaml_item,
                name,
                entity_id,
                entity_match,
                registry_name,
                registry_device_name: device.and_then(|device| device.name.clone()),
                room_id,
                room_match,
                settings,
                targets,
            });
        }
    }
    (bindings, matched.len())
}

fn scalar_text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

fn match_entity<'a>(
    registry: &'a Registry,
    platform: &str,
    name: Option<&str>,
    explicit_id: Option<&str>,
    provenance: &str,
    warnings: &mut Vec<String>,
) -> (Option<&'a Entity>, Option<HaEntityMatch>) {
    if let Some(id) = explicit_id {
        let mut candidates = registry
            .entities
            .iter()
            .filter(|entity| entity.entity_id == id);
        let first = candidates.next();
        if candidates.next().is_some() {
            warnings.push(format!(
                "{provenance} has a duplicate Home Assistant entity ID"
            ));
            return (None, Some(HaEntityMatch::ConfiguredEntityId));
        }
        return (first, Some(HaEntityMatch::ConfiguredEntityId));
    }
    let Some(name) = name else {
        return (None, None);
    };
    let mut candidates = registry.entities.iter().filter(|entity| {
        entity.platform.as_deref() == Some("knx")
            && entity
                .entity_id
                .split_once('.')
                .is_some_and(|(domain, _)| domain == platform)
            && entity.name.as_deref() == Some(name)
    });
    let first = candidates.next();
    if candidates.next().is_some() {
        warnings.push(format!(
            "{provenance} matches multiple KNX names in the Home Assistant registry"
        ));
        return (None, None);
    }
    (first, first.map(|_| HaEntityMatch::ExactKnxRegistryName))
}

fn import_targets(
    platform: &str,
    entry: &Mapping,
    labels: &[Option<&str>],
    provenance: &str,
    groups: &mut BTreeMap<u16, GroupEvidence>,
    warnings: &mut Vec<String>,
) -> Vec<ImportedHaTarget> {
    let mut targets = Vec::new();
    for (key, value) in entry {
        let Some(field) = key.as_str() else {
            warnings.push(format!("{provenance} has a non-text key"));
            continue;
        };
        if field != "address" && !field.ends_with("_address") {
            if !["name", "entity_id"].contains(&field) && !HA_SETTINGS.contains(&field) {
                warnings.push(format!("{provenance} field {field:?} was skipped"));
            } else if matches!(
                value,
                Value::Tagged(_) | Value::Mapping(_) | Value::Sequence(_)
            ) {
                warnings.push(format!("{provenance} field {field:?} was skipped because its value is dynamic or structured"));
            }
            continue;
        }
        let (role, dpt) = address_profile(platform, field, entry);
        if role == HaAddressRole::Unclassified {
            warnings.push(format!(
                "{provenance} field {field:?} has no confirmed address role"
            ));
        }
        let values = value
            .as_sequence()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(value));
        for value in values {
            let address = value
                .as_str()
                .map(str::to_owned)
                .or_else(|| value.as_u64().map(|number| number.to_string()));
            let Some(address) = address
                .as_deref()
                .and_then(|address| parse_group_address(address).ok())
            else {
                warnings.push(format!(
                    "{provenance} field {field:?} contains an unsupported group address"
                ));
                continue;
            };
            let group = groups.entry(address).or_default();
            group.configured = true;
            if let Some(dpt) = &dpt {
                group.configured_dpts.insert(dpt.clone());
            }
            if let Some((rank, Some(label))) =
                labels.iter().enumerate().find(|(_, label)| label.is_some())
            {
                let suffix = match field {
                    "state_address" if matches!(platform, "light" | "switch") => " · Zustand",
                    "brightness_address" => " · Helligkeit",
                    "brightness_state_address" => " · Helligkeitszustand",
                    _ => "",
                };
                group
                    .names
                    .insert((rank as u8 + 1, format!("{label}{suffix}")));
            }
            targets.push(ImportedHaTarget {
                field: field.to_owned(),
                role,
                group_address_id: group_id(address),
                configured_dpt: dpt.clone(),
            });
        }
    }
    targets
}

// Exact DPTs below come from the HA KNX platform definitions and value-type table.
fn address_profile(
    platform: &str,
    field: &str,
    entry: &Mapping,
) -> (HaAddressRole, Option<String>) {
    use HaAddressRole::{Command, Event, Expose, State, Unclassified};
    let (role, dpt) = match (platform, field) {
        ("event", "address") => (Event, None),
        ("expose", "address") => (Expose, explicit_dpt(entry.get("type"))),
        ("sensor", "state_address") => (State, explicit_dpt(entry.get("type"))),
        ("binary_sensor", "state_address") => (State, None),
        ("light" | "switch", "address") => (Command, Some("1.001".into())),
        ("light" | "switch", "state_address") => (State, Some("1.001".into())),
        ("light", field) => {
            let kind = field
                .strip_suffix("_state_address")
                .or_else(|| field.strip_suffix("_address"));
            let dpt = match kind {
                Some("brightness" | "saturation") => Some("5.001"),
                Some("hue") => Some("5.003"),
                Some("color") => Some("232.600"),
                Some("rgbw") => Some("251.600"),
                Some("xyy") => Some("242.600"),
                Some("color_temperature") => match entry
                    .get("color_temperature_mode")
                    .and_then(Value::as_str)
                    .unwrap_or("absolute")
                {
                    "absolute" => Some("7.600"),
                    "relative" => Some("5.001"),
                    _ => None,
                },
                _ => return (Unclassified, None),
            };
            (
                if field.ends_with("_state_address") {
                    State
                } else {
                    Command
                },
                dpt.map(str::to_owned),
            )
        }
        _ => (Unclassified, None),
    };
    (role, dpt)
}

fn explicit_dpt(value: Option<&Value>) -> Option<String> {
    let value = value?.as_str()?;
    match value {
        "temperature" => Some("9.001"),
        "illuminance" => Some("9.004"),
        "wind_speed_ms" => Some("9.005"),
        "humidity" => Some("9.007"),
        "percent" => Some("5.001"),
        "time" => Some("10.001"),
        "date" => Some("11.001"),
        "datetime" => Some("19.001"),
        _ => {
            let (main, sub) = value.split_once('.')?;
            if main.is_empty()
                || sub.is_empty()
                || !main
                    .bytes()
                    .chain(sub.bytes())
                    .all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let (main, sub): (u16, u16) = (main.parse().ok()?, sub.parse().ok()?);
            return (main != 0).then(|| format!("{main}.{sub:03}"));
        }
    }
    .map(str::to_owned)
}

fn import_observations(
    path: &Path,
    groups: &mut BTreeMap<u16, GroupEvidence>,
    warnings: &mut Vec<String>,
) -> Result<Vec<ObservedDevice>> {
    let file =
        File::open(path).with_context(|| format!("Open telegram capture {}", path.display()))?;
    let mut devices: BTreeMap<u16, DeviceEvidence> = BTreeMap::new();
    for (line_number, line) in BufReader::new(file).lines().enumerate() {
        let line =
            line.with_context(|| format!("Read telegram capture line {}", line_number + 1))?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<EventRecord>(&line) else {
            warnings.push(format!(
                "Telegram capture line {} is invalid",
                line_number + 1
            ));
            continue;
        };
        if event.kind != "telegram" {
            continue;
        }
        let Some(telegram) = event.telegram else {
            warnings.push(format!(
                "Telegram capture line {} has no telegram frame",
                line_number + 1
            ));
            continue;
        };
        if telegram.status.as_deref() == Some("invalid")
            || telegram
                .message_type
                .as_deref()
                .is_some_and(|kind| kind != "L_Data.ind")
        {
            continue;
        }
        let group = if telegram.destination_kind.as_deref() == Some("group") {
            let address = telegram
                .destination
                .as_deref()
                .and_then(|address| parse_group_address(address).ok());
            match (telegram.destination_raw, address) {
                (Some(raw), Some(address)) if raw != address => {
                    warnings.push(format!(
                        "Telegram capture line {} has conflicting destination addresses",
                        line_number + 1
                    ));
                    None
                }
                (raw, address) => raw.or(address).filter(|address| *address != 0),
            }
        } else {
            None
        };
        if let Some(address) = group {
            groups
                .entry(address)
                .or_default()
                .observations
                .record(event.timestamp_unix_ms);
        }
        if let Some(address) = telegram
            .source
            .as_deref()
            .and_then(parse_individual_address)
            .filter(|address| *address != 0)
        {
            let device = devices.entry(address).or_default();
            device.observations.record(event.timestamp_unix_ms);
            if let Some(group) = group {
                device.group_addresses.insert(group);
            }
        }
    }
    Ok(devices
        .into_iter()
        .map(|(address, device)| ObservedDevice {
            individual_address: format_individual_address(address),
            telegram_count: device.observations.count,
            first_seen_unix_ms: device.observations.first_seen,
            last_seen_unix_ms: device.observations.last_seen,
            group_address_ids: device.group_addresses.into_iter().map(group_id).collect(),
        })
        .collect())
}

fn parse_individual_address(value: &str) -> Option<u16> {
    let mut parts = value.split('.');
    let area: u16 = parts.next()?.parse().ok()?;
    let line: u16 = parts.next()?.parse().ok()?;
    let device: u16 = parts.next()?.parse().ok()?;
    if area > 15 || line > 15 || device > 255 || parts.next().is_some() {
        return None;
    }
    Some((area << 12) | (line << 8) | device)
}

fn format_individual_address(address: u16) -> String {
    format!(
        "{}.{}.{}",
        address >> 12,
        (address >> 8) & 15,
        address & 255
    )
}

fn group_id(address: u16) -> String {
    format!("ga-{address:04x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_distinct_ha_bindings_and_passive_group_reservations() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = temp.path().join("knx.yaml");
        let registry = temp.path().join("registry.json");
        let observations = temp.path().join("observations.jsonl");
        let output = temp.path().join("native.yaml");
        fs::write(
            &config,
            r#"
event:
  - address: ["8/0/1", "8/1"]
light:
  - name: Küchenlicht
    address: "8/0/1"
    state_address: "8/0/3"
    brightness_address: "8/0/4"
expose:
  - entity_id: light.hue
    type: binary
    address: 16385
  - entity_id: light.hue
    type: binary
    address: "8/0/3"
binary_sensor:
  - name: Fenster Küche
    state_address: "8/0/5"
    device_class: window
sensor:
  - name: Temperatur Küche
    state_address: "8/0/6"
    type: temperature
    custom_payload: must-not-be-copied
unsupported:
  api_key: must-not-be-copied
"#,
        )?;
        fs::write(
            &registry,
            r#"{
            "areas": [{"id":"kitchen","name":"Küche"}],
            "devices": [{"id":"hue-device","name":"Hue Leuchte","area_id":"kitchen"}],
            "entities": [
                {"entity_id":"light.knx_kitchen","name":"Küchenlicht","area_id":"kitchen","platform":"knx"},
                {"entity_id":"light.hue","name":"Hue Deckenlicht","device_id":"hue-device","platform":"hue"},
                {"entity_id":"binary_sensor.fake","name":"Fenster Küche","area_id":"kitchen","platform":"other"}
            ]
        }"#,
        )?;
        fs::write(
            &observations,
            concat!(
                "{\"type\":\"connected\",\"individual_address\":\"1.1.3\"}\n",
                "{\"type\":\"telegram\",\"timestamp_unix_ms\":2000,\"telegram\":{\"message_type\":\"L_Data.ind\",\"source\":\"1.1.16\",\"destination\":\"8/0/7\",\"destination_kind\":\"group\",\"destination_raw\":16391}}\n",
                "{\"type\":\"telegram\",\"timestamp_unix_ms\":1000,\"telegram\":{\"message_type\":\"L_Data.ind\",\"source\":\"1.1.16\",\"destination\":\"8/0/1\",\"destination_kind\":\"group\"}}\n",
                "{\"type\":\"telegram\",\"telegram\":{\"message_type\":\"L_Data.con\",\"source\":\"1.1.3\",\"destination\":\"8/0/8\",\"destination_kind\":\"group\"}}\n",
            ),
        )?;
        let report = import_home(
            "Zuhause",
            &config,
            Some(&registry),
            Some(&observations),
            None,
            &output,
        )?;
        assert_eq!(report.configured_group_addresses, 5);
        assert_eq!(report.observed_group_addresses, 2);
        assert_eq!(report.observed_devices, 1);
        assert_eq!(report.imported_bindings, 6);
        assert_eq!(report.matched_entities, 2);
        assert_eq!(report.rooms, 1);
        assert_eq!(report.warnings.len(), 2);
        let yaml = fs::read_to_string(&output)?;
        assert!(!yaml.contains("must-not-be-copied"));
        let project = Project::load(&output)?;
        assert_eq!(project.group_addresses.len(), 6);
        let groups = project.group_address_context()?;
        let group = |address| groups.get(&parse_group_address(address).unwrap()).unwrap();
        assert_eq!(group("8/0/1").dpt.as_deref(), Some("1.001"));
        assert_eq!(group("8/0/4").dpt.as_deref(), Some("5.001"));
        assert_eq!(group("8/0/5").dpt, None);
        assert_eq!(group("8/0/6").dpt.as_deref(), Some("9.001"));
        assert_eq!(group("8/0/7").dpt, None);
        let inventory = project.home_inventory.unwrap();
        assert_eq!(inventory.rooms[0].name, "Küche");
        assert_eq!(inventory.observed_devices[0].individual_address, "1.1.16");
        assert_eq!(inventory.observed_devices[0].telegram_count, 2);
        assert_eq!(inventory.observed_devices[0].first_seen_unix_ms, Some(1000));
        assert_eq!(inventory.observed_devices[0].last_seen_unix_ms, Some(2000));
        assert_eq!(inventory.observed_groups[1].first_seen_unix_ms, Some(2000));
        let light = &inventory.home_assistant_bindings[1];
        assert_eq!(light.name.as_deref(), Some("Küchenlicht"));
        assert_eq!(light.room_id.as_deref(), Some("kitchen"));
        assert!(matches!(
            light.entity_match,
            Some(HaEntityMatch::ExactKnxRegistryName)
        ));
        assert!(matches!(light.room_match, Some(HaRoomMatch::EntityArea)));
        let exposure = &inventory.home_assistant_bindings[2];
        assert_eq!(
            exposure.registry_device_name.as_deref(),
            Some("Hue Leuchte")
        );
        assert!(matches!(exposure.room_match, Some(HaRoomMatch::DeviceArea)));
        assert_eq!(exposure.targets[0].role, HaAddressRole::Expose);
        assert!(inventory.home_assistant_bindings[4].entity_id.is_none());
        Ok(())
    }

    #[test]
    fn retains_conflicting_dpt_claims_without_committing_to_either_type() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = temp.path().join("knx.yaml");
        let output = temp.path().join("native.yaml");
        fs::write(
            &config,
            r#"
switch:
  - name: Schalter
    address: "1/0/2"
sensor:
  - name: Sensor
    state_address: "1/2"
    type: illuminance
"#,
        )?;
        let report = import_home("Zuhause", &config, None, None, None, &output)?;
        assert_eq!(report.configured_group_addresses, 1);
        assert_eq!(report.warnings.len(), 1);
        let project = Project::load(&output)?;
        assert_eq!(project.group_addresses[0].dpt, None);
        let bindings = project.home_inventory.unwrap().home_assistant_bindings;
        assert_eq!(
            bindings[0].targets[0].configured_dpt.as_deref(),
            Some("1.001")
        );
        assert_eq!(
            bindings[1].targets[0].configured_dpt.as_deref(),
            Some("9.004")
        );
        let before = fs::read(&output)?;
        assert!(import_home("Anderes Projekt", &config, None, None, None, &output).is_err());
        assert_eq!(fs::read(output)?, before);
        Ok(())
    }

    #[test]
    fn merges_ha_catalog_without_treating_it_as_a_bus_observation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let config = temp.path().join("knx.yaml");
        let context = temp.path().join("context.json");
        let output = temp.path().join("native.yaml");
        fs::write(
            &config,
            "light:\n  - name: Küchenlicht\n    address: 8/0/1\n    state_address: 8/0/2\n",
        )?;
        fs::write(
            &context,
            r#"{
            "devices": [{"individual_address":"1.1.16","name":"Aktor","manufacturer_name":"Test","application":"Schaltaktor"}],
            "groups": [
                {"address":"8/0/1","name":"Schalten","raw_address":16385,"dpt":{"main":1,"sub":null},"data_secure":false},
                {"address":"8/0/2","name":"Status","raw_address":16386,"dpt":{"main":5,"sub":1},"data_secure":true},
                {"address":"5/4/5","name":"Helligkeit","raw_address":11269,"dpt":{"main":9,"sub":4}}
            ],
            "objects": [{"id":"a1","device_address":"1.1.16","number":1,"name":"Kanal 1","group_address_links":["8/0/1"]}],
            "topology": {"line":{"name":"Testlinie","security_token":"must-not-be-copied"}},
            "group_ranges": {"8":{"name":"Schaltadressen"}}
        }"#,
        )?;
        let report = import_home("Zuhause", &config, None, None, Some(&context), &output)?;
        assert_eq!(report.configured_group_addresses, 2);
        assert_eq!(report.observed_group_addresses, 0);
        assert_eq!(report.registered_group_addresses, 3);
        assert_eq!(report.registered_devices, 1);
        assert_eq!(report.registered_objects, 1);
        assert!(report.warnings[0].contains("8/0/2"));
        assert!(!fs::read_to_string(&output)?.contains("must-not-be-copied"));
        let project = Project::load(&output)?;
        let groups = project.group_address_context()?;
        assert_eq!(groups[&16385].dpt.as_deref(), Some("1.001"));
        assert_eq!(groups[&16386].dpt, None);
        assert_eq!(groups[&11269].dpt.as_deref(), Some("9.004"));
        assert_eq!(groups[&11269].name, "Helligkeit");
        let inventory = project.home_inventory.unwrap();
        assert!(inventory.observed_devices.is_empty());
        assert_eq!(inventory.registered_devices[0].individual_address, "1.1.16");
        assert_eq!(
            inventory.registered_objects[0].group_address_links,
            Some(serde_json::json!(["8/0/1"]))
        );
        assert_eq!(
            inventory.registered_group_ranges.unwrap()["8"]["name"],
            "Schaltadressen"
        );
        Ok(())
    }
}
