use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use serde::Serialize;
use zip::ZipArchive;

const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRY_COUNT: usize = 2048;
const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TOTAL_XML_BYTES: u64 = 96 * 1024 * 1024;
const MAX_XML_DEPTH: usize = 128;
const MAX_FIELD_BYTES: usize = 8192;

#[derive(Debug, Serialize)]
pub struct ManufacturerCatalog {
    pub manufacturers: Vec<Manufacturer>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Manufacturer {
    pub id: String,
    pub name: Option<String>,
    pub products: Vec<Product>,
    pub hardware: Vec<Hardware>,
    pub hardware_programs: Vec<HardwareProgram>,
    pub applications: Vec<Application>,
    pub catalog_items: Vec<CatalogItem>,
}

#[derive(Debug, Serialize)]
pub struct Product {
    pub id: String,
    pub hardware_id: String,
    pub name: Option<String>,
    pub order_number: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Hardware {
    pub id: String,
    pub name: Option<String>,
    pub serial_number: Option<String>,
    pub version_number: Option<u16>,
}

#[derive(Debug, Serialize)]
pub struct HardwareProgram {
    pub id: String,
    pub hardware_id: String,
    pub application_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct Application {
    pub id: String,
    pub name: Option<String>,
    pub application_number: Option<u16>,
    pub application_version: Option<u8>,
    pub mask_version: Option<String>,
    pub counts: ApplicationCounts,
}

#[derive(Debug, Default, Serialize)]
pub struct ApplicationCounts {
    pub parameters: u32,
    pub parameter_refs: u32,
    pub communication_objects: u32,
    pub communication_object_refs: u32,
    pub channels: u32,
    pub module_definitions: u32,
}

#[derive(Debug, Serialize)]
pub struct CatalogItem {
    pub id: String,
    pub name: Option<String>,
    pub number: Option<String>,
    pub product_id: String,
    pub hardware_program_id: Option<String>,
}

/// Read catalog metadata from an unencrypted manufacturer product package.
/// Files are inspected in memory. Baggage and executable payloads are never opened.
pub fn read_catalog(path: &Path) -> Result<ManufacturerCatalog> {
    let input =
        File::open(path).with_context(|| format!("Open product package {}", path.display()))?;
    ensure!(
        input.metadata()?.len() <= MAX_PACKAGE_BYTES,
        "Product package exceeds the 128 MiB ZIP limit"
    );
    let mut archive =
        ZipArchive::new(input).context("Invalid or unsupported product ZIP archive")?;
    ensure!(
        archive.len() <= MAX_ENTRY_COUNT,
        "Product package contains too many ZIP entries"
    );

    let mut manufacturers = BTreeMap::new();
    let mut entries = HashSet::new();
    let mut total_bytes = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index_raw(index)
            .context("Read ZIP directory entry")?;
        let name = entry
            .name()
            .context("Read ZIP directory entry name")?
            .into_owned();
        let Some(owner) = manufacturer_xml(&name) else {
            continue;
        };
        ensure!(
            entries.insert(name.clone()),
            "Duplicate manufacturer XML entry {name:?}"
        );
        let remaining = MAX_XML_BYTES.min(MAX_TOTAL_XML_BYTES - total_bytes);
        ensure!(
            entry.size() <= remaining,
            "Manufacturer XML exceeds the size limit in {name:?}"
        );
        drop(entry);
        entry = archive
            .by_index(index)
            .with_context(|| format!("Open ZIP entry {name:?}"))?;
        let mut xml = Vec::new();
        entry
            .take(remaining + 1)
            .read_to_end(&mut xml)
            .with_context(|| format!("Read XML entry {name:?}"))?;
        ensure!(
            xml.len() as u64 <= remaining,
            "Manufacturer XML exceeds the size limit in {name:?}"
        );
        total_bytes += xml.len() as u64;

        let manufacturer = manufacturers
            .entry(owner.to_owned())
            .or_insert_with(|| Manufacturer {
                id: owner.to_owned(),
                name: None,
                products: Vec::new(),
                hardware: Vec::new(),
                hardware_programs: Vec::new(),
                applications: Vec::new(),
                catalog_items: Vec::new(),
            });
        read_document(&xml, manufacturer)
            .with_context(|| format!("Read KNX product XML {name:?}"))?;
    }

    ensure!(
        !manufacturers.is_empty(),
        "No KNX manufacturer XML was found in the ZIP archive"
    );
    let mut warnings = Vec::new();
    let mut manufacturers: Vec<_> = manufacturers.into_values().collect();
    for manufacturer in &mut manufacturers {
        manufacturer.validate(&mut warnings)?;
        manufacturer
            .products
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
        manufacturer
            .hardware
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
        manufacturer
            .hardware_programs
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
        manufacturer
            .applications
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
        manufacturer
            .catalog_items
            .sort_unstable_by(|a, b| a.id.cmp(&b.id));
    }
    warnings.sort_unstable();
    Ok(ManufacturerCatalog {
        manufacturers,
        warnings,
    })
}

fn manufacturer_xml(name: &str) -> Option<&str> {
    let (folder, file) = name.split_once('/')?;
    let code = folder.strip_prefix("M-")?;
    if code.len() != 4 || !code.bytes().all(|byte| byte.is_ascii_hexdigit()) || file.contains('/') {
        return None;
    }
    let application = file
        .strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with("_A-") && rest.ends_with(".xml"));
    (application
        || matches!(
            file,
            "Catalog.xml" | "Hardware.xml" | "ApplicationPrograms.xml"
        ))
    .then_some(folder)
}

#[derive(Clone, Copy, PartialEq)]
enum Node {
    Knx,
    ManufacturerData,
    Manufacturer,
    Catalog,
    CatalogSection,
    HardwareList,
    Hardware(usize),
    Products(usize),
    ProgramLinks(usize),
    ProgramLink(usize),
    ApplicationPrograms,
    Application(usize),
    Other,
}

fn read_document(xml: &[u8], manufacturer: &mut Manufacturer) -> Result<()> {
    let document = std::str::from_utf8(xml).context("Product XML must be UTF-8")?;
    let mut reader = Reader::from_str(document);
    let mut parents = Vec::new();
    let mut saw_root = false;
    let mut saw_manufacturer = false;
    let mut version = XmlVersion::Implicit1_0;
    loop {
        let event = reader.read_event()?;
        match event {
            Event::Start(ref element) | Event::Empty(ref element) => {
                let parent = parents.last().copied();
                if parent.is_none() {
                    ensure!(!saw_root, "Product XML has more than one root element");
                    saw_root = true;
                }
                ensure!(
                    parents.len() < MAX_XML_DEPTH,
                    "Product XML exceeds the nesting limit"
                );
                let node = read_element(element, version, &parents, manufacturer)?;
                if node == Node::Manufacturer {
                    ensure!(
                        !saw_manufacturer,
                        "Duplicate manufacturer element for {:?}",
                        manufacturer.id
                    );
                    saw_manufacturer = true;
                }
                if matches!(event, Event::Start(_)) {
                    parents.push(node);
                }
            }
            Event::End(_) => {
                ensure!(parents.pop().is_some(), "Unexpected XML closing element");
            }
            Event::Decl(declaration) => version = declaration.xml_version()?,
            Event::DocType(_) => bail!("DTD declarations are not allowed in product XML"),
            Event::GeneralRef(reference) => {
                ensure!(!parents.is_empty(), "Unexpected text outside the XML root");
                // Predefined XML escapes and numeric character references remain legal.
                quick_xml::escape::unescape(&format!("&{};", reference.as_ref()))?;
            }
            Event::Text(text) if parents.is_empty() => {
                ensure!(
                    text.as_ref().bytes().all(|byte| byte.is_ascii_whitespace()),
                    "Unexpected text outside the XML root"
                );
            }
            Event::CData(_) if parents.is_empty() => bail!("Unexpected CDATA outside the XML root"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(
        parents.is_empty() && saw_root && saw_manufacturer,
        "Expected a complete KNX manufacturer document"
    );
    Ok(())
}

fn read_element(
    element: &BytesStart<'_>,
    version: XmlVersion,
    parents: &[Node],
    manufacturer: &mut Manufacturer,
) -> Result<Node> {
    let name = element.local_name();
    let tag = name.as_ref();
    let parent = parents.last().copied();
    let fields = match (parent, tag) {
        (None, "KNX") => &[][..],
        (None, _) => bail!("Expected a KNX XML root element"),
        (Some(Node::ManufacturerData), "Manufacturer") => &["RefId", "Id", "Name"],
        (Some(Node::HardwareList), "Hardware") => &["Id", "Name", "SerialNumber", "VersionNumber"],
        (Some(Node::Products(_)), "Product") => &["Id", "Text", "Name", "OrderNumber"],
        (Some(Node::ProgramLinks(_)), "Hardware2Program") => &["Id"],
        (Some(Node::ProgramLink(_)), "ApplicationProgramRef") => &["RefId"],
        (Some(Node::ApplicationPrograms), "ApplicationProgram") => &[
            "Id",
            "Name",
            "ApplicationNumber",
            "ApplicationVersion",
            "MaskVersion",
        ],
        (Some(Node::Catalog | Node::CatalogSection), "CatalogItem") => &[
            "Id",
            "Name",
            "Number",
            "ProductRefId",
            "Hardware2ProgramRefId",
        ],
        _ => &[],
    };
    let mut attributes = read_attributes(element, fields, version)?;
    let node = match (parent, tag) {
        (None, "KNX") => Node::Knx,
        (Some(Node::Knx), "ManufacturerData") => Node::ManufacturerData,
        (Some(Node::ManufacturerData), "Manufacturer") => {
            let id = attributes
                .remove("RefId")
                .or_else(|| attributes.remove("Id"))
                .context("Manufacturer has no RefId or Id")?;
            ensure!(
                id == manufacturer.id,
                "Manufacturer identity {id:?} does not match package directory {:?}",
                manufacturer.id
            );
            if let Some(name) = attributes.remove("Name") {
                ensure!(
                    manufacturer
                        .name
                        .as_ref()
                        .is_none_or(|existing| existing == &name),
                    "Conflicting names for manufacturer {id:?}"
                );
                manufacturer.name = Some(name);
            }
            Node::Manufacturer
        }
        (Some(Node::Manufacturer), "Catalog") => Node::Catalog,
        (Some(Node::Catalog | Node::CatalogSection), "CatalogSection") => Node::CatalogSection,
        (Some(Node::Catalog | Node::CatalogSection), "CatalogItem") => {
            manufacturer.catalog_items.push(CatalogItem {
                id: required(&mut attributes, "Id", "CatalogItem")?,
                name: attributes.remove("Name"),
                number: attributes.remove("Number"),
                product_id: required(&mut attributes, "ProductRefId", "CatalogItem")?,
                hardware_program_id: attributes.remove("Hardware2ProgramRefId"),
            });
            Node::Other
        }
        (Some(Node::Manufacturer), "Hardware") => Node::HardwareList,
        (Some(Node::HardwareList), "Hardware") => {
            manufacturer.hardware.push(Hardware {
                id: required(&mut attributes, "Id", "Hardware")?,
                name: attributes.remove("Name"),
                serial_number: attributes.remove("SerialNumber"),
                version_number: numeric(&mut attributes, "VersionNumber")?,
            });
            Node::Hardware(manufacturer.hardware.len() - 1)
        }
        (Some(Node::Hardware(index)), "Products") => Node::Products(index),
        (Some(Node::Products(index)), "Product") => {
            manufacturer.products.push(Product {
                id: required(&mut attributes, "Id", "Product")?,
                hardware_id: manufacturer.hardware[index].id.clone(),
                name: attributes
                    .remove("Text")
                    .or_else(|| attributes.remove("Name")),
                order_number: attributes.remove("OrderNumber"),
            });
            Node::Other
        }
        (Some(Node::Hardware(index)), "Hardware2Programs") => Node::ProgramLinks(index),
        (Some(Node::ProgramLinks(index)), "Hardware2Program") => {
            manufacturer.hardware_programs.push(HardwareProgram {
                id: required(&mut attributes, "Id", "Hardware2Program")?,
                hardware_id: manufacturer.hardware[index].id.clone(),
                application_ids: Vec::new(),
            });
            Node::ProgramLink(manufacturer.hardware_programs.len() - 1)
        }
        (Some(Node::ProgramLink(index)), "ApplicationProgramRef") => {
            manufacturer.hardware_programs[index]
                .application_ids
                .push(required(&mut attributes, "RefId", "ApplicationProgramRef")?);
            Node::Other
        }
        (Some(Node::Manufacturer), "ApplicationPrograms") => Node::ApplicationPrograms,
        (Some(Node::ApplicationPrograms), "ApplicationProgram") => {
            manufacturer.applications.push(Application {
                id: required(&mut attributes, "Id", "ApplicationProgram")?,
                name: attributes.remove("Name"),
                application_number: numeric(&mut attributes, "ApplicationNumber")?,
                application_version: numeric(&mut attributes, "ApplicationVersion")?,
                mask_version: attributes.remove("MaskVersion"),
                counts: ApplicationCounts::default(),
            });
            Node::Application(manufacturer.applications.len() - 1)
        }
        _ => {
            if matches!(
                tag,
                "Parameter"
                    | "ParameterRef"
                    | "ComObject"
                    | "ComObjectRef"
                    | "Channel"
                    | "ModuleDef"
            ) && let Some(index) = parents.iter().rev().find_map(|node| match node {
                Node::Application(index) => Some(*index),
                _ => None,
            }) {
                let counts = &mut manufacturer.applications[index].counts;
                match tag {
                    "Parameter" => counts.parameters += 1,
                    "ParameterRef" => counts.parameter_refs += 1,
                    "ComObject" => counts.communication_objects += 1,
                    "ComObjectRef" => counts.communication_object_refs += 1,
                    "Channel" => counts.channels += 1,
                    "ModuleDef" => counts.module_definitions += 1,
                    _ => {}
                }
            }
            Node::Other
        }
    };
    Ok(node)
}

fn read_attributes<'a>(
    element: &BytesStart<'_>,
    fields: &'a [&str],
    version: XmlVersion,
) -> Result<HashMap<&'a str, String>> {
    let mut result = HashMap::new();
    for attribute in element.attributes() {
        let attribute = attribute?;
        let field = fields.iter().find(|&&name| name == attribute.key.as_ref());
        if field.is_some() || attribute.value.contains('&') {
            let value = attribute.normalized_value(version)?;
            if let Some(&field) = field {
                ensure!(
                    value.len() <= MAX_FIELD_BYTES,
                    "Manufacturer metadata field {field:?} exceeds the length limit"
                );
                result.insert(field, value.into_owned());
            }
        }
    }
    Ok(result)
}

fn required(attributes: &mut HashMap<&str, String>, field: &str, element: &str) -> Result<String> {
    attributes
        .remove(field)
        .filter(|id| !id.trim().is_empty())
        .with_context(|| format!("{element} is missing {field}"))
}

fn numeric<T>(attributes: &mut HashMap<&str, String>, field: &str) -> Result<Option<T>>
where
    T: TryFrom<u64>,
{
    attributes
        .remove(field)
        .map(|value| {
            let parsed = if let Some(hex) = value
                .strip_prefix("0x")
                .or_else(|| value.strip_prefix("0X"))
            {
                u64::from_str_radix(hex, 16)
            } else {
                value.parse::<u64>()
            };
            parsed
                .ok()
                .and_then(|n| n.try_into().ok())
                .with_context(|| format!("Invalid {field} value {value:?}"))
        })
        .transpose()
}

impl Manufacturer {
    fn validate(&self, warnings: &mut Vec<String>) -> Result<()> {
        ensure!(
            !self.products.is_empty() && !self.hardware.is_empty(),
            "Manufacturer {:?} has no product and hardware records",
            self.id
        );
        let mut ids = HashSet::new();
        let products = index_records(&self.products, |product| &product.id, &mut ids)?;
        index_records(&self.hardware, |hardware| &hardware.id, &mut ids)?;
        let links = index_records(&self.hardware_programs, |link| &link.id, &mut ids)?;
        let applications =
            index_records(&self.applications, |application| &application.id, &mut ids)?;
        index_records(&self.catalog_items, |item| &item.id, &mut ids)?;

        if self.catalog_items.is_empty() {
            warnings.push(format!("Manufacturer {:?} has no catalog items", self.id));
        }
        for link in &self.hardware_programs {
            let mut seen = BTreeSet::new();
            for id in &link.application_ids {
                ensure!(
                    seen.insert(id),
                    "Hardware program {:?} repeats application reference {id:?}",
                    link.id
                );
                ensure!(
                    applications.contains_key(id.as_str()),
                    "Hardware program {:?} references missing application {id:?}",
                    link.id
                );
            }
        }
        for item in &self.catalog_items {
            let product = products.get(item.product_id.as_str()).with_context(|| {
                format!(
                    "Catalog item {:?} references missing product {:?}",
                    item.id, item.product_id
                )
            })?;
            if let Some(id) = &item.hardware_program_id {
                let link = links.get(id.as_str()).with_context(|| {
                    format!(
                        "Catalog item {:?} references missing hardware program {id:?}",
                        item.id
                    )
                })?;
                ensure!(
                    product.hardware_id == link.hardware_id,
                    "Catalog item {:?} links a product and program from different hardware records",
                    item.id
                );
            } else {
                warnings.push(format!(
                    "Catalog item {:?} has no hardware program reference",
                    item.id
                ));
            }
        }
        for application in &self.applications {
            if application.application_number.is_none() || application.application_version.is_none()
            {
                warnings.push(format!(
                    "Application {:?} has no explicit number or version",
                    application.id
                ));
            }
        }
        Ok(())
    }
}

fn index_records<'a, T>(
    records: &'a [T],
    id: impl Fn(&'a T) -> &'a str,
    all_ids: &mut HashSet<&'a str>,
) -> Result<HashMap<&'a str, &'a T>> {
    let mut index = HashMap::with_capacity(records.len());
    for record in records {
        let key = id(record);
        ensure!(
            all_ids.insert(key),
            "Duplicate manufacturer record ID {key:?}"
        );
        index.insert(key, record);
    }
    Ok(index)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::NamedTempFile;
    use zip::write::SimpleFileOptions;

    use super::*;

    const CATALOG: &str = "M-0001/Catalog.xml";
    const HARDWARE: &str = "M-0001/Hardware.xml";
    const APPLICATION: &str = "M-0001/M-0001_A-0008-02-0000.xml";
    const HARDWARE_BODY: &str = r#"
        <Hardware><Hardware Id="M-0001_H-1" Name="DIN rail" SerialNumber="RC-42" VersionNumber="2">
          <Products><Product Id="M-0001_P-1" Text="Switch &amp; dim" OrderNumber="RC-42"/></Products>
          <Hardware2Programs><Hardware2Program Id="M-0001_HP-1">
            <ApplicationProgramRef RefId="M-0001_A-0008-02-0000"/>
          </Hardware2Program></Hardware2Programs>
        </Hardware></Hardware>"#;
    const APPLICATION_BODY: &str = r#"
        <ApplicationPrograms>
          <ApplicationProgram Id="M-0001_A-0008-02-0000" Name="Switch" ApplicationNumber="0x0008"
                              ApplicationVersion="2" MaskVersion="MV-07B0">
            <Static><Parameters><Parameter Id="P1"/><Parameter Id="P2"/></Parameters>
              <ParameterRefs><ParameterRef Id="PR1"/></ParameterRefs>
              <ComObjectTable><ComObject Id="O1"/></ComObjectTable>
              <ComObjectRefs><ComObjectRef Id="OR1"/></ComObjectRefs>
            </Static>
            <Dynamic><Channel Id="CH1"/><ModuleDef Id="MD1"/></Dynamic>
          </ApplicationProgram>
        </ApplicationPrograms>"#;
    const CATALOG_BODY: &str = r#"
        <Catalog><CatalogSection><CatalogSection>
          <CatalogItem Id="M-0001_CI-1" Name="Indoor dimmer" Number="1"
                       ProductRefId="M-0001_P-1" Hardware2ProgramRefId="M-0001_HP-1"/>
        </CatalogSection></CatalogSection></Catalog>"#;

    fn xml(body: &str) -> String {
        format!(
            "<KNX xmlns=\"http://knx.org/xml/project/20\"><ManufacturerData><Manufacturer RefId=\"M-0001\">{body}</Manufacturer></ManufacturerData></KNX>"
        )
    }

    fn package(entries: &[(&str, &str)]) -> Result<NamedTempFile> {
        let mut fixture = NamedTempFile::with_suffix(".knxprod")?;
        let mut zip = zip::ZipWriter::new(fixture.as_file_mut());
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for &(name, contents) in entries {
            zip.start_file(name, options)?;
            zip.write_all(contents.as_bytes())?;
        }
        zip.finish()?;
        Ok(fixture)
    }

    #[test]
    fn reads_a_deflated_catalog_and_resolves_product_hardware_and_program() {
        let fixture = package(&[
            (CATALOG, &xml(CATALOG_BODY)),
            (APPLICATION, &xml(APPLICATION_BODY)),
            (HARDWARE, &xml(HARDWARE_BODY)),
            ("M-0001/Baggages/driver.xml", "<!DOCTYPE ignored>"),
            ("M-0001/Baggages/driver.dll", "ignored binary"),
        ])
        .unwrap();
        let catalog = read_catalog(fixture.path()).unwrap();
        assert!(catalog.warnings.is_empty());
        let manufacturer = &catalog.manufacturers[0];
        assert_eq!(manufacturer.id, "M-0001");
        let product = &manufacturer.products[0];
        let hardware = &manufacturer.hardware[0];
        let application = &manufacturer.applications[0];
        let link = &manufacturer.hardware_programs[0];
        let item = &manufacturer.catalog_items[0];
        assert_eq!(product.name.as_deref(), Some("Switch & dim"));
        assert_eq!(product.order_number.as_deref(), Some("RC-42"));
        assert_eq!(hardware.serial_number.as_deref(), Some("RC-42"));
        assert_eq!(hardware.version_number, Some(2));
        assert_eq!(application.application_number, Some(8));
        assert_eq!(application.application_version, Some(2));
        assert_eq!(application.counts.parameters, 2);
        assert_eq!(application.counts.parameter_refs, 1);
        assert_eq!(application.counts.communication_objects, 1);
        assert_eq!(application.counts.communication_object_refs, 1);
        assert_eq!(application.counts.channels, 1);
        assert_eq!(application.counts.module_definitions, 1);
        assert_eq!(product.hardware_id, hardware.id);
        assert_eq!(link.hardware_id, hardware.id);
        assert_eq!(link.application_ids, std::slice::from_ref(&application.id));
        assert_eq!(item.product_id, product.id);
        assert_eq!(item.hardware_program_id.as_ref(), Some(&link.id));
    }

    #[test]
    fn rejects_missing_and_duplicate_structural_references() {
        let catalog = xml(CATALOG_BODY);
        let hardware = xml(HARDWARE_BODY);
        let application = xml(APPLICATION_BODY);
        let missing = package(&[(CATALOG, &catalog), (HARDWARE, &hardware)]).unwrap();
        assert!(
            read_catalog(missing.path())
                .unwrap_err()
                .to_string()
                .contains("missing application")
        );

        let duplicate_hardware = xml(&HARDWARE_BODY.replace(
            "<ApplicationProgramRef RefId=\"M-0001_A-0008-02-0000\"/>",
            "<ApplicationProgramRef RefId=\"M-0001_A-0008-02-0000\"/><ApplicationProgramRef RefId=\"M-0001_A-0008-02-0000\"/>",
        ));
        let duplicate = package(&[
            (CATALOG, &catalog),
            (HARDWARE, &duplicate_hardware),
            (APPLICATION, &application),
        ])
        .unwrap();
        assert!(
            read_catalog(duplicate.path())
                .unwrap_err()
                .to_string()
                .contains("repeats application reference")
        );

        let cross_reference = xml(&CATALOG_BODY.replace("M-0001_HP-1", "M-0001_HP-missing"));
        let missing = package(&[
            (CATALOG, &cross_reference),
            (HARDWARE, &hardware),
            (APPLICATION, &application),
        ])
        .unwrap();
        assert!(
            read_catalog(missing.path())
                .unwrap_err()
                .to_string()
                .contains("missing hardware program")
        );
    }

    #[test]
    fn rejects_dtd_custom_entities_invalid_xml_and_non_product_archives() {
        for (body, expected) in [
            (
                format!(
                    "<!DOCTYPE KNX [<!ENTITY ext SYSTEM 'file:///ignored'>]>{}",
                    xml("")
                ),
                "DTD declarations",
            ),
            (xml("<Other Value=\"&external;\" />"), "external"),
            (xml("<Other>&external;</Other>"), "external"),
            (
                "<KNX><ManufacturerData>".to_owned(),
                "complete KNX manufacturer document",
            ),
        ] {
            let fixture = package(&[(CATALOG, &body)]).unwrap();
            let error = format!("{:#}", read_catalog(fixture.path()).unwrap_err());
            assert!(error.contains(expected), "{error}");
        }

        let unrelated = package(&[("P-0001/0.xml", "<KNX/>")]).unwrap();
        assert!(
            read_catalog(unrelated.path())
                .unwrap_err()
                .to_string()
                .contains("No KNX manufacturer XML")
        );
        let mut invalid = NamedTempFile::with_suffix(".knxprod").unwrap();
        invalid.write_all(b"invalid archive").unwrap();
        assert!(
            read_catalog(invalid.path())
                .unwrap_err()
                .to_string()
                .contains("ZIP")
        );
    }

    #[test]
    fn reports_optional_older_metadata_and_rejects_excessive_nesting() {
        let catalog = xml(&CATALOG_BODY.replace(" Hardware2ProgramRefId=\"M-0001_HP-1\"", ""));
        let hardware = xml(HARDWARE_BODY);
        let application = xml(&APPLICATION_BODY.replace("ApplicationVersion=\"2\"", ""));
        let fixture = package(&[
            (CATALOG, &catalog),
            (HARDWARE, &hardware),
            (APPLICATION, &application),
        ])
        .unwrap();
        assert_eq!(read_catalog(fixture.path()).unwrap().warnings.len(), 2);

        let deep = xml(&format!(
            "{}{}",
            "<Other>".repeat(MAX_XML_DEPTH),
            "</Other>".repeat(MAX_XML_DEPTH)
        ));
        let fixture = package(&[(CATALOG, &deep)]).unwrap();
        assert!(
            format!("{:#}", read_catalog(fixture.path()).unwrap_err()).contains("nesting limit")
        );
    }
}
