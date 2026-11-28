use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use anyhow::{Context, Result};
use serde::Serialize;
use serde_yaml_ng::{Mapping, Value};

use crate::project::{Project, parse_group_address};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Project,
    Allocation,
    GroupAddress,
    PlanningPoint,
    PlanningButton,
    PlanningLink,
    HomeAssistantBindings,
    HomeInventory,
    Validation,
}

impl fmt::Display for Section {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Project => "project",
            Self::Allocation => "allocation",
            Self::GroupAddress => "group_address",
            Self::PlanningPoint => "planning_point",
            Self::PlanningButton => "planning_button",
            Self::PlanningLink => "planning_link",
            Self::HomeAssistantBindings => "home_assistant_bindings",
            Self::HomeInventory => "home_inventory",
            Self::Validation => "validation",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Location {
    pub section: Section,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub related_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<&'static str>,
}

impl Location {
    fn section(section: Section) -> Self {
        Self {
            section,
            id: None,
            related_id: None,
            field: None,
        }
    }

    fn item(section: Section, id: &str) -> Self {
        Self {
            id: Some(id.to_owned()),
            ..Self::section(section)
        }
    }

    fn link(switch_id: &str, actuator_id: &str) -> Self {
        Self {
            related_id: Some(actuator_id.to_owned()),
            ..Self::item(Section::PlanningLink, switch_id)
        }
    }

    fn at_field(&self, field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..self.clone()
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.section)?;
        if let Some(id) = &self.id {
            write!(formatter, "[{id:?}]")?;
        }
        if let Some(id) = &self.related_id {
            write!(formatter, "[{id:?}]")?;
        }
        if let Some(field) = self.field {
            write!(formatter, ".{field}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Serialize)]
pub struct Change {
    pub path: Location,
    pub kind: ChangeKind,
    pub before_yaml: Option<String>,
    pub after_yaml: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    ConcurrentEdit,
    AddAdd,
    DeleteEdit,
    Validation,
}

#[derive(Debug, Serialize)]
pub struct Conflict {
    pub path: Location,
    pub kind: ConflictKind,
    pub base_yaml: Option<String>,
    pub ours_yaml: Option<String>,
    pub theirs_yaml: Option<String>,
    pub detail: Option<String>,
}

impl Conflict {
    fn values(
        path: Location,
        kind: ConflictKind,
        base: Option<&Value>,
        ours: Option<&Value>,
        theirs: Option<&Value>,
    ) -> Result<Self> {
        Ok(Self {
            path,
            kind,
            base_yaml: yaml(base)?,
            ours_yaml: yaml(ours)?,
            theirs_yaml: yaml(theirs)?,
            detail: None,
        })
    }

    fn validation(path: Location, detail: String) -> Self {
        Self {
            path,
            kind: ConflictKind::Validation,
            base_yaml: None,
            ours_yaml: None,
            theirs_yaml: None,
            detail: Some(detail),
        }
    }
}

#[derive(Debug)]
// The caller takes ownership of a merged project for validation and persistence.
#[allow(clippy::large_enum_variant)]
pub enum MergeOutcome {
    Merged(Project),
    Conflicts(Vec<Conflict>),
}

type Fields = BTreeMap<&'static str, Value>;
type Records = BTreeMap<Location, Fields>;

#[derive(Default)]
struct Snapshot {
    records: Records,
    // Keep presentation order for existing records when assembling a merged project.
    order: Vec<Location>,
}

impl Snapshot {
    fn add(&mut self, path: Location, fields: Fields) {
        self.order.push(path.clone());
        self.records.insert(path, fields);
    }

    fn from_project(project: &Project) -> Result<Self> {
        project.validate()?;
        let mut snapshot = Self::default();
        snapshot.add(
            Location::section(Section::Project),
            Fields::from([
                (
                    "schema_version",
                    serde_yaml_ng::to_value(project.schema_version)?,
                ),
                ("name", text(&project.name)),
            ]),
        );
        if let Some(allocation) = &project.allocation {
            snapshot.add(
                Location::section(Section::Allocation),
                Fields::from([
                    ("start", text(&allocation.start)),
                    ("end", text(&allocation.end)),
                ]),
            );
        }
        for group in &project.group_addresses {
            snapshot.add(
                Location::item(Section::GroupAddress, &group.id),
                Fields::from([
                    ("name", text(&group.name)),
                    ("address", text(&group.address)),
                    ("dpt", group.dpt.as_deref().map_or(Value::Null, text)),
                ]),
            );
        }
        for point in &project.planning_points {
            snapshot.add(
                Location::item(Section::PlanningPoint, &point.id),
                Fields::from([
                    ("name", text(&point.name)),
                    ("kind", serde_yaml_ng::to_value(point.kind)?),
                ]),
            );
            for button in &point.buttons {
                snapshot.add(
                    Location::item(Section::PlanningButton, &button.id),
                    Fields::from([("name", text(&button.name)), ("owner_id", text(&point.id))]),
                );
            }
        }
        for link in &project.planning_links {
            snapshot.add(
                Location::link(&link.switch_id, &link.actuator_id),
                Fields::from([("group_address_id", text(&link.group_address_id))]),
            );
        }
        // Imported evidence and manually entered HA bindings are atomic snapshot fields.
        // Using YAML values preserves tags and keys that JSON cannot represent.
        if !project.home_assistant_bindings.is_empty() {
            snapshot.add(
                Location::section(Section::HomeAssistantBindings),
                Fields::from([(
                    "data",
                    serde_yaml_ng::to_value(&project.home_assistant_bindings)?,
                )]),
            );
        }
        if let Some(inventory) = &project.home_inventory {
            snapshot.add(
                Location::section(Section::HomeInventory),
                Fields::from([("data", serde_yaml_ng::to_value(inventory)?)]),
            );
        }
        Ok(snapshot)
    }
}

pub fn diff(old: &Project, new: &Project) -> Result<Vec<Change>> {
    let old = Snapshot::from_project(old).context("Validate the original project")?;
    let new = Snapshot::from_project(new).context("Validate the updated project")?;
    let keys: BTreeSet<_> = old.records.keys().chain(new.records.keys()).collect();
    let mut changes = Vec::new();
    for path in keys {
        let before = old.records.get(path);
        let after = new.records.get(path);
        if let (Some(before), Some(after)) = (before, after) {
            for (&field, value) in before {
                let updated = &after[field];
                if !equal_field(path.section, field, value, updated) {
                    changes.push(Change {
                        path: path.at_field(field),
                        kind: ChangeKind::Modified,
                        before_yaml: yaml(Some(value))?,
                        after_yaml: yaml(Some(updated))?,
                    });
                }
            }
        } else {
            changes.push(Change {
                path: path.clone(),
                kind: if before.is_some() {
                    ChangeKind::Removed
                } else {
                    ChangeKind::Added
                },
                before_yaml: record_yaml(before)?,
                after_yaml: record_yaml(after)?,
            });
        }
    }
    Ok(changes)
}

pub fn merge(base: &Project, ours: &Project, theirs: &Project) -> Result<MergeOutcome> {
    let base = Snapshot::from_project(base).context("Validate the common base project")?;
    let ours = Snapshot::from_project(ours).context("Validate the local project")?;
    let theirs = Snapshot::from_project(theirs).context("Validate the other project")?;
    let keys: BTreeSet<_> = base
        .records
        .keys()
        .chain(ours.records.keys())
        .chain(theirs.records.keys())
        .collect();
    let mut merged = Records::new();
    let mut conflicts = Vec::new();
    for path in keys {
        let first = base.records.get(path);
        let local = ours.records.get(path);
        let remote = theirs.records.get(path);
        if let (Some(first), Some(local), Some(remote)) = (first, local, remote) {
            let mut record = Fields::new();
            for (&field, value) in first {
                let ours = &local[field];
                let theirs = &remote[field];
                let equal =
                    |left: &Value, right: &Value| equal_field(path.section, field, left, right);
                if equal(ours, theirs) || equal(value, theirs) {
                    record.insert(field, ours.clone());
                } else if equal(value, ours) {
                    record.insert(field, theirs.clone());
                } else {
                    conflicts.push(Conflict::values(
                        path.at_field(field),
                        ConflictKind::ConcurrentEdit,
                        Some(value),
                        Some(ours),
                        Some(theirs),
                    )?);
                }
            }
            merged.insert(path.clone(), record);
            continue;
        }
        let equal = |left, right| equal_record(path.section, left, right);
        let chosen = if equal(local, remote) || equal(first, remote) {
            local
        } else if equal(first, local) {
            remote
        } else {
            let kind = if first.is_none() {
                ConflictKind::AddAdd
            } else {
                ConflictKind::DeleteEdit
            };
            conflicts.push(Conflict {
                path: path.clone(),
                kind,
                base_yaml: record_yaml(first)?,
                ours_yaml: record_yaml(local)?,
                theirs_yaml: record_yaml(remote)?,
                detail: None,
            });
            continue;
        };
        if let Some(chosen) = chosen {
            merged.insert(path.clone(), chosen.clone());
        }
    }
    if !conflicts.is_empty() {
        return Ok(MergeOutcome::Conflicts(conflicts));
    }
    assemble(merged, ours.order.iter().chain(&theirs.order))
}

fn assemble<'a>(
    mut records: Records,
    order: impl Iterator<Item = &'a Location>,
) -> Result<MergeOutcome> {
    let mut document = Mapping::new();
    let mut groups = Vec::new();
    let mut points = Vec::new();
    let mut point_indices = BTreeMap::new();
    let mut deferred_buttons = Vec::new();
    let mut links = Vec::new();
    for location in order {
        let Some(mut fields) = records.remove(location) else {
            continue;
        };
        let id = location.id.as_deref().unwrap_or_default();
        match location.section {
            Section::Project => document.extend(mapping(&fields)),
            Section::Allocation => {
                document.insert(text("allocation"), record_value(&fields));
            }
            Section::GroupAddress => {
                fields.insert("id", text(id));
                groups.push(record_value(&fields));
            }
            Section::PlanningPoint => {
                point_indices.insert(id, points.len());
                fields.insert("id", text(id));
                points.push(mapping(&fields));
            }
            Section::PlanningButton => {
                let owner = fields
                    .remove("owner_id")
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .context("The merged button has no owner ID")?;
                fields.insert("id", text(id));
                deferred_buttons.push((location, owner, record_value(&fields)));
            }
            Section::PlanningLink => {
                fields.insert("switch_id", text(id));
                fields.insert(
                    "actuator_id",
                    text(location.related_id.as_deref().unwrap_or_default()),
                );
                links.push(record_value(&fields));
            }
            Section::HomeAssistantBindings | Section::HomeInventory => {
                let data = fields
                    .remove("data")
                    .context("Missing merged project data")?;
                document.insert(text(&location.section.to_string()), data);
            }
            Section::Validation => unreachable!("validation paths do not carry project data"),
        }
    }
    let mut conflicts = Vec::new();
    let mut button_lists: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    for (path, owner, button) in deferred_buttons {
        if let Some(&index) = point_indices.get(owner.as_str()) {
            button_lists.entry(index).or_default().push(button);
        } else {
            conflicts.push(Conflict::validation(
                path.at_field("owner_id"),
                format!("The merged button refers to planning point {owner:?}, which was deleted."),
            ));
        }
    }
    if !conflicts.is_empty() {
        return Ok(MergeOutcome::Conflicts(conflicts));
    }
    for (index, buttons) in button_lists {
        points[index].insert(text("buttons"), Value::Sequence(buttons));
    }
    document.insert(text("group_addresses"), Value::Sequence(groups));
    document.insert(
        text("planning_points"),
        Value::Sequence(points.into_iter().map(Value::Mapping).collect()),
    );
    document.insert(text("planning_links"), Value::Sequence(links));
    let project: Project = serde_yaml_ng::from_value(Value::Mapping(document))
        .context("Assemble the merged project")?;
    if let Err(error) = project.validate() {
        return Ok(MergeOutcome::Conflicts(vec![Conflict::validation(
            Location::section(Section::Validation),
            error.to_string(),
        )]));
    }
    Ok(MergeOutcome::Merged(project))
}

fn equal_record(section: Section, left: Option<&Fields>, right: Option<&Fields>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => {
            left.len() == right.len()
                && left.iter().all(|(&field, value)| {
                    right
                        .get(field)
                        .is_some_and(|other| equal_field(section, field, value, other))
                })
        }
        _ => false,
    }
}

fn equal_field(section: Section, field: &str, left: &Value, right: &Value) -> bool {
    if left == right {
        return true;
    }
    let (Some(left), Some(right)) = (left.as_str(), right.as_str()) else {
        return false;
    };
    match (section, field) {
        (Section::GroupAddress, "address") | (Section::Allocation, "start" | "end") => {
            parse_group_address(left)
                .ok()
                .zip(parse_group_address(right).ok())
                .is_some_and(|(first, second)| first == second)
        }
        (Section::GroupAddress, "dpt") => dpt_parts(left)
            .zip(dpt_parts(right))
            .is_some_and(|(first, second)| first == second),
        _ => false,
    }
}

fn dpt_parts(value: &str) -> Option<(u16, u16)> {
    let (main, sub) = value.split_once('.')?;
    Some((main.parse().ok()?, sub.parse().ok()?))
}

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

fn mapping(fields: &Fields) -> Mapping {
    fields
        .iter()
        .map(|(field, value)| (text(field), value.clone()))
        .collect()
}

fn record_value(fields: &Fields) -> Value {
    Value::Mapping(mapping(fields))
}

fn yaml(value: Option<&Value>) -> Result<Option<String>> {
    value
        .map(serde_yaml_ng::to_string)
        .transpose()
        .context("Serialize a change as YAML")
}

fn record_yaml(record: Option<&Fields>) -> Result<Option<String>> {
    let record = record.map(record_value);
    yaml(record.as_ref())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::project::{GroupAddress, HomeAssistantBinding, HomeAssistantState};

    const BASE: &str = r#"
schema_version: 1
name: House
group_addresses:
  - { id: spare, address: '4/0/20', name: Spare, dpt: '9.001' }
  - { id: switch-group, address: '4/0/21', name: Switching, dpt: '1.001' }
planning_points:
  - id: front
    kind: switch
    name: Front door
    buttons:
      - { id: small-key, name: Small key }
  - { id: back, kind: switch, name: Back door }
  - { id: relay, kind: actuator, name: Relay }
planning_links:
  - { switch_id: small-key, actuator_id: relay, group_address_id: switch-group }
"#;

    fn base_project() -> Project {
        Project::from_yaml(BASE, Path::new("test-project.yaml")).unwrap()
    }

    #[test]
    fn reports_fields_by_stable_id_and_ignores_equivalent_addresses_and_reordering() -> Result<()> {
        let base = base_project();
        let mut edited = base_project();
        edited.group_addresses[0].address = "8212".to_owned();
        edited.group_addresses[0].dpt = Some("09.001".to_owned());
        edited.group_addresses.reverse();
        edited.planning_points.swap(0, 1);
        assert!(diff(&base, &edited)?.is_empty());
        edited.planning_points[1].buttons[0].name = "Reading light".to_owned();
        let changes = diff(&base, &edited)?;
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0].path,
            Location::item(Section::PlanningButton, "small-key").at_field("name")
        );
        assert_eq!(changes[0].kind, ChangeKind::Modified);
        assert_eq!(changes[0].after_yaml.as_deref(), Some("Reading light\n"));
        Ok(())
    }

    #[test]
    fn merges_independent_fields_and_preserves_local_order_and_link_identity() -> Result<()> {
        let base = base_project();
        let mut ours = base_project();
        let mut theirs = base_project();
        ours.group_addresses[0].name = "Temperature".to_owned();
        let moved = ours.planning_points[0].buttons.pop().unwrap();
        ours.planning_points[1].buttons.push(moved);
        ours.planning_points.swap(0, 1);
        theirs.group_addresses[0].address = "4/0/22".to_owned();
        theirs.planning_points[0].buttons[0].name = "Second key".to_owned();
        theirs.planning_links[0].group_address_id = "extra-group".to_owned();
        theirs.group_addresses.push(GroupAddress {
            id: "extra-group".to_owned(),
            address: "4/0/23".to_owned(),
            name: "Extra switching".to_owned(),
            dpt: Some("1.001".to_owned()),
        });
        let MergeOutcome::Merged(project) = merge(&base, &ours, &theirs)? else {
            panic!("independent edits should merge");
        };
        assert_eq!(project.group_addresses[0].name, "Temperature");
        assert_eq!(project.group_addresses[0].address, "4/0/22");
        assert_eq!(project.planning_points[0].id, "back");
        assert_eq!(project.planning_points[0].buttons[0].id, "small-key");
        assert_eq!(project.planning_points[0].buttons[0].name, "Second key");
        assert_eq!(project.planning_links[0].group_address_id, "extra-group");
        Ok(())
    }

    #[test]
    fn reports_same_field_edit_delete_edit_and_add_add_conflicts() -> Result<()> {
        let base = base_project();
        let mut ours = base_project();
        let mut theirs = base_project();
        ours.name = "North house".to_owned();
        theirs.name = "South house".to_owned();
        ours.group_addresses.remove(0);
        theirs.group_addresses[0].name = "Edited spare".to_owned();
        for (project, address) in [(&mut ours, "4/0/22"), (&mut theirs, "4/0/23")] {
            project.group_addresses.push(GroupAddress {
                id: "added".to_owned(),
                address: address.to_owned(),
                name: "New group".to_owned(),
                dpt: None,
            });
        }
        let MergeOutcome::Conflicts(conflicts) = merge(&base, &ours, &theirs)? else {
            panic!("competing changes should conflict");
        };
        assert_eq!(
            conflicts
                .iter()
                .map(|conflict| conflict.kind)
                .collect::<Vec<_>>(),
            [
                ConflictKind::ConcurrentEdit,
                ConflictKind::AddAdd,
                ConflictKind::DeleteEdit
            ]
        );
        assert_eq!(conflicts[0].base_yaml.as_deref(), Some("House\n"));
        assert_eq!(conflicts[2].path.id.as_deref(), Some("spare"));
        assert_eq!(conflicts[2].ours_yaml, None);
        Ok(())
    }

    #[test]
    fn validates_the_combined_graph_and_detects_a_cross_branch_address_collision() -> Result<()> {
        let base = base_project();
        let mut ours = base_project();
        let mut theirs = base_project();
        ours.group_addresses[0].address = "4/0/22".to_owned();
        // 4/0/22 is 8214. The branches individually accept the equivalent inputs.
        theirs.group_addresses[1].address = "8214".to_owned();
        let MergeOutcome::Conflicts(collisions) = merge(&base, &ours, &theirs)? else {
            panic!("the combined group address is not unique");
        };
        assert_eq!(collisions[0].kind, ConflictKind::Validation);

        ours.group_addresses.remove(0);
        theirs = base_project();
        // A new binding can refer to a pre-existing group that the other branch deletes.
        theirs.home_assistant_bindings.push(HomeAssistantBinding {
            entity_id: "sensor.temperature".to_owned(),
            command: None,
            state: Some(HomeAssistantState {
                group_address_id: "spare".to_owned(),
                respond_to_read: false,
            }),
        });
        let MergeOutcome::Conflicts(conflicts) = merge(&base, &ours, &theirs)? else {
            panic!("the new binding should not refer to a deleted group");
        };
        assert_eq!(conflicts[0].kind, ConflictKind::Validation);
        Ok(())
    }

    #[test]
    fn keeps_yaml_inventory_values_through_diff_merge_and_json_reporting() -> Result<()> {
        let base = base_project();
        let ours = Project::from_yaml(
            &format!(
                "{BASE}{}",
                r#"
home_inventory:
  home_assistant_bindings:
    - platform: sensor
      yaml_item: 1
      settings:
        sample:
          42: !measurement kelvins
"#
            ),
            Path::new("inventory.yaml"),
        )?;
        let mut theirs = base_project();
        theirs.name = "Renamed house".to_owned();
        let changes = diff(&base, &ours)?;
        assert!(serde_json::to_string(&changes)?.contains("!measurement"));
        let MergeOutcome::Merged(project) = merge(&base, &ours, &theirs)? else {
            panic!("a project rename can merge with inventory updates");
        };
        assert_eq!(project.name, "Renamed house");
        let old = ours
            .home_inventory
            .unwrap()
            .home_assistant_bindings
            .remove(0)
            .settings;
        let new = project
            .home_inventory
            .unwrap()
            .home_assistant_bindings
            .remove(0)
            .settings;
        assert_eq!(old, new);
        Ok(())
    }
}
