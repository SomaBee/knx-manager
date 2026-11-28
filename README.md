# KNX-Projektverwaltung

Rust-Dienst mit lokalem Browser-Monitor und eigenem YAML-Projektformat. Der Produktumfang und die Ausbaustufen stehen in [SPEC.md](SPEC.md).

## Projekt anlegen und öffnen

```sh
cargo run --locked -- init project.yaml --name "Meine KNX-Anlage"
cargo run --locked -- validate project.yaml
cargo run --locked -- serve project.yaml
```

Nach einem Build können dieselben Befehle direkt mit `./target/debug/knx-manager` ausgeführt werden, etwa `./target/debug/knx-manager serve project.yaml`.

Die Projektansicht ist dann unter [localhost:8787](http://127.0.0.1:8787) erreichbar. Im Planer kannst du Schalter und Aktorfunktionen benennen und eine Funktion auf eine Taste ziehen. Mit Tastatur oder Touchscreen wählst du Taste und Funktion nacheinander aus. Ein Mehrfachtaster hat separat belegbare Tasten. Mehrere Schaltziele an derselben Taste verwenden eine gemeinsame Gruppenadresse. In der Expertenansicht findest du die Adressen und den Telegrammmonitor.

Die Zuordnung wird im YAML gespeichert. Beim Speichern einer Änderung formatiert der Planer die YAML-Datei neu. Kommentare können dabei entfallen.

Der Planer reserviert selbst eine Schaltadresse. Ein weiterer Schalter am gleichen Aktor verwendet die vorhandene Adresse. Standardmäßig reserviert der Planer innerhalb von `15/0/1` bis `15/0/255`. Bei Bedarf kann der Bereich im YAML mit `allocation.start` und `allocation.end` festgelegt werden. Der Planer überspringt Adressen aus dem Projekt und Adressen, die der Monitor in dieser Sitzung bereits gesehen hat. Für eine bestehende Anlage einen geeigneten Bereich anhand des bekannten Bestands auswählen.

```yaml
schema_version: 1
name: Meine KNX-Anlage
allocation:
  start: "15/0/1"
  end: "15/0/255"
group_addresses:
  - id: beispiel-licht
    address: "1/0/1"
    name: Lichtstatus
    dpt: "1.001"
```

Gruppenadressen können in Zwei- oder Dreiebenen-Notation oder als Dezimalwert angegeben werden. IDs und numerische Adressen müssen eindeutig sein. Ein fehlender DPT lässt den Gruppenwert im Monitor als Rohdaten sichtbar.

## Telegramme empfangen

Gateway- und Individualadresse in den Beispielen durch die eigene KNXnet/IP-Schnittstelle und einen freien TCP-Tunnelplatz ersetzen. Beide Parameter müssen für Live-Betrieb angegeben werden.

```sh
cargo run --locked -- monitor --project project.yaml \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.3 --duration 30

cargo run --locked -- serve project.yaml \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.3
```

Mit `monitor --json` erhält man ein JSON-Objekt je Ereignis. Ohne Dauer läuft der Monitor bis Strg+C. Der Dienst verwendet nur KNXnet/IP-Verbindungssteuerung, um vorhandene Telegramme zu empfangen. Acht Untertypen sind in dieser Ausbaustufe dekodierbar. Die übrigen Werte bleiben als Rohdaten verfügbar. Die Planer-Zuordnungen gelten für das lokale Projekt.

## Eine bestehende Anlage übernehmen

```sh
cargo run --locked -- import-home zuhause.yaml \
  --ha-knx knx.yaml --areas bereiche.json --ha-context knx-kontext.json --bus beobachtungen.ndjson
```

`--ha-knx` nimmt den KNX-Abschnitt oder eine eigenständige HA-KNX-Datei an. `--areas` erwartet ein bereinigtes Register mit Bereichen, Geräten und Entitäten. `--ha-context` nimmt den ausdrücklich ausgewählten Projektkontext der laufenden HA-KNX-Integration an. `--bus` übernimmt NDJSON aus dem passiven Monitor. Die drei Ergänzungen sind optional. Die importierte Herkunft bleibt im Projekt sichtbar. Der Import legt eine neue Datei an und kann vor dem Öffnen mit `validate` geprüft werden.

## Gerät lesen und Adressvergabe vorbereiten

```sh
cargo run --locked -- device-info 1.1.20 \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4

cargo run --locked -- program-address \
  --serial 00A1B2C3D4E5 --current 1.1.20 --to 1.1.21
```

`device-info` sendet eine gezielte aktive Leseanfrage und gibt Gerätedeskriptor, Medium und Maskenversion als JSON aus. `program-address` zeigt mit den Beispielwerten einen Plan an. Zum Anwenden benötigt der Befehl `--apply`, `--target-verified-free`, eine eigene Tunneladresse und die genaue Seriennummer des Geräts. Der aktuelle Schreibpfad gilt für unverschlüsselte Seriennummernvergabe auf einem direkt angeschlossenen TP-Segment. Er liest die Seriennummer vor und nach dem Schreibauftrag. Die Option für die freie Zieladresse setzt voraus, dass die Adresse im Anlagenbestand einschließlich reservierter Tunnelplätze frei ist und die Linie währenddessen vom ausführenden Werkzeug programmiert wird.

## Tests

```sh
cargo test --locked
```
