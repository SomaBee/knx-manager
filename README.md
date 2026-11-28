# KNX Manager

[![CI](https://github.com/SomaBee/knx-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/SomaBee/knx-manager/actions/workflows/ci.yml)

KNX Manager ist ein lokales Engineering-Werkzeug zum Planen, Dokumentieren, Diagnostizieren und Programmieren von KNX-Anlagen. In der normalen Browseransicht arbeitest du mit benannten Tasten, Geräten und Funktionen. Gruppenadressen verwaltet das Programm im Hintergrund. Für Protokollanalyse, Adressen und Datentypen gibt es eine Expertenansicht.

Das Produktziel ist die fachliche Abdeckung des gesamten KNX-Anlagenlebenszyklus, vom Hausplan bis zur Inbetriebnahme und Übergabe. Als Referenz dient der Funktionsumfang von ETS6 Professional. KNX Manager verwendet eigene, versionierbare YAML-Projekte und verbindet das Engineering mit Home Assistant. Die Bedienoberfläche wird vom lokalen Rust-Dienst ausgeliefert. [Gesamtspezifikation](SPEC.md)

## Was heute funktioniert

| Bereich | Aktueller Stand |
| --- | --- |
| Projekt und Planer | Native YAML-Projekte anlegen und validieren. Im Browser Mehrfachtaster mit einer oder mehreren Schaltfunktionen verbinden, Gruppenadressen automatisch reservieren und Änderungen atomar speichern. |
| Home-Assistant-Import | KNX-Konfiguration, Bereichsregister, hinterlegte Geräte und Gruppen sowie passive Busbeobachtungen in ein neues Projekt übernehmen. Eindeutige und widersprüchliche Angaben bleiben anhand ihrer Quelle nachvollziehbar. |
| Telegrammmonitor | Passiv über KNXnet/IP-TCP mithören. Quell- und Zieladressen, Dienst, Rohdaten und Werte für unterstützte DPTs im Browser oder als JSON ausgeben. Auf einer realen KNX-Anlage geprüft. |
| Aktive Geräteabfrage | Einen Gerätedeskriptor Typ 0 für eine bestimmte Individualadresse lesen. Maskenversion, Medium und Rohantwort ausgeben. Auf einem realen TP1-Gerät geprüft. |
| Physikalische Adresse | Einen Adresswechsel per Seriennummer als Vorschau planen und im expliziten Ausführungsmodus auf unverschlüsselten, direkt angeschlossenen TP-Segmenten anwenden. Schreibauftrag und anschließendes Rücklesen sind simuliert geprüft. |

Die Planung im Browser und der HA-Import arbeiten auf Projektdateien. Das KNX-Management hat gesonderte CLI-Befehle. Applikations- und Parameterdownloads, der vollständige Ausleseumfang und die übrigen Abnahmen stehen in der Spezifikation.

## Geplante Funktionen

- **Hausplan und Funktionen.** Räume und Geräte grafisch dokumentieren, Einbau- und Wirkungsorte verknüpfen und Home Assistant in beiden Richtungen anbinden.
- **Gerätekatalog und Auslesen.** Herstellerprofile, dynamische Parameter und Kommunikationsobjekte abbilden. Adress-, Assoziations- und Kommunikationsobjekttabellen auslesen und den Gerätestand mit dem Projekt vergleichen.
- **Inbetriebnahme.** Applikationen, Parameter und Gruppentabellen je geprüftem Geräteprofil laden. Koppler und Filtertabellen berücksichtigen, Teilerfolge dokumentieren und Änderungen zurücklesen.
- **Professioneller Betrieb.** Zusammenführen paralleler Änderungen, Projektarchive, Berichte, Sicherung und Wiederherstellung, KNX Secure, IoT und zusätzliche Schnittstellen.

Der vollständige Katalog enthält 24 Funktionsbereiche mit Abnahmekriterien für Kernabläufe, Geräteprofile und Herstelleradapter. [Funktionskatalog in der Spec](SPEC.md#funktionskatalog-und-abnahmekriterien)

## Lokal starten

Voraussetzungen sind Rust mit Cargo ab Version 1.89 und ein aktueller Browser. Der Planer funktioniert auch ohne KNX-Gateway.

```sh
cargo run --locked -- init project.yaml --name "Meine KNX-Anlage"
cargo run --locked -- validate project.yaml
cargo run --locked -- serve project.yaml
```

Nach einem Build können dieselben Befehle direkt mit `./target/debug/knx-manager` ausgeführt werden, etwa `./target/debug/knx-manager serve project.yaml`.

Die Projektansicht ist unter [localhost:8787](http://127.0.0.1:8787) erreichbar. Benenne einen Schalter und eine Aktorfunktion und zieh die Funktion auf die gewünschte Taste. Mit Tastatur oder Touchscreen wählst du beide nacheinander aus. Mehrere Schaltziele an derselben Taste verwenden eine gemeinsame Gruppenadresse.

Die Zuordnung wird im YAML gespeichert. Beim Speichern einer Änderung formatiert der Planer die YAML-Datei neu. Kommentare können dabei entfallen.

### Den eigenen Adressbereich einstellen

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

`--ha-knx` nimmt den KNX-Abschnitt oder eine eigenständige HA-KNX-Datei an. `--areas` erwartet ein bereinigtes JSON-Register mit den Listen `areas`, `devices` und `entities`. `--ha-context` nimmt einen aufbereiteten HA-KNX-Projektkontext mit den Listen `devices`, `groups` und `objects` sowie `topology` und `group_ranges` an. `--bus` übernimmt NDJSON aus dem passiven Monitor. Die drei Ergänzungen sind optional. Die importierte Herkunft bleibt im Projekt sichtbar. Der Import legt eine neue Datei an und kann vor dem Öffnen mit `validate` geprüft werden. [Importmodell und Beispiele](src/home_import.rs)

## Gerät lesen und Adressvergabe vorbereiten

```sh
cargo run --locked -- device-info 1.1.20 \
  --gateway 192.0.2.10:3671 --tunnel-address 1.1.4

cargo run --locked -- program-address \
  --serial 00A1B2C3D4E5 --current 1.1.20 --to 1.1.21
```

`device-info` sendet eine gezielte aktive Leseanfrage und gibt Gerätedeskriptor, Medium und Maskenversion als JSON aus. `program-address` zeigt mit den Beispielwerten einen Plan an. Zum Anwenden benötigt der Befehl `--apply`, `--target-verified-free`, eine eigene Tunneladresse und die genaue Seriennummer des Geräts. Der aktuelle Schreibpfad gilt für unverschlüsselte Seriennummernvergabe auf einem direkt angeschlossenen TP-Segment. Er liest die Seriennummer vor und nach dem Schreibauftrag. Die Option für die freie Zieladresse setzt voraus, dass die Adresse im Anlagenbestand einschließlich reservierter Tunnelplätze frei ist und die Linie währenddessen vom ausführenden Werkzeug programmiert wird.

## Entwicklung und Dokumentation

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Die CI prüft den Code unter Linux, macOS und Windows. Der Abschnitt **Was heute funktioniert** wird zusammen mit Änderungen am verfügbaren Funktionsumfang aktualisiert. Neue Anforderungen, Geräteabdeckung und Abnahmekriterien werden in der [Spezifikation](SPEC.md) weitergeführt. Dort ist festgelegt, wie wir Planung, Simulatorprüfung und Freigabe auf echten Geräten kennzeichnen.
