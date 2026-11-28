# KNX Manager

[![CI](https://github.com/SomaBee/knx-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/SomaBee/knx-manager/actions/workflows/ci.yml)

KNX Manager is a local engineering tool for planning, documenting, diagnosing, and commissioning KNX installations. The main browser view lets you work with named buttons, devices, and functions. KNX Manager handles group addresses behind the scenes. Expert view exposes protocol diagnostics, addresses, and data types.

The goal is to support the full lifecycle of a KNX installation, from floor plans to commissioning and handover. ETS6 Professional serves as the reference for the feature set. KNX Manager uses its own YAML project format designed for version control, integrates with Home Assistant, and serves the browser interface from a local Rust service. [Full specification](SPEC.md)

## What works today

| Area | What works today |
| --- | --- |
| Projects and planner | Create and validate native YAML projects. In the browser, assign one or more switching functions to individual buttons on a multi-button switch. The planner reserves group addresses automatically and saves changes atomically. |
| ETS migration | Convert a `.knxproj` export into a new native YAML project. The CLI also accepts AES-256 protected ETS6 exports with their project password. The import covers project metadata, group addresses and declared DPTs, topology, installed device references, linked communication objects, and available room metadata. Verified with a real ETS6 export and public ETS4 and ETS6 samples, including a protected ETS6 example. |
| Project comparison and merge | Compare native projects by stable ID. Merge two revisions against a common base and review conflicts before writing to a new file. |
| Home Assistant import | Create a new project from KNX configuration, the area registry, cataloged devices and groups, and passive bus observations. Imported data retains its source, including conflicting entries. |
| Manufacturer catalog inspection | Read manufacturer, catalog, product, hardware, and application metadata from a `.knxprod` package. |
| Telegram monitor | Passively receive telegrams over KNXnet/IP TCP. View source and destination addresses, service codes, raw data, and values for supported datapoint types (DPTs) in the browser or as JSON. Verified on a real KNX installation. |
| Active device query | Read a type 0 device descriptor from a specific individual address. The result includes the mask version, medium, and raw response. An optional property inspection reports individual outcomes for a bounded set of standard device properties. Descriptor readback and property queries were verified on a real TP1 device. |
| System 7 table readback and planning | Capture group address and association tables from the supported `0x0705` layout. Project new links over a saved readback for the MDT BE-TA55P8.02 application. Table reads have been verified on TP1 hardware. |
| System 7 partial download | Preview and apply scoped links for [supported MDT push buttons](#apply-new-links-to-a-supported-mdt-keypad). Both profiles have verified TP1 table downloads, including status link programming. The parameter transport has been verified on TP1. The external-mode transition is tested in simulation. |
| Individual address programming | Preview a serial-number-based address change and explicitly apply it on an unencrypted, directly connected TP segment. The write and subsequent readback have been verified in simulation. |

The browser planner and migration tools work on project files. KNX management runs through separate CLI commands. The specification tracks application and parameter downloads, broader device readback, and the remaining acceptance criteria.

## Planned features

- **Floor plans and functions.** Map rooms and devices, connect installation locations to the functions they control, and integrate Home Assistant in both directions.
- **Device catalog and readback.** Build device profiles from catalog data, evaluate dynamic parameters and communication objects, and compare address, association, and communication object tables read from a device with the project.
- **Commissioning.** Load applications, parameters, and group tables for verified device profiles. Account for couplers and filter tables, record partial successes, and read back changes.
- **Professional workflows.** Manage project archives, support collaborative editing and audit history, generate reports, back up and restore projects, and support KNX Secure, KNX IoT, and additional interfaces.

The full catalog covers 25 feature areas with acceptance criteria for core workflows, device profiles, and manufacturer adapters. [Feature catalog and acceptance criteria](SPEC.md#feature-catalog-and-acceptance-criteria)

## Run locally

You need Rust 1.89 or newer with Cargo and a current browser. You can use the planner without a KNX gateway.

```sh
cargo run --locked -- init project.yaml --name "My KNX installation"
cargo run --locked -- validate project.yaml
cargo run --locked -- serve project.yaml
```

After building, you can run the same commands with the binary directly, for example `./target/debug/knx-manager serve project.yaml`.

Open the project at [localhost:8787](http://127.0.0.1:8787). Name a switch and an actuator function, then drag the function onto the desired button. For keyboard or touchscreen use, select the two items in sequence. Multiple switching targets assigned to the same button share a group address. Open **Expert view** to see technical details.

The planner saves assignments in YAML. Saving an edit reformats the YAML file and may remove comments.

### Configure the address range

The planner reserves a group address for switching. Additional switches linked to the same actuator reuse its address. The default range is `15/0/1` through `15/0/255`. To change it, set `allocation.start` and `allocation.end` in the YAML. The planner skips addresses used in the project and addresses the monitor has seen during the current session. For an existing installation, choose a range based on the known addresses already in use.

```yaml
schema_version: 1
name: My KNX installation
allocation:
  start: "15/0/1"
  end: "15/0/255"
group_addresses:
  - id: example-light
    address: "1/0/1"
    name: Light status
    dpt: "1.001"
```

You can enter group addresses in two-level or three-level notation or as decimal values. IDs and numeric addresses must be unique. The monitor displays raw group values when a group address has no assigned DPT.

## Receive telegrams

Replace the example gateway and individual address with your KNXnet/IP interface and the address of a free TCP tunnel endpoint. Live monitoring requires both arguments.

```sh
cargo run --locked -- monitor --project project.yaml \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.3 --duration 30

cargo run --locked -- serve project.yaml \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.3
```

`monitor --json` prints one JSON object per event. Without `--duration`, the monitor runs until you press Ctrl+C. The service uses KNXnet/IP connection control to receive existing telegrams. It can currently decode eight DPT subtypes and shows the remaining values as raw data. Planner assignments belong to the local project file.

## Import an ETS project

Export your project from ETS as a `.knxproj` file and convert it locally. [ETS project export](https://support.knx.org/hc/en-us/articles/360020990259-Project-export)

```sh
cargo run --locked -- import-ets example.knxproj migrated.yaml
cargo run --locked -- validate migrated.yaml
cargo run --locked -- serve migrated.yaml
```

The destination defaults to `project.yaml`. The CLI writes a new file and prints a JSON import report. Use **Import an ETS project** in the browser to convert an unprotected export and download a separate native YAML file. Continue editing and versioning the migrated project in YAML.

For an AES-256 protected ETS6 export, use `import-ets --password-stdin` and pass the project's password through standard input. The import uses the password to authenticate the archive and excludes project keys and credentials from the YAML. [KNX project schema](https://support.knx.org/hc/nl/article_attachments/17389755651474)

The initial conversion brings across project information, group addresses and declared DPTs, topology, installed device references, linked communication objects, and room metadata where the export supplies it. The imported records describe the saved project. Confirm the installation state separately before commissioning. [KNX project schema](https://support.knx.org/hc/nl/article_attachments/17389755651474)

## Import an installation from Home Assistant

```sh
cargo run --locked -- import-home home.yaml \
  --ha-knx knx.yaml --areas areas.json --ha-context knx-context.json --bus observations.ndjson
```

`--ha-knx` accepts a Home Assistant `knx` section or a standalone Home Assistant KNX YAML file. `--areas` accepts a sanitized JSON registry with `areas`, `devices`, and `entities` lists. `--ha-context` accepts a prepared Home Assistant KNX project context with `devices`, `groups`, and `objects` lists as well as `topology` and `group_ranges`. `--bus` accepts NDJSON from the passive monitor. These three supplementary inputs are optional. The new project retains the source of imported data. The command creates a new file, which you can check with `validate` before opening it. [Import model and examples](src/home_import.rs)

## Compare or merge native projects

```sh
cargo run --locked -- diff before.yaml after.yaml
cargo run --locked -- merge base.yaml ours.yaml theirs.yaml --output merged.yaml
```

The diff reports changes by stable ID as JSON. The merge uses `base.yaml` as the common revision and combines independent changes from the two edited projects. Conflicts produce a JSON report and stop the merge. A successful merge validates and creates a new YAML file. Use a new output path for each result.

## Inspect a manufacturer catalog

```sh
cargo run --locked -- inspect-catalog product.knxprod
```

The JSON report lists manufacturer, catalog item, product, hardware, and application metadata. It also reports the number of parameters, communication objects, channels, and modules found in each application program. Inspection reads the package locally and leaves the project untouched. [KNX product packages](https://support.knx.org/hc/en-us/articles/360022205039-Import-Add-products)

## Read a device descriptor and plan an address change

```sh
cargo run --locked -- device-info 1.1.20 \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4

cargo run --locked -- device-info 1.1.20 --properties \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4

cargo run --locked -- program-address \
  --serial 00A1B2C3D4E5 --current 1.1.20 --to 1.1.21
```

`device-info` sends a targeted read request and reports the device descriptor, medium, and mask version as JSON. On supported plain TP1 devices, `--properties` also queries the manufacturer ID, serial number, firmware revision, interface objects, and application program details. The JSON report shows the outcome of each query.

### Read tables and plan new links

```sh
cargo run --locked -- read-system7-tables 1.1.20 \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4 > tables.json

cargo run --locked -- plan-system7-links 1.1.20 --readback tables.json \
  --baseline-project project.yaml --application M-0083_A-0224-20-FC8F \
  --link 60=15/0/21 --link 61=15/0/22 --link 98=15/0/22
```

The readback requires the matching table layout and verifies the device address stored in its group address table. The offline planner supports `M-0083_A-0224-20-FC8F` and uses the saved associations and the addresses in the supplied projects. It adds links only to unassigned objects and preserves the order of other associations. Verify the installed application ID and the intended object roles independently.

### Apply new links to a supported MDT keypad

Run `download-system7-links` to preview the change on a plain TP1 line. The command selects the profile by hardware type and installed application. It checks the load states, live button parameters, object descriptors, and current associations. You can supply `--serial` if the device exposes a production serial number. Supply each relevant existing project with `--baseline-project` to reserve its group addresses.

| Product and application | Button | Supported object links |
| --- | --- | --- |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 3, second row left | Switch 20 only |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 4, second row right | Switch 30 only |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 5, third row left | Switch 40, optional feedback 41 and status LED 96 |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 6, third row right | Switch 50, feedback 51, optional status LED 97 |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 7, bottom left | Switch 60, feedback 61, optional status LED 98 |
| MDT BE-TA55P8.02 · `M-0083_A-0224-20-FC8F` | 8, bottom right | Switch 70, feedback 71, optional status LED 99 |
| MDT BE-TA55P4.02 · `M-0083_A-0226-20-90A5` | 3, bottom left | Switch 20, optional external status LED 54 on a separate group |

Each selected button needs an existing independent one-bit toggle configuration. Use distinct group addresses for the switch and feedback. On the eight-button keypad, configure the status LED to react to an external object and link it to that button's feedback address. On an already linked button, supply the LED link alone to reuse its feedback group. The command checks for a single active association on each existing switch and feedback object. If the button has a switch link and still needs feedback, supply the new feedback and LED links together.

On the four-button keypad, an LED-only retrofit can add object 54 to a new one-bit status group published by an external source once the switch link is active.

Use `read-system7-leds` with the device address, gateway and tunnel address to inspect the supported keypads. The report includes LED mode, colors, active associations, descriptors, and device-wide lock and power-return settings.

Use `--configure-status-leds` to include an external-mode change for the LEDs listed in `--link`. The preview lists the exact parameter bytes that would change. Color, blinking, and priority settings retain their current values. To replace an existing link on four-button object 54, supply the exact current group with `--replace-status-led-from` and a fresh group with `--link`. The device must report a single active association for the LED at the expected old address.

```sh
# Read current LED settings and links
cargo run --locked -- read-system7-leds 1.1.20 \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4

# Eight-button keypad switch, feedback, and LED example
cargo run --locked -- download-system7-links 1.1.20 \
  --baseline-project project.yaml --gateway 192.0.2.10:3671 --tunnel-address 1.1.4 \
  --link 60=15/0/21 --link 61=15/0/22 --link 98=15/0/22

# Add a status LED when feedback object 51 already uses 15/0/24
cargo run --locked -- download-system7-links 1.1.20 \
  --baseline-project project.yaml --gateway 192.0.2.10:3671 --tunnel-address 1.1.4 \
  --link 97=15/0/24 --configure-status-leds

# Four-button keypad example
cargo run --locked -- download-system7-links 1.1.22 \
  --baseline-project project.yaml --gateway 192.0.2.10:3671 --tunnel-address 1.1.4 \
  --link 20=15/0/23

# Replace the four-button keypad's status LED group
cargo run --locked -- download-system7-links 1.1.22 \
  --baseline-project project.yaml --gateway 192.0.2.10:3671 --tunnel-address 1.1.4 \
  --link 54=15/0/26 --replace-status-led-from 15/0/25
```

Apply the preview by repeating the command with the same options plus `--apply PLAN_ID --backup /private/path/keypad-tables.json`. The command reads the device again and saves the original tables before writing. It preserves every existing association outside the explicitly selected replacement and changes only the communication-enable bit of a selected object descriptor when needed. The keypad restarts briefly. After reconnecting, the command verifies the written table ranges, individual address, and expected parameter contents.

The example `program-address` command previews the change. To apply it, supply `--apply`, `--target-verified-free`, `--gateway`, and a dedicated `--tunnel-address`, along with the exact device serial number. The write path supports unencrypted serial number programming on a directly connected TP segment. It reads the serial number before and after the write. Before setting `--target-verified-free`, confirm that the address is unused in the installation, including reserved tunnel endpoints, and that this tool has exclusive use of the line for programming during the operation.

## Development and documentation

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

CI checks the code on Linux, macOS, and Windows. We update **What works today** as the working feature set changes. The [specification](SPEC.md) tracks new requirements, device coverage, and acceptance criteria. It defines how we record planned work, simulator results, and hardware verification for each supported configuration.
