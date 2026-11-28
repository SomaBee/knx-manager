use std::{
    fs,
    io::{BufRead, BufReader, Cursor, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    time::Duration,
};

use serde_json::Value;
use zip::{AesSalt, ZipWriter, write::SimpleFileOptions};

const METADATA: &str = r#"<KNX xmlns="http://knx.org/xml/project/22" CreatedBy="ETS6">
    <Project Id="P-ABCD"><ProjectInformation Name="Lighting &amp; shading" GroupAddressStyle="ThreeLevel"/></Project>
</KNX>"#;

const INSTALLATION: &str = r#"<KNX xmlns="http://knx.org/xml/project/22" CreatedBy="ETS6">
    <Project Id="P-ABCD"><Installations><Installation BCUKey="secret-that-must-stay-in-the-export">
        <Topology><Area Id="P-ABCD-0_A-1" Address="1"><Line Id="P-ABCD-0_L-1" Address="2">
            <Segment Id="P-ABCD-0_S-1" Number="0" MediumTypeRefId="MT-0">
                <DeviceInstance Id="P-ABCD-0_DI-1" Address="7" Name="Hall switch" ProductRefId="M-0001_H-0001_P-0001"/>
            </Segment>
        </Line></Area></Topology>
        <GroupAddresses><GroupRanges><GroupRange Id="P-ABCD-0_GR-1" RangeStart="2048" RangeEnd="4095" Name="Lights">
            <GroupAddress Id="P-ABCD-0_GA-1" Address="2563" Name="Hall light" DatapointType="DPST-1-1"/>
        </GroupRange></GroupRanges></GroupAddresses>
    </Installation></Installations></Project>
</KNX>"#;

fn write_ets_export(path: &Path, installation: &str) {
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    for (name, xml) in [
        ("P-ABCD/project.xml", METADATA),
        ("P-ABCD/0.xml", installation),
    ] {
        archive
            .start_file(name, SimpleFileOptions::default())
            .unwrap();
        archive.write_all(xml.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
}

fn write_protected_ets_export(path: &Path, outer_project_id: &str) {
    // ETS6's derived ZIP credential for the synthetic project password "test".
    let zip_password = b"2+IIP7ErCPPKxFjJXc59GFx2+w/1VTLHjJ2duc04CYQ=";
    let mut inner = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, xml, salt_byte) in [("project.xml", METADATA, 1), ("0.xml", INSTALLATION, 2)] {
        let options = SimpleFileOptions::default()
            .with_aes_encryption_and_salt(zip_password, AesSalt::Aes256([salt_byte; 16]));
        inner.start_file(name, options).unwrap();
        inner.write_all(xml.as_bytes()).unwrap();
    }
    let inner_bytes = inner.finish().unwrap().into_inner();
    let mut outer = ZipWriter::new(fs::File::create(path).unwrap());
    outer
        .start_file(
            format!("{outer_project_id}.zip"),
            SimpleFileOptions::default(),
        )
        .unwrap();
    outer.write_all(&inner_bytes).unwrap();
    outer.finish().unwrap();
}

fn run(dir: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_knx-manager"))
        .args(arguments)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn import_with_password(dir: &Path, source: &str, destination: &str, input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_knx-manager"))
        .args(["import-ets", source, destination, "--password-stdin"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn check_success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn imports_a_project_into_valid_native_yaml_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("fixture.knxproj");
    write_ets_export(&source, INSTALLATION);
    let original = fs::read(&source).unwrap();
    let conversion = run(
        dir.path(),
        &["import-ets", "fixture.knxproj", "converted.yaml"],
    );
    let report: Value = serde_json::from_slice(&check_success(conversion)).unwrap();
    assert!(report.is_object());
    let yaml = fs::read_to_string(dir.path().join("converted.yaml")).unwrap();
    let project: Value = serde_yaml_ng::from_str(&yaml).unwrap();
    assert_eq!(project["name"], "Lighting & shading");
    assert_eq!(project["group_addresses"][0]["address"], "1/2/3");
    assert_eq!(project["group_addresses"][0]["dpt"], "1.001");
    assert_eq!(
        project["home_inventory"]["registered_devices"][0]["individual_address"],
        "1.2.7"
    );
    assert!(!yaml.contains("secret-that-must-stay-in-the-export"));
    let validated = check_success(run(dir.path(), &["validate", "converted.yaml"]));
    assert!(
        String::from_utf8(validated)
            .unwrap()
            .contains("group addresses")
    );
    assert!(
        !run(
            dir.path(),
            &["import-ets", "fixture.knxproj", "converted.yaml"]
        )
        .status
        .success()
    );
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(
        fs::read_to_string(dir.path().join("converted.yaml")).unwrap(),
        yaml
    );
}

#[test]
fn rejects_an_invalid_ets_export_without_creating_a_project() {
    let dir = tempfile::tempdir().unwrap();
    write_ets_export(&dir.path().join("broken.knxproj"), "<KNX><Project>");
    let failure = run(
        dir.path(),
        &["import-ets", "broken.knxproj", "converted.yaml"],
    );
    assert!(!failure.status.success());
    assert!(!dir.path().join("converted.yaml").exists());
    assert!(!failure.stderr.is_empty());
}

#[test]
fn imports_protected_ets6_exports_only_with_the_supplied_password_and_matching_id() {
    let dir = tempfile::tempdir().unwrap();
    write_ets_export(&dir.path().join("plain.knxproj"), INSTALLATION);
    let source = dir.path().join("protected.knxproj");
    write_protected_ets_export(&source, "P-ABCD");
    let original = fs::read(&source).unwrap();

    let missing = run(
        dir.path(),
        &["import-ets", "protected.knxproj", "missing.yaml"],
    );
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--password-stdin"));
    assert!(!dir.path().join("missing.yaml").exists());

    let wrong = import_with_password(
        dir.path(),
        "protected.knxproj",
        "wrong.yaml",
        b"incorrect fixture password\n",
    );
    let error = String::from_utf8_lossy(&wrong.stderr);
    assert!(!wrong.status.success());
    assert!(error.contains("password is incorrect"));
    assert!(!error.contains("incorrect fixture password"));
    assert!(!dir.path().join("wrong.yaml").exists());

    let protected = check_success(import_with_password(
        dir.path(),
        "protected.knxproj",
        "protected.yaml",
        b"test\r\n",
    ));
    let unprotected = check_success(run(
        dir.path(),
        &["import-ets", "plain.knxproj", "plain.yaml"],
    ));
    assert_eq!(protected, unprotected);
    assert_eq!(
        fs::read(dir.path().join("protected.yaml")).unwrap(),
        fs::read(dir.path().join("plain.yaml")).unwrap()
    );
    assert_eq!(fs::read(source).unwrap(), original);

    write_protected_ets_export(&dir.path().join("mismatched.knxproj"), "P-ABCE");
    let mismatched =
        import_with_password(dir.path(), "mismatched.knxproj", "mismatch.yaml", b"test");
    assert!(!mismatched.status.success());
    assert!(String::from_utf8_lossy(&mismatched.stderr).contains("archive project ID"));
    assert!(!dir.path().join("mismatch.yaml").exists());
}

#[test]
fn browser_import_converts_the_upload_without_replacing_the_open_project() {
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.knxproj");
    write_ets_export(&path, INSTALLATION);
    let archive = fs::read(path).unwrap();
    let active = "schema_version: 1\nname: Active project\n";
    fs::write(dir.path().join("active.yaml"), active).unwrap();
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_knx-manager"))
            .args(["serve", "active.yaml", "--listen", "127.0.0.1:0"])
            .current_dir(dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut started = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut started)
        .unwrap();
    let address = started
        .trim()
        .strip_prefix("Planner available at http://")
        .unwrap();

    let convert = |origin: &str, archive: &[u8]| {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(stream, "POST /api/import/ets HTTP/1.1\r\nHost: {address}\r\nOrigin: {origin}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n", archive.len()).unwrap();
        stream.write_all(archive).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    };

    assert!(convert("http://external.example", &archive).starts_with("HTTP/1.1 403"));
    let origin = format!("http://{address}");
    assert!(convert(&origin, b"invalid ZIP").starts_with("HTTP/1.1 422"));
    let response = convert(&origin, &archive);
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("cache-control: no-store"));
    let (_, body) = response.split_once("\r\n\r\n").unwrap();
    let result: Value = serde_json::from_str(body).unwrap();
    assert!(
        result["yaml"]
            .as_str()
            .unwrap()
            .contains("name: Lighting & shading")
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("active.yaml")).unwrap(),
        active
    );
}

#[test]
fn system7_plan_preserves_observed_links_and_refuses_a_reserved_address() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("baseline.yaml"),
        "schema_version: 1\nname: Test installation\ngroup_addresses:\n  - id: reserved\n    name: Reserved\n    address: '4/1/9'\n",
    ).unwrap();
    let snapshot = serde_json::json!({
        "individual_address": "2.3.4", "tunnel_address": "2.3.1", "mask_version": "0x0705",
        "raw_descriptor_response_cemi_hex": "",
        "group_address_table": {"start_address": "0x4000", "declared_entries": 2, "raw_hex": "0223042107"},
        "association_table": {"start_address": "0x4201", "declared_entries": 1, "raw_hex": "010100"},
    });
    fs::write(
        dir.path().join("tables.json"),
        serde_json::to_vec(&snapshot).unwrap(),
    )
    .unwrap();
    let mut args = vec![
        "plan-system7-links",
        "2.3.4",
        "--readback",
        "tables.json",
        "--baseline-project",
        "baseline.yaml",
        "--application",
        "M-0083_A-0224-20-FC8F",
        "--link",
        "60=4/1/9",
    ];
    let rejected = run(dir.path(), &args);
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8(rejected.stderr)
            .unwrap()
            .contains("already used or reserved")
    );

    args.pop();
    args.extend(["60=4/1/6", "--link", "61=4/1/6"]);
    let output = check_success(run(dir.path(), &args));
    let plan: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(plan["new_links"].as_array().unwrap().len(), 2);
    assert_eq!(
        plan["projected_tables"]["associations"],
        serde_json::json!([
            {"tsap": 2, "asap": 0, "group_address": 0x2107},
            {"tsap": 1, "asap": 60, "group_address": 0x2106},
            {"tsap": 1, "asap": 61, "group_address": 0x2106},
        ])
    );
}

#[test]
fn merges_independent_project_edits_and_rejects_conflicting_edits() {
    let dir = tempfile::tempdir().unwrap();
    let project = "schema_version: 1\nname: House\ngroup_addresses:\n  - id: hall\n    name: Hall\n    address: '1/2/3'\n    dpt: '1.001'\n";
    let ours = project.replace("name: Hall\n", "name: Hall lights\n");
    let theirs = project.replace("address: '1/2/3'", "address: '1/2/4'");
    let conflict = project.replace("name: Hall\n", "name: Entry lights\n");
    for (file, content) in [
        ("base.yaml", project),
        ("ours.yaml", &ours),
        ("theirs.yaml", &theirs),
        ("conflict.yaml", &conflict),
    ] {
        fs::write(dir.path().join(file), content).unwrap();
    }
    let diff = check_success(run(dir.path(), &["diff", "base.yaml", "ours.yaml"]));
    let changes: Vec<Value> = serde_json::from_slice(&diff).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0]["path"]["field"], "name");
    check_success(run(
        dir.path(),
        &[
            "merge",
            "base.yaml",
            "ours.yaml",
            "theirs.yaml",
            "--output",
            "merged.yaml",
        ],
    ));
    let output = fs::read_to_string(dir.path().join("merged.yaml")).unwrap();
    assert!(output.contains("Hall lights") && output.contains("1/2/4"));
    let rejected = run(
        dir.path(),
        &[
            "merge",
            "base.yaml",
            "ours.yaml",
            "conflict.yaml",
            "--output",
            "rejected.yaml",
        ],
    );
    assert!(!rejected.status.success());
    let conflicts: Vec<Value> = serde_json::from_slice(&rejected.stdout).unwrap();
    assert_eq!(conflicts[0]["path"]["field"], "name");
    assert!(!dir.path().join("rejected.yaml").exists());
}
