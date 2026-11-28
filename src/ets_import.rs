use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::File;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Serialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;
use zip::ZipArchive;

use crate::ets_archive_crypto::Ets6Password;
use crate::project::{
    GroupAddress, HomeInventory, ImportedRoom, Project, RegisteredKnxDevice, RegisteredKnxGroup,
    RegisteredKnxObject, format_group_address,
};

pub const MAX_ARCHIVE_SIZE: usize = 128 * 1024 * 1024;
const MAX_XML_SIZE: u64 = 40 * 1024 * 1024;
const MAX_TOTAL_XML_SIZE: u64 = 96 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 8192;
const MAX_XML_DEPTH: usize = 128;

pub struct EtsImport {
    pub project: Project,
    pub report: EtsImportReport,
}

#[derive(Debug, Default, Serialize)]
pub struct EtsImportReport {
    pub source_project_id: String,
    pub source_tool_version: Option<String>,
    pub source_group_address_style: Option<String>,
    pub group_addresses: usize,
    pub groups_with_dpt: usize,
    pub group_ranges: usize,
    pub areas: usize,
    pub lines: usize,
    pub segments: usize,
    pub devices: usize,
    pub parked_devices: usize,
    pub communication_objects: usize,
    pub group_links: usize,
    pub building_spaces: usize,
    pub rooms: usize,
    pub functions: usize,
    pub warnings: Vec<String>,
}

pub fn read_project(path: &Path, password: Option<&str>) -> Result<EtsImport> {
    let input = File::open(path).with_context(|| format!("Open ETS project {}", path.display()))?;
    ensure!(
        input.metadata()?.len() <= MAX_ARCHIVE_SIZE as u64,
        "ETS archive exceeds the size limit"
    );
    read_archive(input, password)
}

pub fn read_project_bytes(bytes: &[u8]) -> Result<EtsImport> {
    ensure!(
        bytes.len() <= MAX_ARCHIVE_SIZE,
        "ETS archive exceeds the size limit"
    );
    read_archive(Cursor::new(bytes), None)
}

fn read_archive(input: impl Read + Seek, password: Option<&str>) -> Result<EtsImport> {
    let mut archive = ZipArchive::new(input).context("Invalid ETS project ZIP archive")?;
    let contents = archive_contents(&archive)?;
    let Some((project_id, index)) = contents.protected else {
        return read_documents(&mut archive, contents.documents, contents.directory, None);
    };
    ensure!(
        contents.documents.is_empty(),
        "ETS archive mixes unprotected project XML with a protected project archive"
    );
    let password = password.context("This ETS project is password-protected. Supply its project password through standard input with --password-stdin.")?;
    let inner = read_plain_entry(&mut archive, index, MAX_ARCHIVE_SIZE as u64)
        .context("Read the protected ETS project container")?;
    let mut inner =
        ZipArchive::new(Cursor::new(inner)).context("Invalid protected ETS project ZIP archive")?;
    let contents = archive_contents(&inner)?;
    ensure!(
        contents.protected.is_none(),
        "Protected ETS archive contains another nested project archive"
    );
    ensure!(
        contents
            .directory
            .as_ref()
            .is_none_or(|directory| directory == &project_id),
        "Protected ETS project directory ID does not match its outer archive name"
    );
    let password = Ets6Password::new(password)?;
    read_documents(
        &mut inner,
        contents.documents,
        Some(project_id),
        Some(&password),
    )
}

#[derive(Default)]
struct ArchiveContents {
    documents: BTreeMap<Document, usize>,
    directory: Option<String>,
    protected: Option<(String, usize)>,
}

fn archive_contents(archive: &ZipArchive<impl Read + Seek>) -> Result<ArchiveContents> {
    ensure!(
        archive.len() <= MAX_ZIP_ENTRIES,
        "ETS archive has too many entries"
    );
    ensure!(
        !archive.has_duplicate_names(),
        "ETS archive contains duplicate ZIP entry names"
    );
    let mut contents = ArchiveContents::default();
    for index in 0..archive.len() {
        let file = archive
            .by_index_data(index)
            .context("Read ETS archive directory")?;
        let name = file.name().context("Read ETS archive entry name")?;
        if let Some(id) = name.strip_suffix(".zip").filter(|id| project_folder(id)) {
            ensure!(
                contents.protected.is_none(),
                "ETS archive contains several protected projects"
            );
            contents.protected = Some((id.to_owned(), index));
            continue;
        }
        let (folder, document) = match name.split_once('/') {
            Some((folder, document)) if project_folder(folder) && !document.contains('/') => {
                (Some(folder), document)
            }
            Some(_) => continue,
            None => (None, name.as_ref()),
        };
        let document = if document.eq_ignore_ascii_case("project.xml") {
            Document::ProjectInformation
        } else if let Some(number) = document
            .strip_suffix(".xml")
            .and_then(|stem| stem.parse().ok())
        {
            Document::Installation(number)
        } else {
            continue;
        };
        if let Some(folder) = folder {
            ensure!(
                contents.directory.is_some() || contents.documents.is_empty(),
                "ETS archive contains incompatible project layouts"
            );
            let directory = contents.directory.get_or_insert_with(|| folder.to_owned());
            ensure!(directory == folder, "ETS archive contains several projects");
        } else {
            ensure!(
                contents.directory.is_none(),
                "ETS archive contains incompatible project layouts"
            );
        }
        ensure!(
            contents.documents.insert(document, index).is_none(),
            "Duplicate ETS project document"
        );
    }
    Ok(contents)
}

fn read_documents(
    archive: &mut ZipArchive<impl Read + Seek>,
    documents: BTreeMap<Document, usize>,
    expected_project_id: Option<String>,
    password: Option<&Ets6Password>,
) -> Result<EtsImport> {
    ensure!(
        documents.contains_key(&Document::ProjectInformation),
        "ETS project metadata XML is missing"
    );
    ensure!(
        documents
            .keys()
            .any(|doc| matches!(doc, Document::Installation(_))),
        "ETS project installation XML is missing"
    );

    let mut raw = RawProject::default();
    let mut total_bytes = 0;
    for (document, index) in documents {
        let name = archive
            .by_index_data(index)
            .context("Read ETS archive directory")?
            .name()
            .context("Read ETS archive entry name")?
            .into_owned();
        let limit = MAX_XML_SIZE.min(MAX_TOTAL_XML_SIZE - total_bytes);
        let xml = Zeroizing::new(
            match password {
                Some(password) => password.read_entry(archive, index, limit),
                None => read_plain_entry(archive, index, limit),
            }
            .with_context(|| format!("Read {name:?}"))?,
        );
        total_bytes += xml.len() as u64;
        raw.read_document(&xml, document)
            .with_context(|| format!("Parse {name:?}"))?;
    }
    if let Some(project_id) = expected_project_id {
        ensure!(
            raw.project_id.as_deref() == Some(project_id.as_str()),
            "ETS project XML ID does not match its archive project ID"
        );
    }
    raw.finish()
}

fn read_plain_entry(
    archive: &mut ZipArchive<impl Read + Seek>,
    index: usize,
    limit: u64,
) -> Result<Vec<u8>> {
    let metadata = archive
        .by_index_data(index)
        .context("Read ETS archive directory")?;
    ensure!(
        !metadata.encrypted(),
        "ETS ZIP entry uses an unsupported encryption layout"
    );
    ensure!(
        metadata.size() <= limit,
        "ETS archive entry exceeds the size limit"
    );
    let file = archive.by_index(index).context("Open ETS ZIP entry")?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .context("Read ETS ZIP entry")?;
    ensure!(
        bytes.len() as u64 <= limit,
        "ETS archive entry exceeds the size limit"
    );
    Ok(bytes)
}

fn project_folder(name: &str) -> bool {
    name.strip_prefix("P-")
        .is_some_and(|id| id.len() == 4 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Document {
    ProjectInformation,
    Installation(u16),
}

#[derive(Clone, Copy)]
enum Node {
    Root,
    Project,
    Installations,
    Installation(u16),
    Topology,
    Area(usize),
    Line(usize),
    Segment(usize),
    Device(usize),
    Object(usize),
    GroupAddresses,
    GroupRange(usize),
    Spaces,
    Space(usize),
    Function(usize),
    Other,
}

#[derive(Default)]
struct RawProject {
    project_id: Option<String>,
    name: Option<String>,
    tool_version: Option<String>,
    group_style: Option<String>,
    installations: BTreeSet<u16>,
    group_addresses: Vec<RawGroup>,
    ranges: Vec<Value>,
    areas: Vec<Area>,
    lines: Vec<Line>,
    segments: Vec<Segment>,
    devices: Vec<Device>,
    objects: Vec<Object>,
    spaces: Vec<Space>,
    functions: Vec<Function>,
}

struct RawGroup {
    id: String,
    address: u16,
    name: Option<String>,
    dpt: Option<String>,
    security: Option<String>,
    range_id: Option<String>,
    description: Option<String>,
}

#[derive(Serialize)]
struct Area {
    id: String,
    installation: u16,
    address: u8,
    name: Option<String>,
}

#[derive(Serialize)]
struct Line {
    id: String,
    area_id: String,
    area_address: u8,
    address: u8,
    name: Option<String>,
    medium_ref: Option<String>,
}

#[derive(Serialize)]
struct Segment {
    id: String,
    line_id: String,
    number: Option<u16>,
    name: Option<String>,
    medium_ref: Option<String>,
}

#[derive(Serialize)]
struct Device {
    id: String,
    line_id: String,
    segment_id: Option<String>,
    individual_address: Option<String>,
    name: Option<String>,
    product_ref: Option<String>,
    hardware_program_ref: Option<String>,
    application_program_ref: Option<String>,
}

struct Object {
    device: usize,
    id: String,
    text: Option<String>,
    function_text: Option<String>,
    number: Option<u16>,
    object_size: Option<String>,
    flags: BTreeMap<&'static str, String>,
    dpts: Option<String>,
    channel: Option<String>,
    links: Vec<(String, &'static str)>,
}

#[derive(Serialize)]
struct Space {
    id: String,
    kind: Option<String>,
    name: Option<String>,
    parent_id: Option<String>,
    device_ids: Vec<String>,
}

#[derive(Serialize)]
struct Function {
    id: String,
    space_id: String,
    name: Option<String>,
    kind: Option<String>,
    group_links: Vec<Value>,
}

impl RawProject {
    fn read_document(&mut self, bytes: &[u8], document: Document) -> Result<()> {
        let mut xml =
            Reader::from_str(std::str::from_utf8(bytes).context("ETS project XML must be UTF-8")?);
        let mut stack = Vec::new();
        let mut saw_root = false;
        let mut saw_project = false;
        let mut version = XmlVersion::Implicit1_0;
        loop {
            let event = xml.read_event()?;
            match event {
                Event::Start(ref element) | Event::Empty(ref element) => {
                    ensure!(
                        stack.len() < MAX_XML_DEPTH,
                        "ETS XML exceeds the nesting limit"
                    );
                    if stack.is_empty() {
                        ensure!(!saw_root, "ETS XML has several root elements");
                        saw_root = true;
                    }
                    let node = self.read_element(element, version, &stack, document)?;
                    if matches!(node, Node::Project) {
                        ensure!(!saw_project, "ETS XML contains duplicate project elements");
                        saw_project = true;
                    }
                    if matches!(event, Event::Start(_)) {
                        stack.push(node);
                    }
                }
                Event::End(_) => {
                    ensure!(stack.pop().is_some(), "Unexpected ETS XML closing element");
                }
                Event::Decl(declaration) => version = declaration.xml_version()?,
                Event::DocType(_) => bail!("DTD is not allowed in ETS project XML"),
                Event::GeneralRef(reference) => {
                    ensure!(!stack.is_empty(), "Unexpected content outside ETS XML root");
                    quick_xml::escape::unescape(&format!("&{};", reference.as_ref()))?;
                }
                Event::Text(text) if stack.is_empty() => {
                    ensure!(
                        text.as_ref().bytes().all(|byte| byte.is_ascii_whitespace()),
                        "Unexpected content outside ETS XML root"
                    );
                }
                Event::CData(_) if stack.is_empty() => {
                    bail!("Unexpected content outside ETS XML root")
                }
                Event::Eof => break,
                _ => {}
            }
        }
        ensure!(
            stack.is_empty() && saw_project,
            "Incomplete ETS project XML"
        );
        Ok(())
    }

    fn read_element(
        &mut self,
        element: &BytesStart<'_>,
        version: XmlVersion,
        stack: &[Node],
        document: Document,
    ) -> Result<Node> {
        let parent = stack.last().copied();
        let local_name = element.local_name();
        let tag = local_name.as_ref();
        let wanted: &[&str] = match (parent, tag) {
            (None, "KNX") => &["ToolVersion"],
            (None, _) => bail!("Expected a KNX XML root element"),
            (Some(Node::Root), "Project") => &["Id"],
            (Some(Node::Project), "ProjectInformation") => &["Name", "GroupAddressStyle"],
            (Some(Node::Topology), "Area") => &["Id", "Address", "Name"],
            (Some(Node::Area(_)), "Line") => &["Id", "Address", "Name", "MediumTypeRefId"],
            (Some(Node::Line(_)), "Segment") => &["Id", "Number", "Name", "MediumTypeRefId"],
            (_, "DeviceInstance") if stack.iter().any(|node| matches!(node, Node::Line(_))) => &[
                "Id",
                "Address",
                "Name",
                "ProductRefId",
                "Hardware2ProgramRefId",
                "ApplicationProgramRefId",
            ],
            (_, "ComObjectInstanceRef")
                if stack.iter().any(|node| matches!(node, Node::Device(_))) =>
            {
                &[
                    "Id",
                    "RefId",
                    "Text",
                    "FunctionText",
                    "Number",
                    "ObjectSize",
                    "DatapointType",
                    "ChannelId",
                    "Links",
                    "CommunicationFlag",
                    "ReadFlag",
                    "WriteFlag",
                    "TransmitFlag",
                    "UpdateFlag",
                    "ReadOnInitFlag",
                    "Priority",
                    "IsActive",
                ]
            }
            (_, "Send" | "Receive") if stack.iter().any(|node| matches!(node, Node::Object(_))) => {
                &["GroupAddressRefId"]
            }
            (Some(Node::GroupAddresses | Node::GroupRange(_)), "GroupRange") => {
                &["Id", "RangeStart", "RangeEnd", "Name"]
            }
            (Some(Node::GroupAddresses | Node::GroupRange(_)), "GroupAddress") => &[
                "Id",
                "Address",
                "Name",
                "Description",
                "DatapointType",
                "Security",
            ],
            (Some(Node::Spaces | Node::Space(_)), "Space" | "BuildingPart") => {
                &["Id", "Type", "Name"]
            }
            (Some(Node::Space(_)), "DeviceInstanceRef") => &["RefId"],
            (Some(Node::Space(_)), "Function") => &["Id", "Type", "Name"],
            (Some(Node::Function(_)), "GroupAddressRef") => &["RefId", "Role", "Name"],
            _ => &[],
        };
        let mut attrs = attributes(element, wanted, version)?;
        let node = match (parent, tag) {
            (None, "KNX") => {
                if document == Document::ProjectInformation {
                    self.tool_version = attrs.remove("ToolVersion");
                }
                Node::Root
            }
            (Some(Node::Root), "Project") => {
                let id = present(&mut attrs, "Id")?;
                ensure!(project_folder(&id), "Invalid ETS project ID {id:?}");
                if let Some(existing) = &self.project_id {
                    ensure!(existing == &id, "Conflicting project IDs in ETS archive");
                } else {
                    self.project_id = Some(id);
                }
                Node::Project
            }
            (Some(Node::Project), "ProjectInformation") => {
                ensure!(
                    document == Document::ProjectInformation && self.name.is_none(),
                    "Duplicate ETS project metadata"
                );
                self.name = Some(present(&mut attrs, "Name")?);
                self.group_style = attrs.remove("GroupAddressStyle");
                Node::Other
            }
            (Some(Node::Project), "Installations") => Node::Installations,
            (Some(Node::Installations), "Installation") => {
                let Document::Installation(number) = document else {
                    bail!("Unexpected inline ETS installation");
                };
                ensure!(
                    self.installations.insert(number),
                    "Duplicate ETS installation {number}"
                );
                Node::Installation(number)
            }
            (Some(Node::Installation(_)), "Topology") => Node::Topology,
            (Some(Node::Topology), "Area") => {
                let installation = stack
                    .iter()
                    .find_map(|node| match node {
                        Node::Installation(number) => Some(*number),
                        _ => None,
                    })
                    .context("ETS topology has no installation")?;
                self.areas.push(Area {
                    id: present(&mut attrs, "Id")?,
                    installation,
                    address: bounded(&mut attrs, "Address", 15)? as u8,
                    name: attrs.remove("Name"),
                });
                Node::Area(self.areas.len() - 1)
            }
            (Some(Node::Area(index)), "Line") => {
                let area = &self.areas[index];
                self.lines.push(Line {
                    id: present(&mut attrs, "Id")?,
                    area_id: area.id.clone(),
                    area_address: area.address,
                    address: bounded(&mut attrs, "Address", 15)? as u8,
                    name: attrs.remove("Name"),
                    medium_ref: attrs.remove("MediumTypeRefId"),
                });
                Node::Line(self.lines.len() - 1)
            }
            (Some(Node::Line(line)), "Segment") => {
                self.segments.push(Segment {
                    id: present(&mut attrs, "Id")?,
                    line_id: self.lines[line].id.clone(),
                    number: number(attrs.remove("Number"), "Number")?,
                    name: attrs.remove("Name"),
                    medium_ref: attrs.remove("MediumTypeRefId"),
                });
                Node::Segment(self.segments.len() - 1)
            }
            (_, "DeviceInstance") if !attrs.is_empty() => {
                let line = stack
                    .iter()
                    .rev()
                    .find_map(|node| match node {
                        Node::Line(index) => Some(&self.lines[*index]),
                        _ => None,
                    })
                    .context("ETS device has no line")?;
                let segment_id = stack.iter().rev().find_map(|node| match node {
                    Node::Segment(index) => Some(self.segments[*index].id.clone()),
                    _ => None,
                });
                let member = number(attrs.remove("Address"), "Address")?;
                ensure!(
                    member.is_none_or(|address| address <= 255),
                    "ETS device has an invalid participant address"
                );
                let individual_address = member
                    .map(|address| format!("{}.{}.{address}", line.area_address, line.address));
                self.devices.push(Device {
                    id: present(&mut attrs, "Id")?,
                    line_id: line.id.clone(),
                    segment_id,
                    individual_address,
                    name: attrs.remove("Name"),
                    product_ref: attrs.remove("ProductRefId"),
                    hardware_program_ref: attrs.remove("Hardware2ProgramRefId"),
                    application_program_ref: attrs.remove("ApplicationProgramRefId"),
                });
                Node::Device(self.devices.len() - 1)
            }
            (_, "ComObjectInstanceRef") if !attrs.is_empty() => {
                let device = stack
                    .iter()
                    .rev()
                    .find_map(|node| match node {
                        Node::Device(index) => Some(*index),
                        _ => None,
                    })
                    .context("ETS object has no device")?;
                let id = attrs
                    .remove("Id")
                    .or_else(|| attrs.remove("RefId"))
                    .context("ETS object has no ID or reference")?;
                let links = attrs
                    .remove("Links")
                    .into_iter()
                    .flat_map(|links| {
                        links
                            .split_whitespace()
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .enumerate()
                    .map(|(index, id)| (id, if index == 0 { "send" } else { "receive" }))
                    .collect();
                let flags = [
                    "CommunicationFlag",
                    "ReadFlag",
                    "WriteFlag",
                    "TransmitFlag",
                    "UpdateFlag",
                    "ReadOnInitFlag",
                    "Priority",
                    "IsActive",
                ]
                .into_iter()
                .filter_map(|key| attrs.remove(key).map(|value| (key, value)))
                .collect();
                self.objects.push(Object {
                    device,
                    id,
                    links,
                    flags,
                    text: attrs.remove("Text"),
                    function_text: attrs.remove("FunctionText"),
                    number: number(attrs.remove("Number"), "Number")?,
                    object_size: attrs.remove("ObjectSize"),
                    dpts: attrs.remove("DatapointType"),
                    channel: attrs.remove("ChannelId"),
                });
                Node::Object(self.objects.len() - 1)
            }
            (_, "Send" | "Receive") if !attrs.is_empty() => {
                let object = stack
                    .iter()
                    .rev()
                    .find_map(|node| match node {
                        Node::Object(index) => Some(*index),
                        _ => None,
                    })
                    .context("ETS connector has no object")?;
                self.objects[object].links.push((
                    present(&mut attrs, "GroupAddressRefId")?,
                    if tag == "Send" { "send" } else { "receive" },
                ));
                Node::Other
            }
            (Some(Node::Installation(_)), "GroupAddresses")
            | (Some(Node::GroupAddresses), "GroupRanges") => Node::GroupAddresses,
            (Some(Node::GroupAddresses | Node::GroupRange(_)), "GroupRange") => {
                let parent_id = match parent {
                    Some(Node::GroupRange(index)) => self.ranges[index]["id"].as_str(),
                    _ => None,
                };
                self.ranges.push(json!({"id": present(&mut attrs, "Id")?, "parent_id": parent_id, "name": attrs.remove("Name"),
                    "range_start": number(attrs.remove("RangeStart"), "RangeStart")?, "range_end": number(attrs.remove("RangeEnd"), "RangeEnd")?}));
                Node::GroupRange(self.ranges.len() - 1)
            }
            (Some(Node::GroupAddresses | Node::GroupRange(_)), "GroupAddress") => {
                let address = present(&mut attrs, "Address")?
                    .parse::<u16>()
                    .context("Invalid ETS group address")?;
                ensure!(address != 0, "ETS group address zero is reserved");
                let range_id = match parent {
                    Some(Node::GroupRange(index)) => {
                        self.ranges[index]["id"].as_str().map(str::to_owned)
                    }
                    _ => None,
                };
                self.group_addresses.push(RawGroup {
                    id: present(&mut attrs, "Id")?,
                    address,
                    range_id,
                    name: attrs.remove("Name"),
                    dpt: attrs.remove("DatapointType"),
                    security: attrs.remove("Security"),
                    description: attrs.remove("Description"),
                });
                Node::Other
            }
            (Some(Node::Installation(_)), "Buildings" | "Spaces" | "Locations") => Node::Spaces,
            (Some(Node::Spaces), "BuildingParts" | "Spaces") => Node::Spaces,
            (Some(Node::Spaces | Node::Space(_)), "Space" | "BuildingPart") => {
                let parent_id = match parent {
                    Some(Node::Space(index)) => Some(self.spaces[index].id.clone()),
                    _ => None,
                };
                self.spaces.push(Space {
                    id: present(&mut attrs, "Id")?,
                    parent_id,
                    kind: attrs.remove("Type"),
                    name: attrs.remove("Name"),
                    device_ids: Vec::new(),
                });
                Node::Space(self.spaces.len() - 1)
            }
            (Some(Node::Space(index)), "DeviceInstanceRef") => {
                self.spaces[index]
                    .device_ids
                    .push(present(&mut attrs, "RefId")?);
                Node::Other
            }
            (Some(Node::Space(index)), "Function") => {
                self.functions.push(Function {
                    id: present(&mut attrs, "Id")?,
                    space_id: self.spaces[index].id.clone(),
                    name: attrs.remove("Name"),
                    kind: attrs.remove("Type"),
                    group_links: Vec::new(),
                });
                Node::Function(self.functions.len() - 1)
            }
            (Some(Node::Function(index)), "GroupAddressRef") => {
                self.functions[index].group_links.push(json!({"ets_group_id": present(&mut attrs, "RefId")?, "role": attrs.remove("Role"), "name": attrs.remove("Name")}));
                Node::Other
            }
            _ => Node::Other,
        };
        Ok(node)
    }

    fn finish(self) -> Result<EtsImport> {
        let project_id = self.project_id.context("ETS project ID is missing")?;
        ensure!(
            !self.installations.is_empty(),
            "ETS installation data is missing"
        );
        let mut project = Project::new(&self.name.context("ETS project has no name")?)?;
        let mut report = EtsImportReport {
            source_project_id: project_id.clone(),
            source_tool_version: self.tool_version,
            source_group_address_style: self.group_style,
            areas: self.areas.len(),
            lines: self.lines.len(),
            segments: self.segments.len(),
            group_ranges: self.ranges.len(),
            building_spaces: self.spaces.len(),
            functions: self.functions.len(),
            ..Default::default()
        };
        let mut inventory = HomeInventory::default();
        let mut by_ets_group = BTreeMap::new();
        let mut group_details = Vec::new();
        for group in self.group_addresses {
            let id = format!("ga-{:04x}", group.address);
            ensure!(
                by_ets_group.insert(group.id.clone(), id.clone()).is_none(),
                "Duplicate ETS group ID {:?}",
                group.id
            );
            let address = format_group_address(group.address);
            let dpt = group.dpt.as_deref().and_then(datapoint_subtype);
            report.groups_with_dpt += usize::from(dpt.is_some());
            group_details.push(
                json!({"ets_id": group.id, "group_address_id": id, "range_id": group.range_id,
                "security_mode": group.security, "description": group.description}),
            );
            inventory.registered_groups.push(RegisteredKnxGroup {
                group_address_id: id.clone(),
                name: group.name.clone(),
                declared_dpt: group.dpt.map(Value::String),
                data_secure: group.security.as_deref().and_then(|mode| match mode {
                    "On" | "ForcedOn" => Some(true),
                    "Off" | "ForcedOff" => Some(false),
                    _ => None,
                }),
            });
            project.group_addresses.push(GroupAddress {
                id,
                name: group.name.unwrap_or_else(|| address.clone()),
                address,
                dpt,
            });
        }
        project
            .group_addresses
            .sort_unstable_by(|left, right| left.id.cmp(&right.id));
        report.group_addresses = project.group_addresses.len();

        let mut device_ids = HashSet::new();
        let mut addresses = BTreeSet::new();
        for device in &self.devices {
            ensure!(
                device_ids.insert(device.id.as_str()),
                "Duplicate ETS device ID {:?}",
                device.id
            );
            let Some(address) = &device.individual_address else {
                report.parked_devices += 1;
                continue;
            };
            ensure!(
                addresses.insert(address),
                "Duplicate ETS individual address {address}"
            );
            inventory.registered_devices.push(RegisteredKnxDevice { individual_address: address.clone(), name: device.name.clone(),
                manufacturer_name: None, hardware_name: None, order_number: None,
                application: Some(json!({"ets_device_id": device.id, "product_ref": device.product_ref,
                    "hardware_program_ref": device.hardware_program_ref, "application_program_ref": device.application_program_ref})) });
        }
        report.devices = inventory.registered_devices.len();
        let mut unresolved = 0;
        for object in self.objects {
            let device = &self.devices[object.device];
            let Some(address) = &device.individual_address else {
                continue;
            };
            let mut links = BTreeSet::new();
            for (reference, role) in object.links {
                if let Some(id) = resolve_group_reference(&by_ets_group, &device.id, &reference) {
                    links.insert((id.clone(), role));
                } else {
                    unresolved += 1;
                }
            }
            report.group_links += links.len();
            let links: Vec<_> = links
                .into_iter()
                .map(|(id, role)| json!({"group_address_id": id, "role": role}))
                .collect();
            inventory.registered_objects.push(RegisteredKnxObject {
                id: json!(format!("{}:{}", device.id, object.id)),
                device_address: address.clone(),
                number: object.number.map(Value::from),
                name: object.text.clone(),
                text: object.text,
                function_text: object.function_text,
                object_size: object.object_size.map(Value::String),
                flags: (!object.flags.is_empty()).then(|| json!(object.flags)),
                group_address_links: (!links.is_empty()).then(|| json!(links)),
                dpts: object.dpts.map(Value::String),
                channel: object.channel.map(Value::String),
            });
        }
        if unresolved != 0 {
            report.warnings.push(format!(
                "{unresolved} communication-object group references did not resolve"
            ));
        }
        report.communication_objects = inventory.registered_objects.len();
        for space in &self.spaces {
            if space
                .kind
                .as_deref()
                .is_some_and(|kind| matches!(kind, "Room" | "RoomPart" | "Stairway" | "Corridor"))
                && let Some(name) = &space.name
            {
                inventory.rooms.push(ImportedRoom {
                    id: space.id.clone(),
                    name: name.clone(),
                });
            }
        }
        report.rooms = inventory.rooms.len();
        inventory.registered_group_ranges =
            Some(json!({"source": "ets_project", "ranges": self.ranges, "groups": group_details}));
        inventory.registered_topology = Some(
            json!({"source": "ets_project", "project_id": project_id, "areas": self.areas,
            "lines": self.lines, "segments": self.segments, "devices": self.devices, "spaces": self.spaces, "functions": self.functions}),
        );
        project.home_inventory = Some(inventory);
        project
            .validate()
            .context("Validate converted native KNX project")?;
        Ok(EtsImport { project, report })
    }
}

fn resolve_group_reference<'a>(
    groups: &'a BTreeMap<String, String>,
    device_id: &str,
    reference: &str,
) -> Option<&'a String> {
    groups.get(reference).or_else(|| {
        let (scope, _) = device_id.rsplit_once('_')?;
        groups.get(&format!("{scope}_{}", reference.trim_start_matches('_')))
    })
}

fn datapoint_subtype(raw: &str) -> Option<String> {
    let (main, subtype) = if let Some(raw) = raw.strip_prefix("DPST-") {
        raw.split_once('-')?
    } else {
        raw.split_once('.')?
    };
    let main = main.parse::<u16>().ok().filter(|value| *value > 0)?;
    let subtype = subtype.parse::<u16>().ok()?;
    Some(format!("{main}.{subtype:03}"))
}

fn attributes<'a>(
    element: &BytesStart<'_>,
    wanted: &'a [&'static str],
    version: XmlVersion,
) -> Result<BTreeMap<&'a str, String>> {
    let mut values = BTreeMap::new();
    for attribute in element.attributes() {
        let attribute = attribute?;
        let name = wanted.iter().find(|&&key| key == attribute.key.as_ref());
        if name.is_some() || attribute.value.contains('&') {
            let value = attribute.normalized_value(version)?;
            if let Some(&name) = name
                && !value.trim().is_empty()
            {
                ensure!(
                    value.len() <= 16384,
                    "ETS metadata attribute {name:?} exceeds the length limit"
                );
                values.insert(name, value.into_owned());
            }
        }
    }
    Ok(values)
}

fn present(values: &mut BTreeMap<&str, String>, field: &str) -> Result<String> {
    values
        .remove(field)
        .with_context(|| format!("Missing ETS attribute {field}"))
}

fn number(value: Option<String>, field: &str) -> Result<Option<u16>> {
    value
        .map(|text| {
            text.parse()
                .with_context(|| format!("Invalid ETS {field} value {text:?}"))
        })
        .transpose()
}

fn bounded(values: &mut BTreeMap<&str, String>, field: &str, maximum: u16) -> Result<u16> {
    let value = present(values, field)?
        .parse::<u16>()
        .with_context(|| format!("Invalid ETS {field}"))?;
    ensure!(value <= maximum, "ETS {field} exceeds {maximum}");
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    const METADATA: &str = r#"<KNX ToolVersion="6.4"><Project Id="P-0123">
      <ProjectInformation Name="Example installation" GroupAddressStyle="Free" Password="ignored-metadata-secret" />
    </Project></KNX>"#;
    const INSTALLATION: &str = r#"<KNX><Project Id="P-0123"><Installations>
      <Installation BCUKey="ignored-installation-secret">
        <Topology><Area Id="P-0123-0_A-1" Address="1" Name="Home">
          <Line Id="P-0123-0_L-1" Address="2" Name="Home floor" MediumTypeRefId="MT-0">
            <Segment Id="P-0123-0_S-1" Number="0">
              <DeviceInstance Id="P-0123-0_DI-1" Address="3" Name="Light controller" ProductRefId="M-0001_P-1" ToolKey="ignored-device-secret">
                <ComObjectInstanceRefs>
                  <ComObjectInstanceRef RefId="O-1_R-1" Text="Switch" Number="1" Links="GA-1 GA-2" DatapointType="DPST-1-1" TransmitFlag="Enabled"/>
                  <ComObjectInstanceRef RefId="O-2_R-1"><Connectors><Receive GroupAddressRefId="P-0123-0_GA-1"/></Connectors></ComObjectInstanceRef>
                </ComObjectInstanceRefs>
              </DeviceInstance>
              <DeviceInstance Id="P-0123-0_DI-2" Name="Parked"/>
            </Segment>
          </Line>
        </Area></Topology>
        <Locations><Space Id="P-0123-0_BP-1" Type="Building" Name="House">
          <Space Id="P-0123-0_BP-2" Type="Room" Name="Living room"><DeviceInstanceRef RefId="P-0123-0_DI-1"/>
            <Function Id="P-0123-0_F-1" Type="Light" Name="Ceiling light"><GroupAddressRef RefId="P-0123-0_GA-1" Role="switch"/></Function>
          </Space>
        </Space></Locations>
        <GroupAddresses><GroupRanges><GroupRange Id="P-0123-0_GR-1" RangeStart="16384" RangeEnd="16639" Name="Lighting">
          <GroupAddress Id="P-0123-0_GA-1" Address="16385" Name="Switch" DatapointType="DPST-1-1" Security="On" Key="ignored-group-secret"/>
          <GroupAddress Id="P-0123-0_GA-2" Address="16386" Name="State" DatapointType="DPT-1"/>
        </GroupRange></GroupRanges></GroupAddresses>
      </Installation>
    </Installations></Project></KNX>"#;

    fn zip(entries: &[(&str, &str)]) -> Result<Vec<u8>> {
        zip_bytes(
            entries
                .iter()
                .map(|&(name, payload)| (name, payload.as_bytes())),
        )
    }

    fn zip_bytes<'a>(entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, payload) in entries {
            zip.start_file(name, options)?;
            zip.write_all(payload)?;
        }
        Ok(zip.finish()?.into_inner())
    }

    #[test]
    fn imports_metadata_topology_groups_rooms_and_both_link_styles_without_secrets() -> Result<()> {
        let bytes = zip(&[
            ("P-0123/project.xml", METADATA),
            ("P-0123/0.xml", INSTALLATION),
            ("M-0001/Baggages/plugin.dll", "ignored"),
        ])?;
        let imported = read_project_bytes(&bytes)?;
        let report = imported.report;
        assert_eq!(report.source_group_address_style.as_deref(), Some("Free"));
        assert_eq!(report.source_tool_version.as_deref(), Some("6.4"));
        assert_eq!(report.group_addresses, 2);
        assert_eq!(report.groups_with_dpt, 1);
        assert_eq!(report.group_ranges, 1);
        assert_eq!(report.devices, 1);
        assert_eq!(report.parked_devices, 1);
        assert_eq!(report.communication_objects, 2);
        assert_eq!(report.group_links, 3);
        assert_eq!(report.areas, 1);
        assert_eq!(report.lines, 1);
        assert_eq!(report.segments, 1);
        assert_eq!(report.rooms, 1);
        assert_eq!(report.functions, 1);
        assert!(report.warnings.is_empty());

        let serialized = serde_yaml_ng::to_string(&imported.project)?;
        assert!(!serialized.contains("ignored-"));
        let inventory = imported.project.home_inventory.unwrap();
        assert_eq!(inventory.rooms[0].name, "Living room");
        assert_eq!(inventory.registered_devices[0].individual_address, "1.2.3");
        assert_eq!(
            inventory.registered_objects[0]
                .group_address_links
                .as_ref()
                .unwrap()[0],
            json!({"group_address_id": "ga-4001", "role": "send"})
        );
        assert_eq!(
            inventory.registered_objects[1]
                .group_address_links
                .as_ref()
                .unwrap()[0],
            json!({"group_address_id": "ga-4001", "role": "receive"})
        );
        assert_eq!(
            inventory.registered_topology.unwrap()["spaces"][1]["device_ids"][0],
            "P-0123-0_DI-1"
        );
        assert_eq!(
            imported.project.group_addresses[0].dpt.as_deref(),
            Some("1.001")
        );
        assert!(imported.project.group_addresses[1].dpt.is_none());
        Ok(())
    }

    #[test]
    fn diagnoses_password_protection_and_rejects_dtd_and_bad_archives() -> Result<()> {
        let protected = zip(&[("P-0123.zip", "opaque")])?;
        assert!(
            read_project_bytes(&protected)
                .err()
                .unwrap()
                .to_string()
                .contains("password-protected")
        );
        let with_dtd = format!("<!DOCTYPE KNX [<!ENTITY ext SYSTEM 'file:///ignored'>]>{METADATA}");
        let bytes = zip(&[
            ("P-0123/Project.xml", &with_dtd),
            ("P-0123/0.xml", INSTALLATION),
        ])?;
        assert!(format!("{:#}", read_project_bytes(&bytes).err().unwrap()).contains("DTD"));
        assert!(read_project_bytes(b"this is not a zip").is_err());
        let wrong = zip(&[("M-0001/Catalog.xml", "<KNX/>")])?;
        assert!(
            read_project_bytes(&wrong)
                .err()
                .unwrap()
                .to_string()
                .contains("metadata XML is missing")
        );
        Ok(())
    }

    #[test]
    fn rejects_ambiguous_and_unencrypted_protected_layouts() -> Result<()> {
        let plain = zip(&[("project.xml", METADATA), ("0.xml", INSTALLATION)])?;
        let nested = zip_bytes([("P-0123.zip", plain.as_slice())])?;
        let recursive = zip_bytes([("P-0123.zip", nested.as_slice())])?;
        let mixed = zip_bytes([
            ("P-0123.zip", plain.as_slice()),
            ("project.xml", METADATA.as_bytes()),
        ])?;
        let multiple = zip_bytes([
            ("P-0123.zip", plain.as_slice()),
            ("P-0124.zip", plain.as_slice()),
        ])?;
        let inconsistent_inner = zip(&[("P-0124/project.xml", METADATA)])?;
        let inconsistent = zip_bytes([("P-0123.zip", inconsistent_inner.as_slice())])?;
        for (bytes, expected) in [
            (nested, "must use AES-256"),
            (recursive, "another nested project archive"),
            (mixed, "mixes unprotected project XML"),
            (multiple, "several protected projects"),
            (inconsistent, "directory ID does not match"),
        ] {
            let error = read_archive(Cursor::new(bytes), Some("synthetic fixture password"))
                .err()
                .unwrap();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
        }
        Ok(())
    }

    #[test]
    fn rejects_duplicated_document_names_in_the_zip_directory() -> Result<()> {
        let mut bytes = zip(&[("project.xml", METADATA), ("projeco.xml", METADATA)])?;
        for offset in 0..bytes.len().saturating_sub(b"projeco.xml".len()) {
            if bytes[offset..].starts_with(b"projeco.xml") {
                bytes[offset + 6] = b't';
            }
        }
        let error = read_project_bytes(&bytes).err().unwrap();
        assert!(error.to_string().contains("duplicate ZIP entry names"));
        Ok(())
    }

    #[test]
    fn records_unresolved_links_and_rejects_duplicate_group_addresses() -> Result<()> {
        let unresolved = INSTALLATION.replace("Links=\"GA-1 GA-2\"", "Links=\"GA-50 GA-2\"");
        let bytes = zip(&[
            ("P-0123/Project.xml", METADATA),
            ("P-0123/0.xml", &unresolved),
        ])?;
        let imported = read_project_bytes(&bytes)?;
        assert_eq!(imported.report.group_links, 2);
        assert!(imported.report.warnings[0].contains("did not resolve"));

        let duplicate = INSTALLATION.replace("Address=\"16386\"", "Address=\"16385\"");
        let bytes = zip(&[
            ("P-0123/Project.xml", METADATA),
            ("P-0123/0.xml", &duplicate),
        ])?;
        assert!(read_project_bytes(&bytes).is_err());
        Ok(())
    }
}
