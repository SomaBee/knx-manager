# KNX-Projektverwaltung

Gesamtspezifikation · Entwurf 0.2 · 28. November 2026

Die Anwendung plant, dokumentiert, diagnostiziert und programmiert eine KNX-Anlage. Mehrere Personen bearbeiten dasselbe Projekt, sehen geplante und bereits installierte Änderungen und können den Projektstand mit den Geräten abgleichen. Home Assistant ist als Teilnehmer eingebunden. Ein editierbarer Hausplan zeigt, wo Geräte eingebaut sind und welche Verbraucher, Funktionen oder Räume sie steuern.

## Produktumfang und Referenzstand

Die Referenz für die fachliche Abdeckung ist **ETS6 Professional 6.4.1, Build 8718**, einschließlich der in 6.4 eingeführten Funktionen. Das Ziel ist ein eigenständiges Werkzeug für den gesamten Anlagenlebenszyklus. Die Oberfläche organisiert die Arbeit über Räume, Funktionen und Geräte. Adressverwaltung und technische Details bleiben im Alltag im Hintergrund und sind über die Expertenansicht erreichbar. Projektdateien, Versionen, Sicherungen und Zusammenarbeit verwenden das native Modell. [ETS6 6.4.1](https://support.knx.org/hc/en-us/articles/34417568010002-ETS-v6-4-1) · [ETS6 6.4.0](https://support.knx.org/hc/en-us/articles/31061986226450-ETS-v6-4-0)

Der Umfang enthält die Kernabläufe von ETS Professional und die fachlichen Aufgaben der allgemein einsetzbaren KNX-Apps. Gerätespezifische DCA- und Plug-in-Abläufe werden pro Hersteller, Produkt, Applikationsversion und Operation geführt. Sie laufen über eigene Profiladapter auf dokumentierten Hersteller- oder KNX-Schnittstellen. Ungeklärte Schnittstellen blockieren die Freigabe der jeweiligen Gerätefunktion und bleiben als offene Position sichtbar. [ETS-Apps](https://support.knx.org/hc/en-us/articles/360018452500-ETS-Apps-overview) · [KNX-App-Prinzipien](https://support.knx.org/hc/en-us/articles/360000047899-App-principles) · [Plug-in-Arten](https://support.knx.org/hc/en-us/articles/360022152099-Plug-ins)

### Funktionskatalog und Abnahmekriterien

| ID | Funktionsbereich | Produktanforderung und Abnahme |
| --- | --- | --- |
| P01 | Projektverwaltung | Projekte erstellen, kopieren, als Vorlage sichern, suchen, sortieren und filtern. Metadaten, Kommentare, Anhänge, Umbenennen und Wiederherstellen unterstützen. Eine vollständige native Sicherung in einem zweiten lokalen Profil öffnen. [Dashboard](https://support.knx.org/hc/en-us/articles/360018502399-Dashboard-overview) · [Anhänge](https://support.knx.org/hc/en-us/articles/360018506379-Attachments) |
| P02 | Arbeitsbereich | Mehrere Projekte, Raum-, Topologie-, Geräte- und Gruppenansichten, gespeicherte Suchfilter und Spalten, Mehrfachauswahl, kontextbezogene Aktionen, Rückgängig und Wiederholen. Zwei gespeicherte Ansichten wieder öffnen und einen rückgängig gemachten Massenvorgang überprüfen. [Panels](https://support.knx.org/hc/en-us/articles/360021515559-Panels-overview) · [Arbeitsbereiche](https://support.knx.org/hc/en-us/articles/360007577579-Workspaces-Container) · [Menüfunktionen](https://support.knx.org/hc/en-us/articles/360022054139-Menu-bar-Detailed) |
| P03 | Versionen und Zusammenarbeit | Benannte Versionen, automatische Sicherung, festgehaltene Meilensteine, Anzeige technischer und redaktioneller Unterschiede, getrennte Benutzerrechte, gemeinsame native Projekte und Audit-Protokoll. Linie oder Raum als Teilprojekt mit gemeinsamer Basis abtrennen und kontrolliert zurückführen. [Archiv](https://support.knx.org/hc/en-us/articles/360019850580-Project-archive) · [Projektvergleich](https://support.knx.org/hc/en-us/articles/5281726647954-Project-comparison) · [Split & Merge](https://support.knx.org/hc/en-us/articles/360022116820-Split-Merge) |
| P04 | Gebäude und Hausplan | Gebäude, Geschosse, Wohnungen, Räume, Verteiler, Gewerke und verteilte Funktionen anlegen. Einbauort und Wirkung voneinander getrennt auf einem Plan und als Liste nachvollziehen. [Gebäudestruktur](https://support.knx.org/hc/en-us/articles/360021517659-Buildings-panel) |
| P05 | Topologie und Versorgung | Backbone, Bereiche, Linien, Segmente, Medien TP, IP, RF, PL und KNX IoT, Koppler, Segmentkoppler, Wiederholer, Versorgung, geschätzte Last und Adresskapazität planen. Adressen parken, vergeben oder verschieben und die Auswirkung auf abhängige Linien anzeigen. [Topologie](https://support.knx.org/hc/en-us/articles/360022048579-Topology-panel-Detailed) |
| P06 | Gruppenadressen und DPT | 16-Bit-Adressen in 2-, 3- und freier Darstellung verwalten. Benannte Bereiche, Reservierung, DPT, Beschreibung, Zentralfunktion, Bulk-Linking und Umnummerierung mit Vorschau. DPT- und Längenkonflikte erkennen. DPT-Schreib- und Lesefähigkeit pro Typ ausweisen. [Gruppenadressen](https://support.knx.org/hc/en-us/articles/360007690479-Group-Address-panel) · [Adressenstile](https://support.knx.org/hc/en-us/articles/360022260579-Group-Address-Style) |
| P07 | Funktionen, Kanäle und Objekte | Kanäle erkennen oder manuell definieren, Tasten und Kanäle per Name auf Funktionen ziehen, passende Adressen automatisch vergeben, mehrere Objekte gleichzeitig verknüpfen. Für jedes Objekt Sendebeziehung, Empfangsverknüpfungen, Flags C/R/W/T/U/I und Priorität führen. [Kanäle](https://support.knx.org/hc/en-us/articles/115001825564-Channels) · [Gruppenobjekte](https://support.knx.org/hc/en-us/articles/360008521939-Group-Object) |
| P08 | Filtertabellen | Gruppenobjekte, Koppler, Tunnel und Softwareteilnehmer zu tatsächlichen Weiterleitungspfaden auflösen. Für einen Vergleich zwischen geplantem, programmiertem und gelesenen Filterstand Umfang und Zielgeräte ausweisen. Erweiterte Gruppenbereiche und Kapazitäten gemäß Geräteeignung validieren. [Filtertabellen](https://support.knx.org/hc/en-us/articles/13389977944850-Filter-Tables-overview-and-Best-Practices-for-Effective-Visualization) |
| P09 | Produktkatalog | Herstellerdaten, Sprache, Geräteserien, Applikationsversionen und Produktdetails durchsuchen. Offline-Produktpakete und dokumentierte Online-Quellen versioniert übernehmen. Historische Produktdaten werden über einen getrennten Katalogweg erfasst. Ein Projekt verweist reproduzierbar auf die genaue Produktdatenversion. [Online-Katalog](https://support.knx.org/hc/en-us/articles/115001825104-Online-Catalog) · [Produktpakete](https://support.knx.org/hc/en-us/articles/360022205039-Import-Add-products) |
| P10 | Geräteparameter und Migration | Dynamische Kanäle und Module, bedingte Parameterseiten, Sichtbarkeit und Abhängigkeiten, schreibgeschützte Angaben, zulässige Werte und Herstellerdefaults auswerten. Vorlagen, selektiven Parameter- und Flagtransfer, Kopieren, Geräteaustausch sowie Applikationswechsel mit Konfliktbericht anbieten. [Geräteparameter](https://support.knx.org/hc/en-us/articles/360009555839-Devices-Parameters) · [Transfer](https://support.knx.org/hc/en-us/articles/360022122920-Transfer-parameters-flags) · [Geräteaustausch](https://support.knx.org/hc/en-us/articles/115001825984-Replace-Device) |
| P11 | Schnittstellen und Verbindung | Interfaces automatisch erkennen oder am Projekt, Segment oder Gerät wählen. USB, KNXnet/IP-Tunnel über TCP und UDP, Routing, Secure-Varianten und dokumentierte entfernte Verbindungswege messen. Zwischen aktivem Management und passivem Monitor unterscheiden. [Verbindungsmanager](https://support.knx.org/hc/en-us/articles/4402998824210-Connection-manager) |
| P12 | Physikalische Adresse | Programmiermodus gezielt erkennen, per Programmiertaste oder adressiert per Seriennummer zuweisen, bekannte Adresse bei unterstützten Geräten überschreiben und die Zuordnung anschließend verifizieren. Verhalten bei belegter Zieladresse, Mehrfachantwort und Geräteausfall prüfen. [Individualadressen](https://support.knx.org/hc/en-us/articles/360018775719-Individual-address) · [Downloadfunktionen](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions) |
| P13 | Applikation und Konfiguration laden | Vollständigen, partiellen und reinen Applikationsdownload für explizit unterstützte Profile ausführen. Geänderte Parameter, Adresstabellen, Assoziationen und Objekte profilabhängig laden, Änderungen zurücklesen und Abweichungen offenhalten. [Download im Detail](https://support.knx.org/hc/en-us/articles/4402354036754-Download-functions-Detailed) |
| P14 | Betriebsaufträge | Warteschlange, Reihenfolge, Fortschritt, Abbruch und Wiederaufnahme verwalten. Parallele Vorgänge auf trennbaren Linien koordinieren. Geräteneustart und Entladen als eigene Operationen einordnen. Den Fortsetzungsplan nach einem unterbrochenen Download am Gerät abgleichen. [Aufträge](https://support.knx.org/hc/en-us/articles/360007580379-Pending-Operations-Container) · [Parallele Online-Vorgänge](https://support.knx.org/hc/en-us/articles/4402815625746-Parallel-Online-Operations) |
| P15 | Firmware | Herstellerpakete und Zielidentität prüfen, gerätespezifischen Firmwarevorgang mit Status und Wiederanlauf ausführen und die Version zurücklesen. Firmwarestand, Applikationsstand und Konfiguration in der Historie einzeln führen. [Firmware-Updates](https://support.knx.org/hc/en-us/articles/33563655068818-Native-Firmware-Updates) |
| P16 | KNX Secure | KNX IP Secure, Data Secure, Tunnel-, Backbone-, Tool- und Gruppenschlüssel, Gerätezertifikate mit QR oder Eingabe, geschützten Schlüsselbund, Secure-Übergang und Security Proxy abbilden. Schlüsselwechsel, Wiederanlauf, Kapazitätsgrenzen und saubere Wiederherstellung mit Prüfanlage nachweisen. [KNX-Sicherheit](https://support.knx.org/hc/en-us/articles/360018505379-Security) · [KNX Secure](https://support.knx.org/hc/en-us/articles/360012630199-KNX-Security-overview) |
| P17 | Geräte lesen und rekonstruieren | Deskriptor, Gerätekennung, Seriennummer, Applikations- und Firmwarestand, Ladestatus, lesbare Eigenschaften, Parameter und Tabellen nach Geräteeignung erfassen. Herkunft und Abdeckung pro Feld sichtbar machen. Rohdaten mit der passenden Produktversion interpretieren und den Unterschied zu einer geplanten Konfiguration anzeigen. [Geräteinfo](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info) · [Gerätevergleich](https://support.knx.org/hc/en-us/articles/360022136799-Device-Compare) |
| P18 | Diagnose | Offline-Projektcheck, gezielter Gerätecheck, Programmiermodus, LED, Linienscan, Kommunikationsfehler, Gruppenwert lesen oder senden, Antwortbewertung, Routingpfad und Online-Installationscheck. Testfälle für DPT-Fehler, Timeout, Filterfehler und abweichenden Gerätestand. [Offline-Check](https://support.knx.org/hc/en-us/articles/360019116959-Project-check-Offline) · [Gerätediagnose](https://support.knx.org/hc/en-us/articles/360019120699-Devices-Diagnostics-Detailed) · [Gruppendiagnose](https://support.knx.org/hc/en-us/articles/360019069020-Groups-Diagnostics-detailed) |
| P19 | Monitore und Aufzeichnung | Gruppen-, Bus- und eigene Aktivitätsansicht als klar beschriebene Erfassungsmodi. Filter, Zeitstempel, Rohdaten, DPT-Wert, Quelle, Ziel, Transport- und Anwendungsebene, Wiederholungen, Fehler, Buslast, Langzeitaufzeichnung, gesicherter Export und Offline-Wiedergabe. Passive Ansichten dürfen keine Leseanfrage auslösen. [Monitore](https://support.knx.org/hc/en-us/articles/360018712880-Bus-Monitor-Group-Monitor-and-ETS-Bus-Activity-Monitor) |
| P20 | Berichte und Übergabe | Raum- und Funktionsberichte, Gruppenlisten, Geräte- und Parameterlisten, Topologie, Filtertabellen, Stückliste, Beschriftungen, Programmierstatus, Revisions- und Installationsbelege. Berichte als druckbare Datei und ausgewählte Exporte als CSV/XML/OPC, Turtle oder JSON-LD. Schlüsselübergabe als gesonderter Export. [Berichte](https://support.knx.org/hc/en-us/articles/360021494500-Reports-panel) · [OPC](https://support.knx.org/hc/en-us/articles/115001823310-OPC-Export) · [Semantischer Export](https://support.knx.org/hc/en-us/articles/13991390217362-Semantic-export) |
| P21 | Apps und Herstellerabläufe | Allgemeine Funktionen für Beschriftungen, Vorlagen, erweitertes Kopieren, Geräteaustausch, Projekthistorie, Gerätespeicher und alternative Schnittstellen nativ anbieten. Herstelleradapter für projektrelevante Abläufe wie DALI-Zuordnung, Display-Konfiguration und Geräte-Updates anhand eines konkreten Produkts freigeben. [ETS-Apps](https://support.knx.org/hc/en-us/articles/360018452500-ETS-Apps-overview) · [MyKNX-App-Katalog](https://my.knx.org/en/shop/ets-apps) |
| P22 | KNX IoT und Testanlagen | KNX IoT Point API und Produktprofile für IP-basierte Geräte in der Topologie führen. Ein dokumentiertes IoT-Gerät discovery-, diagnose- und konfigurationsseitig testen. Protokollsimulatoren und vorhandene virtuelle KNX-Anlagen als reproduzierbare Entwicklungsziele verwenden. [KNX-Entwicklung und IoT](https://support.knx.org/hc/en-us/articles/4402060394770-KNX-Development-including-IoT-the-full-picture) |
| P23 | Home Assistant und Bestandsimport | KNX-Bestand aus lokaler HA-Konfiguration, Registerdaten und separaten Busbeobachtungen übernehmen. Quelle, Rolle, DPT-Gewissheit und Bereich pro Zuordnung dokumentieren. In beiden Richtungen reale HA-Bindungen testen und technische Mehrdeutigkeiten offenhalten. [HA-KNX](https://www.home-assistant.io/integrations/knx/) |
| P24 | Plattformen, Sicherheit und Betrieb | Lokalen Dienst und native Projekte unter macOS, Windows, Linux und auf ARM64 betreiben. Browserbedienung, getrennte Schreibrechte, verschlüsselte Geheimnisse, Updates, Fehlerbericht, Support-Bundle mit bereinigten Daten und reproduzierbaren Systemtests nachweisen. |

### Nachweis der Vollständigkeit

Für jede Katalogposition führt die Release-Matrix Ziel, Plattform, unterstütztes Medium, Sicherheitsmodus, Produkt- und Applikationsversion, Abnahmetest und Ergebnis. Die Projektansicht kennt die Zustände **geplant**, **im Simulator geprüft**, **auf realem Gerät geprüft** und **freigegeben**. Hardwareoperationen erhalten eine Freigabe pro unterstützter Kombination. Die Gesamtabnahme verlangt einen durchgängigen Test von Anlage, Planung, Lesen und Laden bis Diagnose, Sicherung und Übergabe. Dazu gehören getrennte Geräteklassen, ein Mehrlinienaufbau, eine Secure-Anlage, ein unterbrochener Download und parallele Bearbeitung.

Die Produktversion darf die gesamte funktionale Abdeckung erst angeben, wenn alle Kernabläufe in der Matrix belegt sind. Geräte- und Herstellerabdeckung ist zusätzlich anhand der tatsächlich geprüften Kombinationen auszuweisen. Die Baseline bleibt versioniert, damit neue Funktionen und Protokollrevisionen als überprüfbare Änderungen ergänzt werden können.

Die [README](README.md#was-heute-funktioniert) beschreibt den verfügbaren Stand und die Art der Prüfung. Eine Änderung des Funktionsumfangs aktualisiert die README und den zugehörigen Katalogeintrag bei Bedarf gemeinsam. Der Projektplan und die Abnahmen bleiben in dieser Spezifikation.

## Eigenes Projektformat und Einstieg

Ein Projekt beginnt mit einem leeren, nativen Projektordner. Geräte und Verknüpfungen kommen durch Businventur, gezieltes Auslesen, manuelle Planung und die optionale Übernahme von Home-Assistant-Zuordnungen hinzu. Das Produkt unterstützt ausschließlich sein eigenes Format für Projektdateien, Projektsicherungen und Versionshistorie. Hersteller-Produktdaten dienen als unabhängige Quelle für Geräteprofile, etwa über passende `.knxprod`-Produktpakete vom Hersteller. [KNX-Produktdaten](https://support.knx.org/hc/en-us/articles/360022205039-Import-Add-products) · [KNX-Applikationsprogramme](https://support.knx.org/hc/en-us/articles/4557435461650-Create-an-application-program)

Die Anwendung arbeitet lokal im Hausnetz. Das Projekt lässt sich bei getrennter Busverbindung öffnen, bearbeiten, prüfen und sichern. Die Oberfläche und CLI verwenden dasselbe Projektmodell und dieselbe Validierung.

## Projektmodell

| Element | Gespeicherte Informationen |
| --- | --- |
| Gebäude | Gebäude, Geschosse, Räume und definierte Bereiche |
| Topologie | Bereiche, Linien, Segmente, Koppler, IP-Schnittstellen und Tunnelzuordnungen |
| Geräte | Stabile Projekt-ID, physikalische Adresse, Produktprofil, erwartete Applikationsversion, Name und Einbauort |
| Geräteprofil | Passende Produkt- und Applikationsversion, Parameter mit Typ und Bereich, Kommunikationsobjekte, Abhängigkeiten und unterstützte Verwaltungsdienste |
| Gruppenadressen | Numerische Adresse, Name, Beschreibung, vollständiger DPT, Sicherheitsmodus und Verknüpfungen zu Kommunikationsobjekten oder Softwareteilnehmern |
| Planer | Benannte Schalter mit einzelnen Tasten, benannte Aktorfunktionen und Verknüpfungen mit den intern reservierten Gruppenadressen |
| Funktionen und Verbraucher | Funktion wie Licht, Beschattung oder Heizung, betroffener Raum, zugehörige Gerätekanäle und Gruppenadressen |
| Home Assistant | Instanz, Entität, Attribut oder Aktion, Gruppenadresse, Richtung, Datentyp und optionales Umrechnungsprofil |
| Hauspläne | Geschoss, Hintergrund, Raumflächen, Positionen von Geräten und Verbrauchern sowie optionale Planmarkierungen |

Referenzen verwenden stabile IDs. Ein Gerät kann dadurch umbenannt und einem anderen Einbauort zugeordnet werden, ohne dass sich seine Verknüpfungen ändern. Ein Link enthält das konkrete Kommunikationsobjekt und seine Rolle, etwa Senden, Empfangen oder Antworten, sofern diese aus dem Geräteprofil und der Konfiguration hervorgeht. Ausgelesene Felder erhalten Herkunft, Zeitpunkt und Abdeckung. Unbekannte und mehrdeutige Werte bleiben im Modell als solche erhalten.

Die bearbeitbare Projektkonfiguration besteht aus versionierten YAML-Dateien mit dokumentiertem Schema. Die Serialisierung ist deterministisch und erzeugt kleine Git-Diffs. Es gibt eine Prüfung für doppelte Adressen, ungültige Referenzen, Geräte- und Kanalabhängigkeiten sowie unvereinbare DPTs. Ein Schemawechsel hat einen expliziten, reproduzierbaren Migrationsschritt. Schlüssel, Telegrammaufzeichnungen und Busbelege haben eigene Ablagen. Importierte Planbilder werden relativ zum Projektordner referenziert und gehören zur vollständigen Projektsicherung.

### Beispiel für eine Gruppenadresse und ihre Zuordnung

Der Ausschnitt zeigt eine mögliche YAML-Struktur. Die Adressen und Entitäten dienen als Beispiel.

```yaml
schema_version: 1
name: Beispielanlage
group_addresses:
  - id: wohnzimmer-deckenlicht-befehl
    address: "8/1/10"
    name: Deckenlicht schalten
    dpt: "1.001"
  - id: wohnzimmer-deckenlicht-status
    address: "8/1/11"
    name: Deckenlicht Status
    dpt: "1.001"
home_assistant_bindings:
  - entity_id: light.wohnzimmer_decke
    command:
      group_address_id: wohnzimmer-deckenlicht-befehl
      actions:
        "0": light.turn_off
        "1": light.turn_on
    state:
      group_address_id: wohnzimmer-deckenlicht-status
      respond_to_read: true
```

## Hausplan und Funktionsansicht

Für jedes Geschoss lässt sich ein einfacher Plan mit Raumflächen zeichnen oder ein eigener Grundriss als Hintergrund hinterlegen. Im Plan werden Geräte, Verbraucher und Funktionsbereiche gesucht, platziert und verschoben. Raumgrenzen und Positionen bleiben beim Zoomen an der gleichen Stelle im Grundriss. Ebenen und Filter für Licht, Beschattung, Heizung und weitere Gewerke halten den Plan lesbar. Geräte und Zuordnungen bleiben über eine Liste auch per Tastatur erreichbar.

Der **Einbauort** und der **Wirkungsort** werden getrennt erfasst. Ein Aktor im Verteiler kann mit mehreren Kanälen Leuchten in verschiedenen Räumen steuern. Ein Taster kann mehrere Funktionen auslösen. Eine Leuchte kann sowohl einen KNX-Kanal als auch eine Home-Assistant-Entität als Bezug haben. Die Auswahl im Plan hebt die betreffenden Verknüpfungen aus dem Projektmodell hervor.

- Wer den Aktor oder Taster auswählt, sieht die betroffenen Verbraucher oder Funktionen und die verbindenden Gruppenadressen.
- Wer einen Verbraucher auswählt, sieht die zugeordneten Geräte, Kanäle und Softwareteilnehmer.
- Wer einen Raum auswählt, sieht die Geräte vor Ort und die von außerhalb angesteuerten Funktionen.

Die Funktionsansicht unterscheidet dokumentierte Verknüpfungen, Beobachtungen vom Bus und ungeklärte Zuordnungen. Optional angezeigte Live-Zustände tragen Quelle und Aktualität. Die Planbearbeitung ändert die Projektdokumentation. Konfigurationsänderungen an einem Gerät durchlaufen den Programmierablauf.

## Gruppenadressen und Home Assistant

In der Standardansicht arbeitet man mit benannten Schaltern, Tasten und Aktorfunktionen. Funktionen lassen sich auf einzelne Tasten ziehen oder über eine aufeinanderfolgende Auswahl verbinden. Ein Mehrfachtaster hat für jede Taste eine eigene Zuordnung. Mehrere Schaltziele an derselben Taste verwenden eine gemeinsame Gruppenadresse. Szenen oder Logik sind später eigene Funktionen, wenn ein Tastendruck unterschiedliche Befehle auslösen soll.

Der Dienst reserviert die erste passende freie Adresse aus dem vorgesehenen Bereich. Bereits vergebene und in der laufenden Sitzung beobachtete Adressen bleiben belegt. Treffen zwei getrennte Verknüpfungen aufeinander, meldet der Planer den Konflikt. Unbekannte oder unvollständig inventarisierte Geräte können weitere Adressen verwenden. Die Expertenansicht zeigt Gruppenadressen, Datentypen und den Telegrammmonitor und bietet Suche, Adressbereiche und mehrfache Bearbeitung.

Eine neue Gruppenadresse kann im Projekt reserviert oder direkt einem Softwareteilnehmer wie Home Assistant zugewiesen werden. Die Adresse ist sofort in der Planung sichtbar. Spätere Verknüpfungen und gegebenenfalls erforderliche Koppleränderungen fließen in den Programmierplan ein. Mehrere Adressen pro Entität oder Kommunikationsobjekt sind möglich und werden mit ihrer jeweiligen Rolle gespeichert.

Home Assistant wird als Softwareteilnehmer mit seinen Adressen in der Topologie geführt. Die Oberfläche verbindet eine Gruppenadresse wahlweise mit einer HA-Aktion, einem Zustand oder einem Attribut. Für eine HA-Leuchte kann beispielsweise eine Gruppenadresse Schaltbefehle entgegennehmen, eine zweite den Schaltzustand publizieren und eine dritte den Dimmwert liefern. Ein Zustandsanbieter kann für seine Adresse ausdrücklich als Antwortgeber auf `GroupValueRead` gewählt werden. Der Editor prüft DPT, Umrechnung, Antwortgeber und mögliche Rückkopplungen. Bei einem nicht verfügbaren HA-Wert hält die Zuordnung die Ausgabe an und zeigt den Zustand als unbekannt an. [Home Assistant KNX-Integration](https://www.home-assistant.io/integrations/knx/)

Die erste Ausbaustufe liest vorhandene HA-KNX-Zuordnungen und erzeugt prüfbare Konfigurationsausschnitte für die unterstützte HA-Version. HA-Zustandsmeldungen verwenden die dokumentierte `expose`-Konfiguration. Für Befehle erzeugt die Anwendung bei Bedarf Automationen mit `knx.telegram` und auf eingehende Befehlstelegramme begrenzten Auslösern. Änderungen erscheinen vor dem Einspielen als Diff. Bei übergreifenden Linien prüft die Planung die Filtertabellen der betroffenen Koppler und berücksichtigt den HA-Tunnel, soweit die Anlage das unterstützt. [KNX-Filtertabellen](https://support.knx.org/hc/en-us/articles/115003363245-Filter-tables)

## KNX-Protokoll und Datentypen

Band 3 der KNX System Specifications gibt den Aufbau vor. Für unsere Anwendung sind insbesondere KNXnet/IP, standardisierte Schnittstellen, Kommunikation, Management und Interworking relevant. Die öffentliche Spezifikationssammlung ist bei MyKNX als 3.0.0 geführt. Der DPT-Katalog hat eine eigene Dokumentrevision. [KNX-Spezifikationen](https://support.knx.org/hc/en-us/articles/360000040999-KNX-Specifications) · [MyKNX-Versionen](https://my.knx.org/en/shop/knx-specifications) · [DPT-Kapitel 03/07/02](https://support.knx.org/hc/en-us/articles/15392604906514-Interworking-Datapoint-types)

| Ebene | Verantwortung im Rust-Kern |
| --- | --- |
| KNXnet/IP | Gateway erkennen, TCP-Tunnel mit eigener Individualadresse öffnen, Verbindungszustand und Wiederverbindung handhaben. UDP-Tunneling und Routing sind eigene Transportvarianten. |
| cEMI | Nachrichtentyp, Quelladresse, Zielart, Zieladresse, Priorität, Hop Count und Rohbytes bewahren. Eine Datenindikation, eine Link-Bestätigung und ein Busmonitor-Rahmen sind unterschiedliche Ereignisse. |
| KNX-Transport und Anwendungsdienste | TPCI beschreibt die Transportbeziehung. APCI benennt den Dienst, etwa `GroupValueRead`, `GroupValueResponse`, `GroupValueWrite`, Gerätebeschreibung oder Eigenschaftsabfrage. |
| DPT und Gerätemodell | Der DPT bestimmt die Kodierung und Bedeutung eines Gruppenwerts. Geräteverwaltung nutzt die Formate der jeweiligen Managementdienste und Produktprofile. |

Der Monitor zeigt diese Ebenen gemeinsam pro Ereignis und kann nach Adressen, Dienst und DPT filtern. [KNXnet/IP ISO 22510](https://www.iso.org/standard/73364.html) · [KNX-Monitorfelder](https://support.knx.org/hc/en-us/articles/360018712880-Bus-Monitor-Group-Monitor-and-ETS-Bus-Activity-Monitor) · [KNX-Geräteinformationen](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info)

Ein normales Gruppenwerttelegramm liefert Rohdaten und Dienst. Der vollständige DPT kommt aus einer bestätigten Projektzuordnung oder einem passenden Geräteprofil. Ein Byte kann je nach Untertyp verschieden gelesen werden. Bei `5.001` steht der Bereich 0 bis 255 für 0 bis 100 Prozent. Bei `5.010` ist er ein Zählwert. Temperatur `9.001` verwendet das KNX-eigene 16-Bit-Gleitkommaformat. RGBW `251.600` enthält mehrere Felder und Gültigkeitsbits. DPT-IDs werden als Haupt- und Untertyp modelliert und im YAML als String gespeichert. [Telegrammdekodierung](https://support.knx.org/hc/en-us/articles/360018986080-Decoding-telegrams) · [DPT-Spezifikation](https://support.knx.org/hc/en-us/article_attachments/15392631105682) · [RGBW-Gerätevarianten](https://support.knx.org/hc/en-us/articles/4644185522834-DPT-Colour-RGBW-251-600)

Der DPT-Katalog hat eine festgehaltene Quelle und Revision. Er weist pro Typ aus, ob er gelistet, dekodierbar, schreibbar und mit Testvektoren geprüft ist. Kodierung und Dekodierung prüfen Bitbreite, Wertebereiche, reservierte Werte und zusammengesetzte Felder. Unbekannte Typen, ungültige Werte und fehlerhafte Frames bleiben im Monitor mit ihren Rohdaten und einem erklärenden Status sichtbar. Herstellerbesonderheiten werden einem Geräteprofil zugeordnet. KNX IP Secure auf der IP-Verbindung und KNX Data Secure zwischen Teilnehmern erhalten eigene Unterstützung. [KNX Security](https://support.knx.org/hc/en-us/articles/360012630199-KNX-Security-overview)

## Businventur und Rekonstruktion

Die Inventur zeigt passiv beobachtete physikalische Adressen und Gruppenadressen. Gezielte Managementabfragen ergänzen je nach Gerät Hersteller, Seriennummer, Gerätekennung, geladene Applikation und Ladestatus. Unterstützte Geräte liefern Adress-, Assoziations- und Kommunikationsobjekttabellen. Ein Gerät ohne beobachtete Aktivität bleibt im geplanten Bestand sichtbar. Jede Inventur dokumentiert ihren tatsächlichen Umfang. [KNX Device Info](https://support.knx.org/hc/en-us/articles/360018777979-Device-Info)

Zur Rekonstruktion dekodiert der Dienst lesbare Parameter anhand der passenden Produkt- und Applikationsversion. Der Nutzer sieht pro Feld, ob ein Wert bestätigt, mehrdeutig, unlesbar oder manuell dokumentiert ist. Noch nicht interpretierbare Rücklesedaten können als Beleg erhalten bleiben. Projektnamen, Raumzuordnungen, Planpositionen und HA-Bindungen werden im eigenen Projekt gepflegt. Ein Snapshot repräsentiert den zum Lesezeitpunkt beobachtbaren Zustand. Überschriebene frühere Werte können aus der eigenen Projekt- oder Installationshistorie stammen. [KNX Device Compare](https://support.knx.org/hc/en-us/articles/360022136799-Device-Compare) · [Rekonstruktion aus Gerätespeicher](https://it-gmbh.de/knx-tools/ets-apps/rekonstruktion/)

## Zusammenarbeit und Versionsverwaltung

Zwei Personen können parallel am gleichen Projekt arbeiten. Änderungen beziehen sich auf eine konkrete Projektrevision. Wenn diese inzwischen weitergelaufen ist, bietet der Dienst einen Drei-Wege-Vergleich aus gemeinsamer Revision und beiden Bearbeitungen an. Unabhängige Änderungen können nach erfolgreicher Validierung zusammengeführt werden. Treffen Änderungen denselben Wert oder dieselbe abhängige Funktion, zeigt die Oberfläche den Konflikt an. Browser und CLI erhalten dieselbe Antwort auf eine veraltete Revision.

Separat vergleicht der Dienst die zuletzt bestätigte Installation, den frisch ausgelesenen Stand und die geplante Änderung. Hat sich eine Gruppenverknüpfung auf dem Gerät geändert und plant die zweite Person eine neue Nachlaufzeit, zeigt die Vorschau beide Änderungen. Beide können übernommen werden, wenn das Geräteprofil ihre gemeinsame Gültigkeit bestätigt. Die Projektrevision bezeichnet den bearbeiteten Stand. Die Rückleseprüfung belegt den beobachteten Buszustand.

## Geräteprogrammierung

Das Produktziel umfasst physikalische Adressen, Geräteapplikationen, Parameter, Kommunikationsobjektverknüpfungen und Koppler-Filtertabellen. Die Fähigkeit wird pro Produkt, Applikationsversion und Operation ausgewiesen. Geräteabhängige Ladeabläufe und die Auswirkungen geänderter Parameter auf dynamische Kommunikationsobjekte sind Teil des Profils. Für die Erstinbetriebnahme führt die Oberfläche durch Geräteidentifikation, Adressvergabe, Auswahl der Geräteapplikation und Prüfung am Zielgerät. [KNX-Downloadfunktionen](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions)

1. Die Anwendung erstellt aus einer konkreten Projektrevision eine Vorschau der Geräte, Bereiche und Koppler, die der Vorgang tatsächlich beschreiben würde.
2. Direkt vor dem Schreiben liest sie die betroffenen Bereiche, soweit unterstützt, erneut aus. Widersprüche und unbekannte Inhalte innerhalb des Schreibbereichs verhindern die automatische Ausführung für diesen Bereich.
3. Nach der Freigabe führt der Dienst die vorgesehenen Geräteschritte aus. Ein einzelner Dienst koordiniert parallele Programmiervorgänge seiner Clients.
4. Der Dienst prüft die geschriebenen Inhalte durch gerätespezifisches Rücklesen. Eine Transport- oder Link-Bestätigung ist nur ein Übertragungsbeleg. Bei Unterbrechung protokolliert er bestätigte, fehlgeschlagene und ungeprüfte Schritte einzeln. Erneutes Ausführen beginnt mit einem frischen Abgleich des Restplans.
5. Jeder Vorgang erhält einen Beleg mit Projektversion, Geräteidentität, Zeit, betroffenen Bereichen und Verifikationsstatus. Eine Rückkehr zu einem früheren Stand ist ein eigener geprüfter Programmierplan.

Fremde Werkzeuge können direkt auf den Bus schreiben. Der Abgleich erkennt Abweichungen in lesbaren Bereichen. Eine gemeinsame Programmiersperre setzt voraus, dass die beteiligten Werkzeuge über unseren Dienst programmieren.

## Laufzeit, Oberfläche und Betrieb

Rust bildet Protokoll, Projektmodell, Validierung, CLI und lokalen Dienst ab. Tokio und Axum stellen asynchrone Netzwerkzugriffe, eine HTTP-API und WebSocket-Ereignisse bereit. Die gebündelte Svelte- und TypeScript-Oberfläche wird vom Dienst ausgeliefert. Für Desktop und Mobilgeräte gibt es dieselbe Browseroberfläche. Der Dienst hält den KNX-Tunnel und verteilt Ereignisse an alle geöffneten Oberflächen. [Rust-Plattformen](https://doc.rust-lang.org/stable/rustc/platform-support.html) · [Axum WebSocket](https://docs.rs/axum/latest/axum/extract/ws/index.html)

Zielplattformen für den Dienst sind macOS, Windows und Linux auf x86-64 und ARM64. Hinzu kommen Linux-Container auf beiden Architekturen und eine optionale HAOS-App mit Ingress. Release-Hinweise weisen aus, welche Kombinationen tatsächlich gebaut und getestet wurden. Die Browseroberfläche wird für Safari, Firefox und Chromium auf Desktop sowie Safari auf iOS und Chrome auf Android geprüft. [Home Assistant Ingress](https://contributors.home-assistant.io/apps/guides/ingress/)

Der Dienst filtert und bündelt Telegramme, begrenzt den Live-Puffer und meldet Lücken bei Überlast oder Verbindungsverlust. Die Oberfläche rendert in langen Listen nur sichtbare Zeilen. Längere Busabfragen laufen als abbrechbare Aufträge mit Fortschritt. Gemessen werden Startzeit, Speicherbedarf im Dauerbetrieb, Suchlatenz und Zeit vom Eingang eines Telegramms bis zur Anzeige. Das reproduzierbare Testprofil umfasst einen ARM64-Rechner, einen größeren Projektbestand und die Wiedergabe aufgezeichneter Telegramme.

Lokaler Einzelbetrieb nutzt Loopback. Bei Zugriff über das Hausnetz prüft der Dienst Identität und Berechtigungen für Lesen, Bearbeiten und Programmieren. Geräte- und HA-Schlüssel liegen außerhalb der Projektdateien. Ein Projektbackup erfasst Modell, Pläne und die gewählten Nachweise. Die Wiederherstellung des Projektordners ist unabhängig vom Programmieren der Anlage möglich.

## Umsetzung und Abnahme

| Ausbaustufe | Abnahme |
| --- | --- |
| 1 · Natives Projekt und Busmonitor | Leeres Projekt anlegen, YAML ändern, denselben Inhalt im Browser und in der CLI prüfen. Schalter und Aktor visuell verbinden, die automatisch vergebene Adresse im YAML prüfen und bei einem weiteren Schalter wiederverwenden. Den separaten TCP-Tunnel öffnen, nach Verbindungsverlust wieder verbinden und Telegramme mit Dienst, Adressen, Rohdaten und DPT-Wert anzeigen. Unbekannte und fehlerhafte Telegramme per Aufzeichnung reproduzieren. |
| 2 · Hausplan und HAOS | Zwei Geschosse anlegen, einen Grundriss hinterlegen, Geräte und Verbraucher platzieren und die Verbindung vom zentralen Aktor zu mehreren Räumen in beide Richtungen verfolgen. Plan, Bild und Verknüpfungen aus der Projektsicherung wiederherstellen. Einen separaten Befehl und Zustand für eine HA-Leuchte exportieren. Eine Entität mit mehreren Zieladressen übernehmen und die erzeugte Konfiguration mit der unterstützten HA-Version prüfen. |
| 3 · Geräte auslesen und Projektstände abgleichen | Bei einem realen Gerät Applikationsversion, Kommunikationsobjektverknüpfungen und mindestens einen unterstützten Parameter erfassen. Unterschiede zu einem nativen Projekt anzeigen. Zwei parallele Projektänderungen mit gemeinsamer Basis zusammenführen und einen überlappenden Konflikt reproduzieren. |
| 4 · Programmierung | An einer ausgewiesenen Geräte- und Applikationsversion eine Änderung planen, schreiben und zurücklesen. Einen zwischenzeitlich veränderten Bereich sowie einen Abbruch mit Teilerfolg nachstellen. Abhängige Koppler und Tabellen im Plan ausweisen. |
| 5 · Plattformen und weitere Geräte | Installation und Offline-Projektbearbeitung je veröffentlichter Plattform prüfen. Die mobile Oberfläche und HAOS-Ingress mit WebSocket testen. Geräteprofile, weitere DPTs, Transportvarianten und Secure-Funktionen anhand eigener Testvektoren und Geräte ergänzen. |

Für den Live-Test reserviert der Dienst eine eigene Tunneladresse. Historischer Projektkontext aus HA, seine aktuelle YAML-Konfiguration und Zeitfenster tatsächlich beobachteter Telegramme haben getrennte Herkunftsangaben. Der Import darf eine vorhandene native Projektdatei nur über einen separaten Abgleich ändern.

Der aktuelle Geräteverwaltungs-Ausbau liefert einen aktiven Gerätedeskriptor-Leser und eine explizite Adressprogrammierung per Seriennummer. Der Adressbefehl stellt zunächst den Plan dar. Beim Anwenden prüft er die Identität und das Ziel, sendet einen gezielten Schreibauftrag und bestätigt die Adresse per erneutem Seriennummern-Lesen. Vollständige Applikations- und Parameterdownloads werden als weitere Schreibpfade pro Geräteprofil ergänzt. [Adressdownload](https://support.knx.org/hc/en-us/articles/360007474340-Download-functions) · [Linienscan und Deskriptor](https://support.knx.org/hc/en-us/articles/360018709580-Line-Scan-detailed)
