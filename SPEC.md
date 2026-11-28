# KNX project management

Full specification · Draft 0.2 · 28 November 2026

The application is used to plan, document, diagnose and program a KNX installation. Multiple people can edit the same project, see planned and installed changes, and compare the project with the devices. Home Assistant participates in the installation. An editable floor plan shows where devices are installed and which loads, functions or rooms they control.

## Product scope and reference version

**ETS6 Professional 6.4.1, build 8718**, including features introduced in 6.4, is the reference for functional coverage. The goal is a standalone tool for the entire installation lifecycle. The interface organizes work around rooms, functions and devices. Address management and technical details are available in the Expert view, leaving the main workspace focused on day-to-day tasks. Editing, versioning, backups and collaboration use the native project model. One-way migration from an ETS project export provides a starting point for existing installations. [ETS6 6.4.1](https://support.knx.org/hc/en-us/articles/34417568010002-ETS-v6-4-1) · [ETS6 6.4.0](https://support.knx.org/hc/en-us/articles/31061986226450-ETS-v6-4-0) · [ETS project export](https://support.knx.org/hc/en-us/articles/360020990259-Project-export)

The scope covers the core ETS Professional workflows and the tasks supported by general-purpose KNX apps. Device-specific DCA and plug-in workflows are tracked by manufacturer, product, application program version and operation. Dedicated profile adapters use documented manufacturer or KNX interfaces. Where an interface is still undocumented or unclear, the corresponding device capability remains open and cannot be released. [ETS apps](https://support.knx.org/hc/en-us/articles/360018452500-ETS-Apps-overview) · [KNX app principles](https://support.knx.org/hc/en-us/articles/360000047899-App-principles) · [Plug-in types](https://support.knx.org/hc/en-us/articles/360022152099-Plug-ins)

### Feature catalog and acceptance criteria

| ID | Feature area | Product requirements and acceptance criteria |
| --- | --- | --- |
| P01 | Project management | Create, copy, save as a template, search, sort and filter projects. Support metadata, comments, attachments, renaming and recovery. Open a complete native backup in a second local profile. [Dashboard](https://support.knx.org/hc/en-us/articles/360018502399-Dashboard-overview) · [Attachments](https://support.knx.org/hc/en-us/articles/360018506379-Attachments) |
| P02 | Workspace | Support multiple projects, room, topology, device and group views, saved search filters and columns, multiple selection, contextual actions, undo and redo. Reopen two saved views and verify that a bulk operation can be undone. [Panels](https://support.knx.org/hc/en-us/articles/360021515559-Panels-overview) · [Workspaces](https://support.knx.org/hc/en-us/articles/360007577579-Workspaces-Container) · [Menu functions](https://support.knx.org/hc/en-us/articles/360022054139-Menu-bar-Detailed) |
| P03 | Versions and collaboration | Support named versions, automatic backups, milestones, technical and editorial diffs, distinct user permissions, shared native projects and an audit log. Compare native records by stable ID. Verify that two independent edits merge against a common base, that same-field changes report a conflict, and that concurrent edits resulting in invalid references stop the merge. Split out a line or room as a subproject, then merge it back through a controlled workflow. [Archive](https://support.knx.org/hc/en-us/articles/360019850580-Project-archive) · [Project comparison](https://support.knx.org/hc/en-us/articles/5281726647954-Project-comparison) · [Split & Merge](https://support.knx.org/hc/en-us/articles/360022116820-Split-Merge) |
| P04 | Buildings and floor plans | Create buildings, floors, dwelling units, rooms, distribution boards, trades and distributed functions. Trace where devices are installed and what they control as separate relationships in a floor plan and in a list. [Building structure](https://support.knx.org/hc/en-us/articles/360021517659-Buildings-panel) |
| P05 | Topology and power | Plan the backbone, areas, lines, segments, TP, IP, RF, PL and KNX IoT media, couplers, segment couplers, repeaters, power supplies, estimated load and address capacity. Park, assign or move individual addresses and show the effects on dependent lines. [Topology](https://support.knx.org/hc/en-us/articles/360022048579-Topology-panel-Detailed) |
| P06 | Group addresses and DPTs | Manage 16-bit addresses in two-level, three-level and free-level notation. Support named ranges, reservations, DPTs, descriptions, central functions, bulk linking and renumbering with a preview. Detect DPT and length conflicts. Show read and write support for each DPT. [Group addresses](https://support.knx.org/hc/en-us/articles/360007690479-Group-Address-panel) · [Address styles](https://support.knx.org/hc/en-us/articles/360022260579-Group-Address-Style) |
| P07 | Functions, channels and objects | Detect or manually define channels, drag named buttons and channels onto functions, automatically assign suitable addresses and link several objects at once. Track the sending association, receiving associations, C/R/W/T/U/I flags and priority for each object. [Channels](https://support.knx.org/hc/en-us/articles/115001825564-Channels) · [Group objects](https://support.knx.org/hc/en-us/articles/360008521939-Group-Object) |
| P08 | Filter tables | Determine actual forwarding paths from group objects, couplers, tunnels and software participants. Identify the scope and target devices when comparing planned, programmed and read-back filter tables. Validate extended group ranges and capacity against device capabilities. [Filter tables](https://support.knx.org/hc/en-us/articles/13389977944850-Filter-Tables-overview-and-Best-Practices-for-Effective-Visualization) |
| P09 | Product catalog | Search manufacturer data, languages, device families, application program versions and product details. Import offline product packages and documented online sources with version tracking. Handle legacy product data through a separate catalog workflow. A project must reproducibly reference the exact product data version. [Online catalog](https://support.knx.org/hc/en-us/articles/115001825104-Online-Catalog) · [Product packages](https://support.knx.org/hc/en-us/articles/360022205039-Import-Add-products) |
| P10 | Device parameters and migration | Evaluate dynamic channels and modules, conditional parameter pages, visibility and dependencies, read-only fields, allowed values and manufacturer defaults. Offer templates, selective parameter and flag transfer, copying, device replacement and application program changes with conflict reporting. [Device parameters](https://support.knx.org/hc/en-us/articles/360009555839-Devices-Parameters) · [Transfer](https://support.knx.org/hc/en-us/articles/360022122920-Transfer-parameters-flags) · [Device replacement](https://support.knx.org/hc/en-us/articles/115001825984-Replace-Device) |
| P11 | Interfaces and connections | Discover interfaces automatically or select them for a project, segment or device. Measure USB, TCP and UDP KNXnet/IP tunneling, routing, Secure variants and documented remote connection methods. Distinguish active management from passive monitoring. [Connection manager](https://support.knx.org/hc/en-us/articles/4402998824210-Connection-manager) |
| P12 | Individual addresses | Detect devices in programming mode, assign addresses using the programming button or by targeting a serial number, overwrite a known address on supported devices and verify the assignment afterward. Test an occupied destination address, multiple responses and device failure. [Individual addresses](https://support.knx.org/hc/en-us/articles/360018775719-Individual-address) · [Download functions](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions) |
| P13 | Application and configuration downloads | Run full, partial and application-only downloads for explicitly supported profiles. Download changed parameters, address tables, associations and objects as supported by the profile. Read changes back and retain unresolved discrepancies. [Download details](https://support.knx.org/hc/en-us/articles/4402354036754-Download-functions-Detailed) |
| P14 | Operations | Manage queues, ordering, progress, cancellation and resumption. Coordinate parallel operations on independent lines. Treat device restart and unload as separate operations. Reconcile the resumption plan with the device after an interrupted download. [Pending operations](https://support.knx.org/hc/en-us/articles/360007580379-Pending-Operations-Container) · [Parallel online operations](https://support.knx.org/hc/en-us/articles/4402815625746-Parallel-Online-Operations) |
| P15 | Firmware | Verify the manufacturer package and target identity, perform device-specific firmware updates with progress and recovery, and read back the version. Track firmware, application program and configuration separately in the history. [Firmware updates](https://support.knx.org/hc/en-us/articles/33563655068818-Native-Firmware-Updates) |
| P16 | KNX Secure | Model KNX IP Secure, Data Secure, tunnel, backbone, tool and group keys, certificates entered manually or scanned by QR code, a protected keyring, migration to Secure and Security Proxy. Demonstrate key changes, recovery after interruption, capacity limits and a successful restore on a test installation. [KNX security management](https://support.knx.org/hc/en-us/articles/360018505379-Security) · [KNX Secure](https://support.knx.org/hc/en-us/articles/360012630199-KNX-Security-overview) |
| P17 | Device readout and reconstruction | Collect the descriptor, device ID, serial number, application and firmware versions, load status, readable properties, parameters and tables as supported by the device. Show provenance and coverage for each field. Interpret raw data using the matching product version and compare it with the planned configuration. [Device info](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info) · [Device comparison](https://support.knx.org/hc/en-us/articles/360022136799-Device-Compare) |
| P18 | Diagnostics | Support offline project checks, targeted device checks, programming mode, LEDs, line scans, communication errors, reading and sending group values, response evaluation, route tracing and online installation checks. Cover DPT errors, timeouts, filtering errors and configuration drift in tests. [Offline check](https://support.knx.org/hc/en-us/articles/360019116959-Project-check-Offline) · [Device diagnostics](https://support.knx.org/hc/en-us/articles/360019120699-Devices-Diagnostics-Detailed) · [Group diagnostics](https://support.knx.org/hc/en-us/articles/360019069020-Groups-Diagnostics-detailed) |
| P19 | Monitors and recording | Provide clearly described capture modes for group traffic, bus traffic and the application's own activity. Include filters, timestamps, raw data, decoded DPT values, source, destination, transport and application layers, repetitions, errors, bus load, long-term recording, protected export and offline replay. Passive views must never initiate a read request. [Monitors](https://support.knx.org/hc/en-us/articles/360018712880-Bus-Monitor-Group-Monitor-and-ETS-Bus-Activity-Monitor) |
| P20 | Reporting and handover | Provide room and function reports, group lists, device and parameter lists, topology, filter tables, a bill of materials, labels, programming status, revision records and installation receipts. Produce printable reports and export selected data as CSV, XML, OPC, Turtle or JSON-LD. Export keys separately for handover. [Reports](https://support.knx.org/hc/en-us/articles/360021494500-Reports-panel) · [OPC](https://support.knx.org/hc/en-us/articles/115001823310-OPC-Export) · [Semantic export](https://support.knx.org/hc/en-us/articles/13991390217362-Semantic-export) |
| P21 | Apps and manufacturer workflows | Provide native labels, templates, extended copying, device replacement, project history, device memory access and alternative interfaces. Release manufacturer adapters for project-relevant workflows such as DALI assignment, display configuration and device updates against a specific product. [ETS apps](https://support.knx.org/hc/en-us/articles/360018452500-ETS-Apps-overview) · [MyKNX app catalog](https://my.knx.org/en/shop/ets-apps) |
| P22 | KNX IoT and test installations | Represent the KNX IoT Point API and product profiles for IP-based devices in the topology. Test discovery, diagnostics and configuration on a documented IoT device. Use protocol simulators and existing virtual KNX installations as reproducible development targets. [KNX development and IoT](https://support.knx.org/hc/en-us/articles/4402060394770-KNX-Development-including-IoT-the-full-picture) |
| P23 | Home Assistant and existing installations | Import the KNX inventory from local HA configuration, registry data and separate bus observations. Record the source, role, DPT certainty and scope for each binding. Test real HA bindings in both directions and retain any technical ambiguities. [Home Assistant KNX](https://www.home-assistant.io/integrations/knx/) |
| P24 | Platforms, security and operations | Run the local service and use native projects on macOS, Windows, Linux and ARM64. Verify browser operation, separate write permissions, encrypted secrets, updates, error reporting, a sanitized support bundle and reproducible system tests. |
| P25 | ETS project migration | Convert a `.knxproj` export into a new native YAML project. On a representative export, check project metadata, group addresses and declared DPTs, topology, installed device references, links to communication objects and available room metadata against the source. Verify that unresolved records are reported, the resulting project validates, the source remains intact, and an occupied output path is refused. Compare CLI and browser results for unprotected exports. Verify import with correct, incorrect and missing credentials against the documented ETS6 protected export format. [KNX project schema](https://support.knx.org/hc/nl/article_attachments/17389755651474) · [ETS project export](https://support.knx.org/hc/en-us/articles/360020990259-Project-export) |

### Demonstrating completeness

For each catalog entry (P01–P25), the release matrix records the target, platform, supported medium, security mode, product and application program version, acceptance test and result. The project view distinguishes **planned**, **simulator-tested**, **tested on real hardware** and **released**. Hardware operations are released per supported combination. Overall acceptance requires an end-to-end test from installation setup, planning, reading and downloading through diagnostics, backup and handover. It also covers distinct device classes, a multi-line setup, a Secure installation, an interrupted download, concurrent editing, and one-way migration of a representative ETS export.

A product version may claim full functional coverage once the matrix contains evidence for every core workflow. Report device and manufacturer coverage separately for the combinations that have actually been tested. Keep the baseline versioned so new features and protocol revisions can be added as reviewable changes.

The [README](README.md#what-works-today) lists the available features and how they were tested. If the feature scope changes, update the README and the corresponding catalog entry together where applicable. This specification remains the source for the project plan and acceptance criteria.

## Native project format and getting started

A project can start from scratch or from a migrated ETS project. Add devices and links through bus inventory, targeted readout, manual planning and optional import of Home Assistant bindings. Editing, backups and version history use native YAML. Manufacturer product data is an independent source for device profiles. The `inspect-catalog` CLI command reads metadata from a `.knxprod` package for review. [KNX product data](https://support.knx.org/hc/en-us/articles/360022205039-Import-Add-products) · [KNX application programs](https://support.knx.org/hc/en-us/articles/4557435461650-Create-an-application-program)

The application runs locally on the home network. Users can open, edit, validate and back up a project while disconnected from the bus. The interface and CLI share the same project model and validation rules.

### One-way migration from ETS

The migration accepts unprotected `.knxproj` exports and standard AES-256 protected ETS6 exports through the CLI with their project password. It reads project metadata, group addresses and their declared DPTs, topology, installed device references, communication objects linked to group addresses and room metadata present in the export. The import report records coverage and unresolved references. The conversion produces a separate YAML project for continued editing and keeps keys and credentials outside the native project. [KNX project schema](https://support.knx.org/hc/nl/article_attachments/17389755651474) · [Migration commands](README.md#import-an-ets-project)

Treat imported records as evidence of the saved ETS project. Establish current device state through separate readback. Product and application references identify the source profile. Device parameter work, verified application downloads and KNX Secure configuration have their own acceptance criteria under P10, P13 and P16.

## Project model

| Element | Stored information |
| --- | --- |
| Building structure | Buildings, floors, rooms and defined areas |
| Topology | Areas, lines, segments, couplers, IP interfaces and tunnel assignments |
| Devices | Stable project ID, individual address, product profile, expected application program version, name and installation location |
| Device profile | Matching product and application program versions, parameter types and ranges, communication objects, dependencies and supported management services |
| Group addresses | Numeric address, name, description, full DPT, security mode and links to communication objects or software participants |
| Planner | Named switches with individual buttons, named actuator functions, and links with internally reserved group addresses |
| Functions and loads | Function such as lighting, shading or heating, room served, associated device channels and group addresses |
| Home Assistant | Instance, entity, attribute or action, group address, direction, data type and optional conversion profile |
| Floor plans | Floor, background, room areas, device and load positions, and optional plan markers |

References use stable IDs so a device can be renamed or moved to another installation location without changing its links. Each link records the specific communication object and its role, such as sending, receiving or responding, when the profile and configuration establish that role. Fields read from the bus record provenance, time and coverage. The model preserves unknown and ambiguous values.

The editable configuration uses versioned YAML files with a documented schema. Deterministic serialization keeps Git diffs small. Validation checks duplicate addresses, invalid references, device and channel dependencies, and incompatible DPTs. A schema change has an explicit, reproducible migration step. Keys, telegram captures and bus evidence have their own storage. Imported plan images are referenced relative to the project directory and included in a complete project backup.

### Example group addresses and bindings

This excerpt shows a possible YAML structure with example addresses and entities.

```yaml
schema_version: 1
name: Example installation
group_addresses:
  - id: living-room-ceiling-light-command
    address: "8/1/10"
    name: Ceiling light command
    dpt: "1.001"
  - id: living-room-ceiling-light-state
    address: "8/1/11"
    name: Ceiling light state
    dpt: "1.001"
home_assistant_bindings:
  - entity_id: light.living_room_ceiling
    command:
      group_address_id: living-room-ceiling-light-command
      actions:
        "0": light.turn_off
        "1": light.turn_on
    state:
      group_address_id: living-room-ceiling-light-state
      respond_to_read: true
```

## Floor plans and function view

Draw a simple plan with room areas for each floor or add a floor plan as the background. Find, place and move devices, loads and functional areas on the plan. Room boundaries and positions stay anchored to the plan when zooming. Layers and filters for lighting, shading, heating and other trades keep the plan readable. Devices and assignments are also available in a keyboard-accessible list.

The **installation location** and the **area served** are recorded separately. An actuator in a distribution board can use multiple channels to control lights in different rooms. A push button can trigger multiple functions. A light can be associated with both a KNX channel and a Home Assistant entity. Selecting an item on the plan highlights the corresponding links in the project model.

- Select an actuator or push button to see the loads or functions it controls and the group addresses that connect them.
- Select a load to see its devices, channels and software participants.
- Select a room to see the devices installed there and the functions controlled from elsewhere.

The function view distinguishes documented links, observations from the bus and unresolved assignments. Optional live states include their source and freshness. Editing the floor plan updates the project documentation. Changes to device configuration go through the programming workflow.

## Group addresses and Home Assistant

In the standard view, users work with named switches, buttons and actuator functions. Drag a function onto an individual button or select the two in sequence to connect them. Each button on a multi-button switch has its own assignment. Multiple switching targets on the same button share a group address. Scenes and logic will be separate functions for cases where a single press should trigger different commands.

The service reserves the first suitable free address in the designated range. Addresses already assigned or observed during the current session are treated as occupied. The planner reports a conflict if a new connection would join two existing assignments with separate group addresses. Unknown or incompletely inventoried devices may use other addresses. The Expert view shows group addresses, data types and the telegram monitor, with search, address ranges and bulk editing.

A new group address can be reserved in the project or assigned directly to a software participant such as Home Assistant. It is immediately visible in the plan. Subsequent links and any required coupler changes are included in the programming plan. An entity or communication object can have multiple addresses, each stored with its role.

Home Assistant appears in the topology as a software participant with its addresses. The interface links a group address to a Home Assistant action, state or attribute. For example, one address can receive on/off commands for a Home Assistant light, a second can publish its on/off state and a third can provide its dimming level. A state provider can be explicitly configured to answer `GroupValueRead` for its address. The editor checks the DPT, conversion, responders and possible feedback loops. If a Home Assistant value is unavailable, the binding suspends output and shows the state as unknown. [Home Assistant KNX integration](https://www.home-assistant.io/integrations/knx/)

The initial scope reads existing Home Assistant KNX bindings and generates reviewable configuration snippets for the supported Home Assistant version. State publication uses the documented `expose` configuration. For commands, the application generates automations as needed with `knx.telegram` triggers limited to incoming command telegrams. Changes are shown as a diff before they are applied. When a binding spans lines, planning checks the affected coupler filter tables and accounts for the Home Assistant tunnel where the installation supports it. [KNX filter tables](https://support.knx.org/hc/en-us/articles/115003363245-Filter-tables)

## KNX protocol and datapoint types

Volume 3 of the KNX System Specifications defines the structure. The most relevant sections for this application cover KNXnet/IP, standardized interfaces, communication, management and interworking. MyKNX lists the public specification collection as version 3.0.0. The DPT catalog has its own document revision. [KNX specifications](https://support.knx.org/hc/en-us/articles/360000040999-KNX-Specifications) · [MyKNX versions](https://my.knx.org/en/shop/knx-specifications) · [DPT chapter 03/07/02](https://support.knx.org/hc/en-us/articles/15392604906514-Interworking-Datapoint-types)

| Layer | Responsibility in the Rust core |
| --- | --- |
| KNXnet/IP | Discover gateways, open a TCP tunnel with a dedicated individual address, and handle connection state and reconnection. UDP tunneling and routing are separate transport modes. |
| cEMI | Preserve the message type, source address, destination type and address, priority, hop count and raw bytes. A data indication, link confirmation and bus-monitor frame are distinct events. |
| KNX transport and application services | TPCI identifies the transport relationship. APCI identifies the service, such as `GroupValueRead`, `GroupValueResponse`, `GroupValueWrite`, device descriptor access or a property query. |
| DPT and device model | The DPT defines the encoding and meaning of a group value. Device management uses the formats defined by the applicable management services and product profiles. |

The monitor shows these layers together for each event and can filter by address, service and DPT. [KNXnet/IP ISO 22510](https://www.iso.org/standard/73364.html) · [KNX monitor fields](https://support.knx.org/hc/en-us/articles/360018712880-Bus-Monitor-Group-Monitor-and-ETS-Bus-Activity-Monitor) · [KNX device information](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info)

A standard group value telegram provides the raw data and service. The full DPT comes from a confirmed project binding or matching device profile. A byte can be interpreted differently depending on the subtype. In `5.001`, byte values 0–255 represent 0–100 percent. In `5.010`, they represent a count. Temperature `9.001` uses the KNX 16-bit floating-point format. RGBW `251.600` contains several fields and validity bits. DPT IDs have a main type and subtype and are stored as strings in YAML. [Telegram decoding](https://support.knx.org/hc/en-us/articles/360018986080-Decoding-telegrams) · [DPT specification](https://support.knx.org/hc/en-us/article_attachments/15392631105682) · [RGBW device variants](https://support.knx.org/hc/en-us/articles/4644185522834-DPT-Colour-RGBW-251-600)

The DPT catalog records its source and revision. For each type, it records whether the type is listed, decodable, writable and tested with test vectors. Encoding and decoding validate bit width, ranges, reserved values and composite fields. The monitor preserves the raw data of unknown types, invalid values and malformed frames and explains their status. Manufacturer-specific behavior belongs to a device profile. KNX IP Secure on the IP connection and KNX Data Secure between participants have separate support. [KNX security](https://support.knx.org/hc/en-us/articles/360012630199-KNX-Security-overview)

## Bus inventory and reconstruction

The inventory shows individual and group addresses observed passively. Targeted management queries can add the manufacturer, serial number, device ID, loaded application program and load status, depending on the device. Supported devices provide address, association and communication object tables. Devices with no observed activity remain visible in the planned inventory. Each inventory documents its actual coverage. [KNX Device Info](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info)

For reconstruction, the service decodes readable parameters using the matching product and application program versions. Each field shows whether the value is confirmed, ambiguous, unreadable or manually documented. Raw readback data can be retained as evidence even when it cannot yet be interpreted. Project names, room assignments, plan positions and Home Assistant bindings are maintained in the native project. A snapshot represents the state observable at the time of the read. Earlier overwritten values may still be available in the native project or installation history. [KNX Device Compare](https://support.knx.org/hc/en-us/articles/360022136799-Device-Compare) · [Reconstruction from device memory](https://it-gmbh.de/knx-tools/ets-apps/rekonstruktion/)

The current System 7 reader verifies the table reference and embedded individual address before returning address and association evidence for the supported layout. The offline planner uses this evidence to preserve existing associations and reject occupied objects or group addresses. For commissioning, verify each live communication object's role and flags, compile the matching group object descriptors, and demonstrate recovery from interruption for the exact application profile.

### System 7 partial-download profiles

The current implementation covers two MDT applications on plain TP1 with mask `0x0705`. It reads the installed application and hardware type, validates the active toggle mode and descriptors against the selected profile, and creates a scoped plan from a fresh device snapshot.

| Product and application | Supported configuration | Evidence |
| --- | --- | --- |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | Independent one-bit toggles for buttons 3–8. Buttons 3 and 4 support switch objects 20 and 30. For buttons 5–8, switch, feedback, and status LED objects are 40/41/96, 50/51/97, 60/61/98, and 70/71/99. Feedback is optional for button 5 when used without its status LED. | Lower-row association downloads, restart readback, and precise parameter-byte transport verified on TP1 hardware. Synthetic tests cover second-row switch links and the LED mode transition. |
| MDT BE-TA55P4.02 · `M-0083_A-0226-20-90A5` | Independent one-bit toggle on button 3. The scope includes switch object 20 and status LED object 54. The LED can be linked to a fresh external status group. Replacing its single association requires the exact old group. | Switch and LED association downloads followed by restart readback verified on TP1 hardware. |

On the eight-button keypad, an LED may share a new feedback group supplied in the same operation. To reuse an existing feedback group, the live validator checks the button's existing switch and feedback objects for exactly one active association each. Reuse authorization applies to the specific new LED association. On the four-button keypad, the live validator requires an active switch link before linking the LED to a fresh external status group. The `--replace-status-led-from` option additionally requires an exact match against the LED's single active association. The former group remains in the address table, so other associations can continue to use it. [System 7 image builder](src/system7_image.rs)

The `read-system7-leds` command reports the active associations, communication descriptors and the raw and decoded settings of the supported status LEDs. The `--configure-status-leds` option permits the function bits in the low nibble of each explicitly linked status LED to be set to external-object mode. The preview records the prior and requested byte at its exact address. A load-state machine 3 update writes the changed parameter bytes in place and verifies the device's memory response. The mode change preserves color, blinking, priority, and other parameter bytes. The parameter write transport is hardware-verified. The external-mode transition is covered by simulation tests. [System 7 image builder](src/system7_image.rs)

Both profiles use the group address segment at `0x4000`, the association segment at `0x4201`, and the group object segment at `0x4400`. The eight-button profile has a 464-byte group object segment followed by 586 parameter bytes at `0x45d0`. The four-button profile has a 272-byte group object segment followed by 334 parameter bytes at `0x4510`. Each download writes the active table ranges. It keeps the embedded individual address outside those ranges and carries forward the existing link order. Selected descriptors can gain the communication-enable bit. [System 7 image builder](src/system7_image.rs)

The preview ID binds the requested image to the device snapshot. An apply checks it against a new snapshot, then saves the three original table segments, the original parameter digest, and any planned parameter byte changes in a private backup. A local lock coordinates CLI programming sessions that use the same gateway address and port. After restart, the command checks the written ranges, the individual address, the loaded states, and the expected parameter contents. If verification fails during the command, recovery checks that any changed parameter bytes match the attempted values before restoring the touched ranges. A separate restore from backup after process exit and end-to-end interruption testing remain acceptance work under P13 and P14. [System 7 download procedure](src/system7_download.rs)

## Collaboration and version control

Two people can work on the same project concurrently. Changes are based on a specific project revision. If the revision has advanced, the service offers a three-way comparison of the common revision and both edits. Independent changes can be merged after validation. Edits to the same value or dependent function are shown as conflicts. The browser and CLI handle stale revisions in the same way.

The service separately compares the last confirmed installation state, a fresh readback and the planned change. If a group link has changed on the device and the second person is planning a new switch-off delay, the preview shows both changes. Both can be accepted if the device profile confirms they are valid together. The project revision identifies the edited state. Readback verification provides evidence of the observed bus state.

## Device programming

Installations can document which actuator output supplies fixtures that require continuous mains power. The planner must resolve address, scene, central command and Home Assistant links before allowing a protected output to switch or dim its load. Fixture actions should use the smart-light integration. Imported labels and group addresses alone do not establish the downstream wiring.

The product scope includes individual addresses, device application programs, parameters, communication object associations and coupler filter tables. Support is reported per product, application program version and operation. The profile captures device-specific download procedures and how parameter changes affect dynamic communication objects. For initial commissioning, the interface guides the user through device identification, address assignment, application program selection and verification on the target device. [KNX download functions](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions)

1. The application creates a preview from a specific project revision showing the devices, scopes and couplers the operation would write to.
2. Immediately before writing, it reads the affected scopes again wherever the device supports it. Conflicts and unknown contents within the write scope block automatic execution for that scope.
3. After approval, the service performs the planned device steps. A single service coordinates concurrent programming operations requested by its clients.
4. The service verifies the written contents using device-specific readback. A transport or link acknowledgment establishes delivery at that layer only. If interrupted, the service records confirmed, failed and unverified steps individually. Resuming starts with a fresh comparison of the remaining plan.
5. Each operation produces a receipt with the project version, device identity, time, affected scopes and verification status. Reverting to a previous state requires its own validated programming plan.

External tools can write directly to the bus. Reconciliation detects discrepancies in readable scopes. A shared programming lock requires all participating tools to program through our service.

## Runtime, interface and operations

Rust implements the protocol, project model, validation, CLI and local service. Tokio and Axum provide asynchronous network access, an HTTP API and WebSocket events. The service serves the bundled Svelte and TypeScript interface. Desktop and mobile devices use the same browser interface. The service maintains the KNX tunnel and distributes events to all open interfaces. [Rust platforms](https://doc.rust-lang.org/stable/rustc/platform-support.html) · [Axum WebSocket](https://docs.rs/axum/latest/axum/extract/ws/index.html)

Target platforms for the service are macOS, Windows and Linux on x86-64 and ARM64. The targets also include Linux containers on both architectures and an optional HAOS app with Ingress. Release notes identify which combinations were built and tested. Browser testing covers Safari, Firefox and Chromium on desktop, Safari on iOS and Chrome on Android. [Home Assistant Ingress](https://contributors.home-assistant.io/apps/guides/ingress/)

The service filters and batches telegrams, limits the live buffer and reports gaps caused by overload or connection loss. The interface renders only visible rows in long lists. Longer bus queries run as cancellable jobs with progress reporting. Measure startup time, memory use during sustained operation, search latency and time from receiving a telegram to displaying it. The reproducible test profile includes an ARM64 computer, a larger project and replay of recorded telegrams.

Local single-user mode uses loopback. For home-network access, the service checks identity and permissions for reading, editing and programming. Device and Home Assistant keys are stored outside the project files. A project backup includes the model, plans and selected evidence. Restoring the project directory is independent of programming the installation.

## Implementation and acceptance

| Phase | Acceptance criteria |
| --- | --- |
| 1 · Native project and bus monitor | Create an empty project and migrate a plain `.knxproj` export into a separate native file. Edit YAML and verify the same content in the browser and CLI. Connect a switch and actuator visually, verify the automatically assigned address in YAML and reuse it for another switch. Open a separate TCP tunnel, reconnect after connection loss and display telegrams with service, addresses, raw data and decoded DPT value. Reproduce unknown and malformed telegrams using a capture. |
| 2 · Floor plan and HAOS | Create two floors, add a floor plan, place devices and loads, and trace a central actuator's links to multiple rooms in both directions. Restore the plan, image and links from the project backup. Export separate command and state bindings for a Home Assistant light. Import an entity with multiple target addresses and validate the generated configuration against the supported Home Assistant version. |
| 3 · Device readout and project reconciliation | Read the application program version, communication object links and at least one supported parameter from a real device. Show differences against a native project. Merge two concurrent project edits based on a common revision and reproduce an overlapping conflict. |
| 4 · Programming | Plan, write and verify a change on a specified device and application program version. Reproduce a change made in the meantime and an interrupted operation with partial success. Identify dependent couplers and tables in the plan. |
| 5 · Platforms and additional devices | Verify installation and offline project editing on each released platform. Test the mobile interface and HAOS Ingress with WebSockets. Add device profiles, DPTs, transport variants and Secure capabilities using dedicated test vectors and devices. |

The service reserves a dedicated tunnel address for the live test. Historical Home Assistant project context, its current YAML configuration and actual observation windows for telegrams carry separate provenance. Import can update an existing native project file only through a separate reconciliation.

The current device management implementation provides active device descriptor readout, optional standard property queries on plain TP1, and explicit address programming by serial number. The address command first presents the plan. Applying the plan checks the identity and destination, sends a targeted write request and verifies the address by reading it back against the serial number. Full application and parameter downloads will be added as further write operations per device profile. [Address download](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions) · [Line scan and descriptor](https://support.knx.org/hc/en-us/articles/360018709580-Line-Scan-detailed)
