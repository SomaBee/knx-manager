use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::error::Error;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const SCHEMA_VERSION: u32 = 1;
const DEFAULT_ALLOCATION_START: u16 = (15 << 11) + 1;
const DEFAULT_ALLOCATION_END: u16 = (15 << 11) + 255;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: u32,
    pub name: String,
    #[serde(default)]
    pub group_addresses: Vec<GroupAddress>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub home_assistant_bindings: Vec<HomeAssistantBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocation: Option<Allocation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planning_points: Vec<PlanningPoint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planning_links: Vec<PlanningLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_inventory: Option<HomeInventory>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeInventory {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub home_assistant_bindings: Vec<ImportedHaBinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<ImportedRoom>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed_devices: Vec<ObservedDevice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed_groups: Vec<ObservedGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registered_devices: Vec<RegisteredKnxDevice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registered_groups: Vec<RegisteredKnxGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub registered_objects: Vec<RegisteredKnxObject>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registered_topology: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registered_group_ranges: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RegisteredKnxDevice {
    pub individual_address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_number: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub application: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredKnxGroup {
    pub group_address_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_dpt: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_secure: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct RegisteredKnxObject {
    pub id: serde_json::Value,
    pub device_address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_size: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_address_links: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpts: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedHaBinding {
    pub platform: String,
    pub yaml_item: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_match: Option<HaEntityMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_device_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_match: Option<HaRoomMatch>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, serde_yaml_ng::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<ImportedHaTarget>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HaEntityMatch {
    ConfiguredEntityId,
    ExactKnxRegistryName,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HaRoomMatch {
    EntityArea,
    DeviceArea,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedHaTarget {
    pub field: String,
    pub role: HaAddressRole,
    pub group_address_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configured_dpt: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HaAddressRole {
    Command,
    State,
    Expose,
    Event,
    Unclassified,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportedRoom {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedDevice {
    pub individual_address: String,
    pub telegram_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group_address_ids: Vec<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ObservedGroup {
    pub group_address_id: String,
    pub telegram_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_seen_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_unix_ms: Option<u64>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GroupAddress {
    pub id: String,
    pub address: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpt: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Allocation {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlanningKind {
    Switch,
    Actuator,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningPoint {
    pub id: String,
    pub name: String,
    pub kind: PlanningKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<PlanningButton>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningButton {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanningLink {
    pub switch_id: String,
    pub actuator_id: String,
    pub group_address_id: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeAssistantBinding {
    pub entity_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<HomeAssistantCommand>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<HomeAssistantState>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeAssistantCommand {
    pub group_address_id: String,
    #[serde(
        default,
        deserialize_with = "deserialize_actions",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub actions: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HomeAssistantState {
    pub group_address_id: String,
    #[serde(default)]
    pub respond_to_read: bool,
}

#[derive(Debug)]
pub enum ProjectError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Yaml {
        path: PathBuf,
        source: serde_yaml_ng::Error,
    },
    UnsupportedSchema(u32),
    InvalidGroupAddress(String),
    Invalid(String),
}

impl fmt::Display for ProjectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::Yaml { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::UnsupportedSchema(version) => write!(
                formatter,
                "Unsupported project schema version {version} (expected {SCHEMA_VERSION})"
            ),
            Self::InvalidGroupAddress(address) => {
                write!(formatter, "Invalid KNX group address {address:?}")
            }
            Self::Invalid(message) => formatter.write_str(message),
        }
    }
}

impl Error for ProjectError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Yaml { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl Project {
    pub fn new(name: &str) -> Result<Self, ProjectError> {
        let project = Self {
            schema_version: SCHEMA_VERSION,
            name: name.to_owned(),
            group_addresses: Vec::new(),
            home_assistant_bindings: Vec::new(),
            allocation: None,
            planning_points: Vec::new(),
            planning_links: Vec::new(),
            home_inventory: None,
        };
        project.validate()?;
        Ok(project)
    }

    pub fn load(path: &Path) -> Result<Self, ProjectError> {
        let config = fs::read_to_string(path).map_err(|source| ProjectError::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_yaml(&config, path)
    }

    pub(crate) fn from_yaml(config: &str, path: &Path) -> Result<Self, ProjectError> {
        let yaml_error = |source| ProjectError::Yaml {
            path: path.to_owned(),
            source,
        };

        #[derive(Deserialize)]
        struct Header {
            schema_version: u32,
        }

        let header: Header = serde_yaml_ng::from_str(config).map_err(yaml_error)?;
        validate_schema(header.schema_version)?;

        let project: Self = serde_yaml_ng::from_str(config).map_err(yaml_error)?;
        project.validate()?;
        Ok(project)
    }

    pub fn write_new(&self, path: &Path) -> Result<(), ProjectError> {
        self.validate()?;
        let io_error = |source| ProjectError::Io {
            path: path.to_owned(),
            source,
        };
        if path.file_name().is_none() {
            return Err(io_error(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Missing project filename",
            )));
        }
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let config = serde_yaml_ng::to_string(self).map_err(|source| ProjectError::Yaml {
            path: path.to_owned(),
            source,
        })?;
        let mut temporary = NamedTempFile::new_in(directory).map_err(io_error)?;
        temporary.write_all(config.as_bytes()).map_err(io_error)?;
        temporary.flush().map_err(io_error)?;
        temporary.as_file().sync_all().map_err(io_error)?;
        temporary
            .persist_noclobber(path)
            .map_err(|failure| io_error(failure.error))?;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ProjectError> {
        validate_schema(self.schema_version)?;
        self.allocation_range()?;
        if self.name.trim().is_empty() {
            return Err(ProjectError::Invalid(
                "The project name is required".to_owned(),
            ));
        }

        let mut groups = HashMap::new();
        for group in &self.group_addresses {
            if group.id.trim().is_empty() || group.name.trim().is_empty() {
                return Err(ProjectError::Invalid(format!(
                    "Group address {:?} requires an ID and a name",
                    group.address
                )));
            }
            if groups.insert(group.id.as_str(), group).is_some() {
                return Err(ProjectError::Invalid(format!(
                    "Duplicate group address ID {:?}",
                    group.id
                )));
            }
            if let Some(dpt) = &group.dpt {
                validate_dpt(dpt, &group.id)?;
            }
        }
        self.group_address_context()?;
        self.validate_planning_links(&groups)?;
        if let Some(inventory) = &self.home_inventory {
            inventory.validate_references(&groups)?;
        }

        for binding in &self.home_assistant_bindings {
            if !binding
                .entity_id
                .split_once('.')
                .is_some_and(|(domain, object)| {
                    valid_entity_component(domain) && valid_entity_component(object)
                })
            {
                return Err(ProjectError::Invalid(format!(
                    "Invalid Home Assistant entity {:?}",
                    binding.entity_id
                )));
            }
            if binding.command.is_none() && binding.state.is_none() {
                return Err(ProjectError::Invalid(format!(
                    "Home Assistant entity {:?} requires a command or state binding",
                    binding.entity_id
                )));
            }
            for group_id in [
                binding
                    .command
                    .as_ref()
                    .map(|command| &command.group_address_id),
                binding.state.as_ref().map(|state| &state.group_address_id),
            ]
            .into_iter()
            .flatten()
            {
                if !groups.contains_key(group_id.as_str()) {
                    return Err(ProjectError::Invalid(format!(
                        "Home Assistant entity {:?} refers to unknown group address ID {group_id:?}",
                        binding.entity_id
                    )));
                }
            }
        }

        Ok(())
    }

    fn validate_planning_links(
        &self,
        groups: &HashMap<&str, &GroupAddress>,
    ) -> Result<(), ProjectError> {
        let mut points = HashMap::new();
        for point in &self.planning_points {
            if point.id.trim().is_empty() || point.name.trim().is_empty() {
                return Err(ProjectError::Invalid(
                    "A planning point requires an ID and a name".to_owned(),
                ));
            }
            if points.insert(point.id.as_str(), point.kind).is_some() {
                return Err(ProjectError::Invalid(format!(
                    "Duplicate planning point ID {:?}",
                    point.id
                )));
            }
            if point.kind == PlanningKind::Actuator && !point.buttons.is_empty() {
                return Err(ProjectError::Invalid(format!(
                    "Actuator {:?} cannot have buttons",
                    point.id
                )));
            }
            for button in &point.buttons {
                if button.id.trim().is_empty() || button.name.trim().is_empty() {
                    return Err(ProjectError::Invalid(format!(
                        "A button on switch {:?} requires an ID and a name",
                        point.id
                    )));
                }
                if points
                    .insert(button.id.as_str(), PlanningKind::Switch)
                    .is_some()
                {
                    return Err(ProjectError::Invalid(format!(
                        "Duplicate planning point ID {:?}",
                        button.id
                    )));
                }
            }
        }

        let mut pairs = HashSet::new();
        let mut assignments = HashMap::new();
        for link in &self.planning_links {
            let group_id = link.group_address_id.as_str();
            let group = groups.get(group_id).ok_or_else(|| {
                ProjectError::Invalid(format!(
                    "A planning link refers to unknown group address ID {group_id:?}"
                ))
            })?;
            let switching = group
                .dpt
                .as_deref()
                .and_then(|dpt| dpt.split_once('.'))
                .is_some_and(|(main, sub)| {
                    parse_decimal(main) == Some(1) && parse_decimal(sub) == Some(1)
                });
            if !switching {
                return Err(ProjectError::Invalid(format!(
                    "The planning link for group address {:?} requires DPT 1.001",
                    group.address
                )));
            }
            let switch_id = link.switch_id.as_str();
            let actuator_id = link.actuator_id.as_str();
            if !pairs.insert((switch_id, actuator_id)) {
                return Err(ProjectError::Invalid(format!(
                    "Duplicate planning link from {switch_id:?} to {actuator_id:?}"
                )));
            }
            for (id, kind) in [
                (switch_id, PlanningKind::Switch),
                (actuator_id, PlanningKind::Actuator),
            ] {
                require_planning_kind(points.get(id).copied(), id, kind)?;
                if let Some(previous) = assignments.insert(id, group_id)
                    && previous != group_id
                {
                    return Err(ProjectError::Invalid(format!(
                        "Planning point {id:?} uses conflicting group addresses {previous:?} and {group_id:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn add_point(&mut self, name: &str, kind: PlanningKind) -> Result<(), ProjectError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(ProjectError::Invalid(
                "The planning point name is required".to_owned(),
            ));
        }
        let fallback = match kind {
            PlanningKind::Switch => "schalter",
            PlanningKind::Actuator => "aktor",
        };
        let id = unique_id(name, fallback, |id| self.planning_endpoint(id).is_some());
        self.planning_points.push(PlanningPoint {
            id,
            name: name.to_owned(),
            kind,
            buttons: Vec::new(),
        });
        Ok(())
    }

    pub fn add_button(&mut self, switch_id: &str) -> Result<(), ProjectError> {
        let index = self
            .planning_points
            .iter()
            .position(|point| point.id == switch_id)
            .ok_or_else(|| unknown_planning_id(switch_id))?;
        let switch = &self.planning_points[index];
        require_planning_kind(Some(switch.kind), switch_id, PlanningKind::Switch)?;
        // The planning point itself represents Button 1, including in existing files.
        let (number, name) = (2_u64..)
            .map(|number| (number, format!("Button {number}")))
            .find(|(number, name)| {
                let legacy_name = format!("Taste {number}");
                !switch
                    .buttons
                    .iter()
                    .any(|button| button.name == *name || button.name == legacy_name)
            })
            .expect("A finite collection of buttons always has an unused number");
        let id = unique_id(&format!("{switch_id}-taste-{number}"), "taste", |id| {
            self.planning_endpoint(id).is_some()
        });
        self.planning_points[index]
            .buttons
            .push(PlanningButton { id, name });
        Ok(())
    }

    fn planning_endpoint(&self, id: &str) -> Option<(&PlanningPoint, Option<&PlanningButton>)> {
        self.planning_points.iter().find_map(|point| {
            if point.id == id {
                return Some((point, None));
            }
            point
                .buttons
                .iter()
                .find(|button| button.id == id)
                .map(|button| (point, Some(button)))
        })
    }

    pub fn connect(
        &mut self,
        switch_id: &str,
        actuator_id: &str,
        observed: &BTreeSet<u16>,
    ) -> Result<(), ProjectError> {
        self.validate()?;
        let (switch, button) = self
            .planning_endpoint(switch_id)
            .ok_or_else(|| unknown_planning_id(switch_id))?;
        require_planning_kind(Some(switch.kind), switch_id, PlanningKind::Switch)?;
        let (actuator, _) = self
            .planning_endpoint(actuator_id)
            .ok_or_else(|| unknown_planning_id(actuator_id))?;
        require_planning_kind(Some(actuator.kind), actuator_id, PlanningKind::Actuator)?;

        let mut switch_group = None;
        let mut actuator_group = None;
        for link in &self.planning_links {
            if link.switch_id == switch_id && link.actuator_id == actuator_id {
                return Ok(());
            }
            if link.switch_id == switch_id {
                switch_group = Some(link.group_address_id.as_str());
            }
            if link.actuator_id == actuator_id {
                actuator_group = Some(link.group_address_id.as_str());
            }
        }

        let group_address_id = match (switch_group, actuator_group) {
            (Some(first), Some(second)) if first != second => {
                return Err(ProjectError::Invalid(
                    "This button and function already belong to separate links. Choose an unassigned button or function."
                        .to_owned(),
                ));
            }
            (Some(id), _) | (_, Some(id)) => id.to_owned(),
            (None, None) => {
                let used = self.group_address_context()?;
                let address = self
                    .allocation_range()?
                    .find(|address| !used.contains_key(address) && !observed.contains(address))
                    .ok_or_else(|| ProjectError::Invalid("The address range is full".to_owned()))?;
                let name = match button {
                    Some(button) => {
                        format!("{} · {} → {}", switch.name, button.name, actuator.name)
                    }
                    None => format!("{} → {}", switch.name, actuator.name),
                };
                let id = unique_id(&name, "schaltgruppe", |id| {
                    self.group_addresses.iter().any(|group| group.id == id)
                });
                self.group_addresses.push(GroupAddress {
                    id: id.clone(),
                    address: format_group_address(address),
                    name,
                    dpt: Some("1.001".to_owned()),
                });
                id
            }
        };

        self.planning_links.push(PlanningLink {
            switch_id: switch_id.to_owned(),
            actuator_id: actuator_id.to_owned(),
            group_address_id,
        });
        Ok(())
    }

    fn allocation_range(&self) -> Result<std::ops::RangeInclusive<u16>, ProjectError> {
        let Some(allocation) = &self.allocation else {
            return Ok(DEFAULT_ALLOCATION_START..=DEFAULT_ALLOCATION_END);
        };
        let start = parse_group_address(&allocation.start)?;
        let end = parse_group_address(&allocation.end)?;
        if start > end {
            return Err(ProjectError::Invalid(
                "The address range starts after it ends".to_owned(),
            ));
        }
        Ok(start..=end)
    }

    pub fn group_address_context(&self) -> Result<BTreeMap<u16, &GroupAddress>, ProjectError> {
        let mut groups = BTreeMap::new();
        for group in &self.group_addresses {
            let address = parse_group_address(&group.address)?;
            if let Some(existing) = groups.insert(address, group) {
                return Err(ProjectError::Invalid(format!(
                    "Duplicate group address {:?} ({:?} and {:?})",
                    group.address, existing.id, group.id
                )));
            }
        }
        Ok(groups)
    }
}

impl HomeInventory {
    fn validate_references(
        &self,
        groups: &HashMap<&str, &GroupAddress>,
    ) -> Result<(), ProjectError> {
        let room_ids: HashSet<&str> = self.rooms.iter().map(|room| room.id.as_str()).collect();
        if room_ids.len() != self.rooms.len() || room_ids.contains("") {
            return Err(ProjectError::Invalid(
                "Imported rooms require unique IDs".to_owned(),
            ));
        }
        for binding in &self.home_assistant_bindings {
            if let Some(room_id) = &binding.room_id
                && !room_ids.contains(room_id.as_str())
            {
                return Err(ProjectError::Invalid(format!(
                    "An imported Home Assistant binding refers to unknown room {room_id:?}"
                )));
            }
            for target in &binding.targets {
                if let Some(dpt) = &target.configured_dpt {
                    validate_dpt(dpt, &target.group_address_id)?;
                }
            }
        }
        let registered = self
            .registered_groups
            .iter()
            .map(|group| &group.group_address_id);
        let observed = self
            .observed_groups
            .iter()
            .map(|group| &group.group_address_id);
        let source_groups = self
            .observed_devices
            .iter()
            .flat_map(|device| &device.group_address_ids);
        let configured = self.home_assistant_bindings.iter().flat_map(|binding| {
            binding
                .targets
                .iter()
                .map(|target| &target.group_address_id)
        });
        for id in registered
            .chain(observed)
            .chain(source_groups)
            .chain(configured)
        {
            if !groups.contains_key(id.as_str()) {
                return Err(ProjectError::Invalid(format!(
                    "The home inventory refers to unknown group address {id:?}"
                )));
            }
        }
        Ok(())
    }
}

pub(crate) fn format_group_address(address: u16) -> String {
    format!("{}/{}/{}", address >> 11, (address >> 8) & 7, address & 255)
}

/// Parses free-level, two-level and three-level forms of a KNX group address.
pub(crate) fn parse_group_address(value: &str) -> Result<u16, ProjectError> {
    let mut parts = value.split('/');
    let first = parts.next().and_then(parse_decimal);
    let second = parts.next();
    let third = parts.next();
    let address = match (first, second, third, parts.next()) {
        (Some(address), None, None, None) => Some(address),
        (Some(main @ 0..=31), Some(sub), None, None) => parse_decimal(sub)
            .filter(|&sub| sub <= 2047)
            .map(|sub| (main << 11) | sub),
        (Some(main @ 0..=31), Some(middle), Some(sub), None) => {
            match (parse_decimal(middle), parse_decimal(sub)) {
                (Some(middle @ 0..=7), Some(sub @ 0..=255)) => {
                    Some((main << 11) | (middle << 8) | sub)
                }
                _ => None,
            }
        }
        _ => None,
    };
    address
        .filter(|&address| address != 0)
        .ok_or_else(|| ProjectError::InvalidGroupAddress(value.to_owned()))
}

fn parse_decimal(value: &str) -> Option<u16> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

fn validate_schema(version: u32) -> Result<(), ProjectError> {
    if version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(ProjectError::UnsupportedSchema(version))
    }
}

fn validate_dpt(dpt: &str, group_id: &str) -> Result<(), ProjectError> {
    if !dpt.split_once('.').is_some_and(|(main, sub)| {
        parse_decimal(main).is_some_and(|main| main > 0)
            && (3..=5).contains(&sub.len())
            && parse_decimal(sub).is_some()
    }) {
        return Err(ProjectError::Invalid(format!(
            "Invalid DPT ID {dpt:?} for group address ID {group_id:?}"
        )));
    }
    Ok(())
}

fn valid_entity_component(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn deserialize_actions<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    // Mapping's YAML visitor rejects duplicate keys instead of taking the last action.
    serde_yaml_ng::Mapping::deserialize(deserializer)?
        .into_iter()
        .map(|(key, value)| match (key, value) {
            (serde_yaml_ng::Value::String(key), serde_yaml_ng::Value::String(value)) => {
                Ok((key, value))
            }
            _ => Err(serde::de::Error::custom(
                "Home Assistant action values and keys must be YAML strings",
            )),
        })
        .collect()
}

fn unknown_planning_id(id: &str) -> ProjectError {
    ProjectError::Invalid(format!("Unknown planning point {id:?}"))
}

fn require_planning_kind(
    kind: Option<PlanningKind>,
    id: &str,
    expected: PlanningKind,
) -> Result<(), ProjectError> {
    let actual = kind.ok_or_else(|| unknown_planning_id(id))?;
    if actual != expected {
        let kind = match expected {
            PlanningKind::Switch => "a switch",
            PlanningKind::Actuator => "an actuator",
        };
        return Err(ProjectError::Invalid(format!(
            "Planning point {id:?} must be {kind}"
        )));
    }
    Ok(())
}

fn unique_id(name: &str, fallback: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let mut base = String::new();
    let mut separator = false;
    for character in name.chars().flat_map(char::to_lowercase) {
        if !character.is_alphanumeric() {
            separator = true;
            continue;
        }
        if separator && !base.is_empty() {
            base.push('-');
        }
        separator = false;
        base.push(character);
    }
    if base.is_empty() {
        base.push_str(fallback);
    }
    if !is_taken(&base) {
        return base;
    }
    for suffix in 2_u64.. {
        let candidate = format!("{base}-{suffix}");
        if !is_taken(&candidate) {
            return candidate;
        }
    }
    unreachable!("A finite project always has an unused identifier")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_project_creation_keeps_one_complete_private_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("project.yaml");
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            ["First project", "Second project"]
                .map(|name| {
                    let path = &path;
                    let barrier = &barrier;
                    scope.spawn(move || {
                        let project = Project::new(name).unwrap();
                        barrier.wait();
                        (name, project.write_new(path))
                    })
                })
                .map(|handle| handle.join().unwrap())
        });
        let mut saved = Vec::new();
        for (name, result) in results {
            match result {
                Ok(()) => saved.push(name),
                Err(ProjectError::Io {
                    path: target,
                    source,
                }) => {
                    assert_eq!(target, path);
                    assert_eq!(source.kind(), io::ErrorKind::AlreadyExists);
                }
                Err(other) => panic!("Unexpected project creation error: {other}"),
            }
        }
        assert_eq!(saved.len(), 1);
        assert_eq!(Project::load(&path).unwrap().name, saved[0]);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn creation_requires_a_filename_and_reports_the_destination_on_failure() {
        let project = Project::new("Example").unwrap();
        assert!(matches!(
            project.write_new(Path::new(".")),
            Err(ProjectError::Io { path, source })
                if path == Path::new(".") && source.kind() == io::ErrorKind::InvalidInput
        ));

        let directory = tempfile::tempdir().unwrap();
        let occupied = directory.path().join("existing-directory");
        fs::create_dir(&occupied).unwrap();
        assert!(matches!(
            project.write_new(&occupied),
            Err(ProjectError::Io { path, .. }) if path == occupied
        ));
        assert!(occupied.is_dir());

        let missing_parent = directory.path().join("missing").join("project.yaml");
        assert!(matches!(
            project.write_new(&missing_parent),
            Err(ProjectError::Io { path, source })
                if path == missing_parent && source.kind() == io::ErrorKind::NotFound
        ));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn handles_supported_schema_and_unknown_dpt() {
        let mut project: Project = serde_yaml_ng::from_str(
            "schema_version: 1\nname: Haus\ngroup_addresses:\n  - id: licht\n    address: 8/0/1\n    name: Licht\n",
        )
        .unwrap();
        project.validate().unwrap();
        let address = parse_group_address("8/0/1").unwrap();
        assert!(
            project.group_address_context().unwrap()[&address]
                .dpt
                .is_none()
        );

        project.schema_version = 2;
        assert!(matches!(
            project.validate(),
            Err(ProjectError::UnsupportedSchema(2))
        ));
    }

    #[test]
    fn treats_different_display_forms_as_the_same_address() {
        let mut project = Project::new("Haus").unwrap();
        for (id, address) in [("first", "8/1/10"), ("second", "08/266")] {
            project.group_addresses.push(GroupAddress {
                id: id.to_owned(),
                address: address.to_owned(),
                name: id.to_owned(),
                dpt: Some("1.001".to_owned()),
            });
        }
        assert_eq!(parse_group_address("8/1/10").unwrap(), 16650);
        assert_eq!(parse_group_address("16650").unwrap(), 16650);
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("Duplicate")
        );
        for invalid in ["0/0/0", "32/0/1", "1/8/1", "1/0/256", "1/2048", "1/0/1/1"] {
            assert!(parse_group_address(invalid).is_err());
        }
    }

    #[test]
    fn validates_home_assistant_references() {
        let mut project: Project = serde_yaml_ng::from_str(
            r#"
schema_version: 1
name: Haus
group_addresses:
  - id: licht-befehl
    address: "8/0/1"
    name: Licht
    dpt: "1.001"
home_assistant_bindings:
  - entity_id: light.wohnzimmer
    command:
      group_address_id: licht-befehl
      actions:
        "0": light.turn_off
        "1": light.turn_on
"#,
        )
        .unwrap();
        project.validate().unwrap();

        project.group_addresses.clear();
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("licht-befehl")
        );
    }

    #[test]
    fn rejects_duplicate_action_keys() {
        let error = serde_yaml_ng::from_str::<HomeAssistantCommand>(
            "group_address_id: licht\nactions:\n  '0': light.turn_off\n  '0': light.turn_on\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("duplicate entry"));
    }

    #[test]
    fn allocates_first_available_group_and_reuses_it_for_either_endpoint() {
        let mut project = Project::new("Haus").unwrap();
        for (name, kind) in [
            ("Schalter Küche", PlanningKind::Switch),
            ("Schalter Küche", PlanningKind::Switch),
            ("Aktor Küche", PlanningKind::Actuator),
            ("Licht Flur", PlanningKind::Actuator),
        ] {
            project.add_point(name, kind).unwrap();
        }
        project.group_addresses.push(GroupAddress {
            id: "vorhanden".to_owned(),
            address: "15/0/2".to_owned(),
            name: "Vorhanden".to_owned(),
            dpt: None,
        });
        let observed = BTreeSet::from([parse_group_address("15/0/1").unwrap()]);
        project
            .connect("schalter-küche", "aktor-küche", &observed)
            .unwrap();
        project
            .connect("schalter-küche-2", "aktor-küche", &observed)
            .unwrap();
        project
            .connect("schalter-küche", "licht-flur", &observed)
            .unwrap();
        project
            .connect("schalter-küche", "aktor-küche", &observed)
            .unwrap();

        assert_eq!(project.group_addresses.len(), 2);
        assert_eq!(project.planning_links.len(), 3);
        let group = &project.group_addresses[1];
        assert_eq!(group.address, "15/0/3");
        assert_eq!(group.dpt.as_deref(), Some("1.001"));
        assert!(
            project
                .planning_links
                .iter()
                .all(|link| link.group_address_id == group.id)
        );
        project.validate().unwrap();
        project.group_addresses[1].dpt = Some("9.004".to_owned());
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("DPT 1.001")
        );
    }

    #[test]
    fn uses_a_separate_group_per_button_and_reuses_it_for_fan_out() {
        let mut project = Project::new("Haus").unwrap();
        for (name, kind) in [
            ("Schalter Küche", PlanningKind::Switch),
            ("Licht Küche", PlanningKind::Actuator),
            ("Licht Flur", PlanningKind::Actuator),
            ("Licht Tisch", PlanningKind::Actuator),
        ] {
            project.add_point(name, kind).unwrap();
        }
        project.add_button("schalter-küche").unwrap();
        assert_eq!(project.planning_points[0].buttons[0].name, "Button 2");
        let button = project.planning_points[0].buttons[0].id.clone();
        let observed = BTreeSet::new();
        project
            .connect("schalter-küche", "licht-küche", &observed)
            .unwrap();
        project
            .connect("schalter-küche", "licht-flur", &observed)
            .unwrap();
        project.connect(&button, "licht-tisch", &observed).unwrap();
        assert!(project.connect(&button, "licht-küche", &observed).is_err());
        assert!(project.add_button("licht-küche").is_err());

        assert_eq!(project.group_addresses.len(), 2);
        assert_eq!(project.planning_links.len(), 3);
        assert_eq!(
            project.planning_links[0].group_address_id,
            project.planning_links[1].group_address_id
        );
        assert_ne!(
            project.planning_links[0].group_address_id,
            project.planning_links[2].group_address_id
        );
        let yaml = serde_yaml_ng::to_string(&project).unwrap();
        Project::from_yaml(&yaml, Path::new("project.yaml")).unwrap();
    }

    #[test]
    fn allocates_button_ids_across_switch_and_actuator_ids() {
        let mut project = Project::new("Haus").unwrap();
        project.add_point("Schalter", PlanningKind::Switch).unwrap();
        project
            .add_point("Schalter Taste 2", PlanningKind::Actuator)
            .unwrap();
        project.add_button("schalter").unwrap();
        assert_eq!(
            project.planning_points[0].buttons[0].id,
            "schalter-taste-2-2"
        );
        project
            .add_point("Schalter Taste 2 2", PlanningKind::Actuator)
            .unwrap();
        project.validate().unwrap();

        project.planning_points[0].buttons[0].id = project.planning_points[1].id.clone();
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("Duplicate")
        );
    }

    #[test]
    fn retains_legacy_button_labels_without_reusing_the_button_number() {
        let mut project = Project::new("House").unwrap();
        project
            .add_point("Wall switch", PlanningKind::Switch)
            .unwrap();
        project.add_button("wall-switch").unwrap();
        project.planning_points[0].buttons[0].name = "Taste 2".to_owned();
        project.add_button("wall-switch").unwrap();
        let buttons = &project.planning_points[0].buttons;
        assert_eq!(buttons[0].name, "Taste 2");
        assert_eq!(buttons[1].name, "Button 3");
        assert_eq!(buttons[1].id, "wall-switch-taste-3");
    }

    #[test]
    fn refuses_wrong_endpoint_roles_and_combining_separate_groups() {
        let mut project = Project::new("Haus").unwrap();
        for (name, kind) in [
            ("Schalter A", PlanningKind::Switch),
            ("Schalter B", PlanningKind::Switch),
            ("Aktor A", PlanningKind::Actuator),
            ("Aktor B", PlanningKind::Actuator),
        ] {
            project.add_point(name, kind).unwrap();
        }
        project.allocation = Some(Allocation {
            start: "4/0/1".to_owned(),
            end: "4/0/2".to_owned(),
        });
        let observed = BTreeSet::new();
        project.connect("schalter-a", "aktor-a", &observed).unwrap();
        project.connect("schalter-b", "aktor-b", &observed).unwrap();
        assert_eq!(project.group_addresses[0].address, "4/0/1");
        assert!(project.connect("aktor-a", "schalter-a", &observed).is_err());
        assert!(project.connect("schalter-a", "aktor-b", &observed).is_err());
        assert_eq!(project.group_addresses.len(), 2);
        assert_eq!(project.planning_links.len(), 2);

        project.planning_links.push(PlanningLink {
            switch_id: "schalter-a".to_owned(),
            actuator_id: "aktor-b".to_owned(),
            group_address_id: project.group_addresses[0].id.clone(),
        });
        assert!(
            project
                .validate()
                .unwrap_err()
                .to_string()
                .contains("conflicting group addresses")
        );
    }
}
