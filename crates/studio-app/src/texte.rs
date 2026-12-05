//! Textkatalog der Oberfläche in Deutsch und Englisch.
//!
//! Jeder sichtbare Text hat einen Schlüssel in [`T`]. Schlüssel, deutscher und englischer
//! Text stehen in **einer** Tabelle (Makro `katalog!`): Ein Schlüssel ohne englischen
//! Text kompiliert nicht, ein leerer Text fällt im Test `katalog_vollstaendig` auf.
//! Texte mit Werten tragen benannte Platzhalter (`{n}`), die [`T::f`] füllt; beide
//! Sprachen müssen dieselben Platzhalter haben (Test `platzhalter_gleich`).
//!
//! Meldungen aus Engine und Kern bleiben deutsch (sie stehen auch in `stapel.json`);
//! [`fremdtext`] übersetzt die häufigen beim Anzeigen ins Englische, Unbekanntes bleibt
//! im Original.
pub use fokus_texte::Sprache;
use std::fmt::Display;

macro_rules! katalog {
    ($($name:ident: $de:expr, $en:expr;)*) => {
        /// Schlüssel eines Oberflächentexts.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum T {
            $($name,)*
        }

        impl T {
            /// Alle Schlüssel (aus derselben Tabelle erzeugt, nie von Hand gepflegt).
            pub const ALLE: &'static [T] = &[$(T::$name),*];

            /// Deutscher Text.
            #[must_use]
            pub fn de(self) -> &'static str {
                match self {
                    $(T::$name => $de,)*
                }
            }

            /// Englischer Text.
            #[must_use]
            pub fn en(self) -> &'static str {
                match self {
                    $(T::$name => $en,)*
                }
            }
        }
    };
}

impl T {
    /// Text in der gewählten Sprache.
    #[must_use]
    pub fn in_(self, sprache: Sprache) -> &'static str {
        match sprache {
            Sprache::De => self.de(),
            Sprache::En => self.en(),
        }
    }

    /// Text mit gefüllten Platzhaltern: `T::Geoeffnet.f(s, &[("name", &x), ("n", &5)])`.
    #[must_use]
    pub fn f(self, sprache: Sprache, werte: &[(&str, &dyn Display)]) -> String {
        fuellen(self.in_(sprache), |name| {
            werte
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, w)| w.to_string())
        })
    }
}

/// Füllt die Platzhalter `{name}` einer Vorlage in einem Durchgang: Eingesetzte Werte
/// werden nicht noch einmal durchsucht. Ein Ordnername wie `serie{n}` bleibt so, wie er
/// ist (Ordnernamen bleiben unübersetzt). Unbekannte Platzhalter bleiben
/// stehen.
#[must_use]
pub fn fuellen(vorlage: &str, wert: impl Fn(&str) -> Option<String>) -> String {
    let mut aus = String::with_capacity(vorlage.len());
    let mut rest = vorlage;
    while let Some(auf) = rest.find('{') {
        aus.push_str(&rest[..auf]);
        let nach = &rest[auf + 1..];
        if let Some((zu, w)) = nach.find('}').and_then(|zu| Some((zu, wert(&nach[..zu])?))) {
            aus.push_str(&w);
            rest = &nach[zu + 1..];
        } else {
            aus.push('{');
            rest = nach;
        }
    }
    aus.push_str(rest);
    aus
}

katalog! {
    // ---------------- Menü ----------------
    MenueDatei: "Datei", "File";
    MenueBearbeiten: "Bearbeiten", "Edit";
    MenueAnsicht: "Ansicht", "View";
    MenueStapel: "Stapel", "Stack";
    MenueHilfe: "Hilfe", "Help";
    MenueSprache: "Sprache", "Language";
    OeffnenPunkte: "Öffnen …", "Open …";
    ZuletztGeoeffnet: "Zuletzt geöffnet", "Open recent";
    NochNichts: "Noch nichts", "Nothing yet";
    SpeichernUnterPunkte: "Speichern unter …", "Save as …";
    Beenden: "Beenden", "Quit";
    Einpassen: "Einpassen", "Fit";
    Hundert: "100 %", "100 %";
    VorherNachher: "Vorher/Nachher", "Before/After";
    Rendern: "Rendern", "Render";
    Abbrechen: "Abbrechen", "Cancel";
    KeinRendernAktiv: "Kein Rendern aktiv", "No rendering running";
    Tastenkuerzel: "Tastenkürzel", "Keyboard shortcuts";
    Ueber: "Über", "About";
    SpracheGewechselt: "Sprache: Deutsch", "Language: English";
    StapelverarbeitungPunkte: "Stapelverarbeitung …", "Batch processing …";
    // ---------------- Tasten ----------------
    TasteLeertaste: "Leertaste", "Space";
    TasteStrgO: "Strg+O", "Ctrl+O";
    TasteStrgS: "Strg+S", "Ctrl+S";
    TasteStrgR: "Strg+R", "Ctrl+R";
    TasteStrgQ: "Strg+Q", "Ctrl+Q";
    TasteStrgZ: "Strg+Z", "Ctrl+Z";
    TasteStrgUmschaltZ: "Strg+Umschalt+Z", "Ctrl+Shift+Z";
    TasteBildAuf: "Bild auf", "Page Up";
    TasteBildAb: "Bild ab", "Page Down";
    TasteMausrad: "Mausrad", "Mouse wheel";
    TasteZiehen: "Ziehen", "Drag";
    TasteRechtsklick: "Rechtsklick", "Right-click";
    TasteKlammern: "[ und ]", "[ and ]";
    // ---------------- Sperrgründe ----------------
    SperreOrdner: "Erst einen Ordner öffnen", "Open a folder first";
    SperreRendertSchon: "Rendern läuft bereits", "Rendering is already running";
    SperreStapelLaeuft: "Stapelverarbeitung läuft", "Batch processing is running";
    SperreZweiQuellen: "Mindestens zwei aktive Quellbilder nötig", "At least two active source images needed";
    SperreErgebnis: "Erst ein Ergebnis rendern oder wählen", "Render or select a result first";
    SperreQuellbild: "Erst ein Quellbild wählen", "Select a source image first";
    SperreWaehrendRendern: "Während des Renderns nicht änderbar", "Cannot be changed while rendering";
    // ---------------- Meldungen des Rahmens ----------------
    NichtGeoeffnet: "{pfad} nicht geöffnet: {fehler}", "{pfad} not opened: {fehler}";
    VorigesAbgebrochen: " · Rendern der vorigen Reihe abgebrochen", " · rendering of the previous series cancelled";
    Geoeffnet: "{name} geöffnet · {n} Quellbilder{zusatz}", "{name} opened · {n} source images{zusatz}";
    KeineBilddatei: "Keine Bilddatei darunter (JPEG, TIFF, PNG oder RAW)", "No image file among them (JPEG, TIFF, PNG or RAW)";
    DateienNichtGeoeffnet: "Dateien nicht geöffnet: {fehler}", "Files not opened: {fehler}";
    SitzungNichtGespeichert: "Sitzung nicht gespeichert: {fehler}", "Session not saved: {fehler}";
    Gespeichert: "Gespeichert: {pfad}", "Saved: {pfad}";
    NichtGespeichert: "Nicht gespeichert: {fehler}", "Not saved: {fehler}";
    RendernAbgebrochen: "Rendern abgebrochen", "Rendering cancelled";
    RendernGescheitert: "Rendern gescheitert: {fehler}", "Rendering failed: {fehler}";
    FremdesErgebnis: "Ergebnis {n} gehört zu einer anderen Reihe und wurde nicht übernommen", "Result {n} belongs to another series and was not added";
    ErgebnisFertig: "Ergebnis {n} fertig · {kurz}", "Result {n} done · {kurz}";
    EngineTrenner: " · Engine: ", " · Engine: ";
    AblageWarteschlange: "Loslassen fügt zur Warteschlange hinzu", "Release to add to the queue";
    AblageOeffnen: "Loslassen zum Öffnen", "Release to open";
    KeineReihe: "Keine Reihe geöffnet", "No series open";
    AktivVon: "{aktiv}/{n} aktiv", "{aktiv}/{n} active";
    LaedtZusatz: " · lädt …", " · loading …";
    BrecheAb: "Breche ab …", "Cancelling …";
    Speichere: "Speichere {pfad} …", "Saving {pfad} …";
    EinstellungenVonErgebnis: "Einstellungen von Ergebnis {n} übernommen", "Settings of result {n} applied";
    ErgebnisGeloescht: "Ergebnis {n} gelöscht, Quellbilder unberührt", "Result {n} deleted, source images untouched";
    RendernGesperrt: "Rendern gesperrt: {grund}", "Rendering blocked: {grund}";
    RendernGestartet: "Rendern gestartet", "Rendering started";
    RendernNichtGestartet: "Rendern nicht gestartet: {fehler}", "Rendering not started: {fehler}";
    FensterNichtGestartet: "Fenster nicht gestartet: {fehler}", "Window not started: {fehler}";
    // ---------------- Arbeitsschritte ----------------
    SchrittLaden: "Laden", "Loading";
    SchrittAusrichten: "Ausrichten", "Aligning";
    SchrittSchaerfe: "Schärfe messen", "Measuring sharpness";
    SchrittVerschmelzen: "Verschmelzen", "Merging";
    SchrittSchreiben: "Schreiben", "Writing";
    // ---------------- Startseite ----------------
    StartTitel: "Fokusreihe öffnen", "Open a focus series";
    StartText: "Ordner wählen oder Ordner und Bilder hierher ziehen.", "Choose a folder, or drag folders and images here.";
    OrdnerOeffnen: "Ordner öffnen", "Open folder";
    OrdnerOeffnenTipp: "Ordner mit der Fokusreihe wählen ({kuerzel})", "Choose the folder with the focus series ({kuerzel})";
    Zuletzt: "Zuletzt", "Recent";
    // ---------------- Hilfe und Über ----------------
    ZurueckZumBild: "Zurück zum Bild", "Back to image";
    AuchEsc: "Auch Esc", "Also Esc";
    HilfeDateiStapel: "Datei und Stapel", "File and stack";
    HilfeSpeichern: "Aktives Ergebnis speichern unter", "Save active result as";
    HilfeEsc: "Rendern abbrechen, Ansicht schließen", "Cancel rendering, close view";
    HilfeBild: "Bild", "Image";
    HilfeZoom: "Zoom zur Maus", "Zoom to pointer";
    HilfeVerschieben: "Verschieben", "Pan";
    HilfeQuellbilder: "Quellbilder", "Source images";
    HilfeVoriges: "Voriges Quellbild", "Previous source image";
    HilfeNaechstes: "Nächstes Quellbild", "Next source image";
    HilfeRechtsklick: "Nur dieses, Ab hier aus", "Only this, Off from here";
    HilfeRetusche: "Retusche", "Retouch";
    HilfePinsel: "Pinsel an/aus", "Brush on/off";
    HilfePinselGroesse: "Pinsel kleiner/größer", "Brush smaller/larger";
    Rueckgaengig: "Rückgängig", "Undo";
    Wiederholen: "Wiederholen", "Redo";
    Version: "Version {v}", "Version {v}";
    UeberText: "Fokusstapeln für Linux. Lizenz EUPL-1.2.", "Focus stacking for Linux. Licence EUPL-1.2.";
    UeberSchrift: "Schrift Atkinson Hyperlegible Next (SIL Open Font License)", "Typeface Atkinson Hyperlegible Next (SIL Open Font License)";
    // ---------------- Ausgaben ----------------
    Ausgaben: "Ausgaben", "Outputs";
    NochKeinErgebnis: "Noch kein Ergebnis. Rendern ({kuerzel}) legt hier eins an.", "No result yet. Render ({kuerzel}) to add one here.";
    ErgebnisLoeschenFrage: "Ergebnis {n} löschen?", "Delete result {n}?";
    LoeschenTipp: "Löscht den Ergebnisordner im Arbeitsordner; Quellbilder bleiben unberührt", "Deletes the result folder in the working folder; source images stay untouched";
    Loeschen: "Löschen", "Delete";
    LoeschenPunkte: "Löschen …", "Delete …";
    Behalten: "Behalten", "Keep";
    ErgebnisN: "Ergebnis {n}", "Result {n}";
    EinstellungenUebernehmen: "Einstellungen übernehmen", "Apply settings";
    KeineVorschau: "Keine Vorschau: {fehler}", "No preview: {fehler}";
    SternEntfernen: "Stern entfernen", "Remove star";
    SternSetzen: "Mit Stern markieren", "Mark with star";
    SternErgebnis: "Stern Ergebnis {n}", "Star result {n}";
    Kartentipp: "Ergebnis {n}: Klick zeigt es, Rechtsklick für mehr", "Result {n}: click to show, right-click for more";
    HinweiseEngine: "Hinweise der Engine:", "Engine notes:";
    // ---------------- Einstellungen ----------------
    MethodeGewichtet: "Gewichtet", "Weighted";
    MethodeTiefenkarte: "Tiefenkarte", "Depth map";
    MethodePyramide: "Pyramide", "Pyramid";
    ErklaerungGewichtet: "Gewichtet: mischt jedes Pixel aus allen Bildern nach lokalem Kontrast. Weich, gut bei glatten Flächen und Haaren.", "Weighted: blends every pixel from all images by local contrast. Soft, good for smooth surfaces and hair.";
    ErklaerungTiefenkarte: "Tiefenkarte: nimmt je Pixel das schärfste Bild. Gut bei vielen Bildern und klaren Kanten; legt eine Tiefenkarte ab.", "Depth map: takes the sharpest image for each pixel. Good for many images and clear edges; saves a depth map.";
    ErklaerungPyramide: "Pyramide: setzt die feinsten Details aus allen Bildern zusammen. Viel Detail, auch bei sich kreuzenden Kanten.", "Pyramid: combines the finest details from all images. Lots of detail, even where edges cross.";
    Einstellungen: "Einstellungen", "Settings";
    Methode: "Methode", "Method";
    Radius: "Radius", "Radius";
    RadiusTipp: "Größe der Umgebung, in der Schärfe gemessen wird", "Size of the neighbourhood in which sharpness is measured";
    Glaettung: "Glättung", "Smoothing";
    GlaettungTipp: "Wie weich die Übergänge zwischen den Bildern werden", "How soft the transitions between the images become";
    Vorbereitung: "Vorbereitung", "Preparation";
    Ausrichten: "Ausrichten", "Align";
    AusrichtenTipp: "Verschiebung, Drehung und Maßstab der Bilder angleichen", "Match shift, rotation and scale of the images";
    Mehr: "Mehr", "More";
    Belichtung: "Belichtung", "Exposure";
    BelichtungTipp: "Helligkeit der Ausgabe in Blendenstufen", "Brightness of the output in stops";
    Ausgabe: "Ausgabe", "Output";
    TiffTipp: "TIFF, 16 Bit", "TIFF, 16-bit";
    PngTipp: "PNG, 16 Bit", "PNG, 16-bit";
    JpegTipp: "JPEG, 8 Bit, mit Qualität", "JPEG, 8-bit, with quality";
    JpegQualitaet: "JPEG-Qualität", "JPEG quality";
    RendernAbbrechenTipp: "Rendern abbrechen (Esc)", "Cancel rendering (Esc)";
    RendernTipp: "Aktive Quellbilder stapeln ({kuerzel})", "Stack the active source images ({kuerzel})";
    // ---------------- Bildansicht ----------------
    QuelleNr: "Quelle {nr}", "Source {nr}";
    ErgebnisTitel: "Ergebnis {n} · {kurz}", "Result {n} · {kurz}";
    VergleichTipp: "Teiler zwischen aktivem Ergebnis und gewähltem Quellbild (Leertaste)", "Divider between the active result and the selected source image (Space)";
    Pinsel: "Pinsel", "Brush";
    PinselTipp: "Bereiche aus dem gewählten Quellbild ins Ergebnis malen (B)", "Paint areas from the selected source image into the result (B)";
    Lupe: "Lupe", "Loupe";
    LupeTipp: "200 % unter dem Mauszeiger", "200 % under the pointer";
    Eingepasst: "eingepasst", "fitted";
    EinpassenTipp: "Ganzes Bild zeigen (0)", "Show the whole image (0)";
    HundertTipp: "Ein Bildpunkt je Bildschirmpunkt (1)", "One image pixel per screen point (1)";
    Bildflaeche: "Bildfläche", "Image area";
    BildNichtLadbar: "⚠ Bild nicht ladbar: {fehler}", "⚠ Image not loadable: {fehler}";
    LaedtPunkte: "Lädt …", "Loading …";
    // ---------------- Quellbilder ----------------
    AktiveVonAllen: "Aktive von allen Quellbildern", "Active of all source images";
    AlleSchonAn: "Alle Quellbilder sind schon an", "All source images are already on";
    AlleAn: "Alle an", "All on";
    AlleAnTipp: "Alle Quellbilder verwenden", "Use all source images";
    AlleSchonAus: "Alle Quellbilder sind schon aus", "All source images are already off";
    AlleAus: "Alle aus", "All off";
    AlleAusTipp: "Kein Quellbild verwenden", "Use no source image";
    BeimRendernVerwenden: "Beim Rendern verwenden", "Use when rendering";
    QuellbildVerwenden: "Quellbild {nr} verwenden", "Use source image {nr}";
    NurDieses: "Nur dieses", "Only this";
    AbHierAus: "Ab hier aus", "Off from here";
    KeineMiniatur: "Keine Miniatur: {fehler}", "No thumbnail: {fehler}";
    Scharf: "Scharf: {anteil} der Fläche, {relativ} des schärfsten Bildes", "Sharp: {anteil} of the area, {relativ} of the sharpest image";
    SchaerfeNichtMessbar: "Schärfe nicht messbar: {fehler}", "Sharpness not measurable: {fehler}";
    SchaerfeWirdGemessen: "Schärfe wird gemessen", "Measuring sharpness";
    // ---------------- Ordnerdialog ----------------
    ErgebnisSpeichernUnter: "Ergebnis {n} speichern unter", "Save result {n} as";
    SchonGanzOben: "Schon ganz oben", "Already at the top";
    NachOben: "Nach oben", "Up";
    UebergeordneterOrdner: "Übergeordneter Ordner", "Parent folder";
    PfadEingeben: "Pfad eingeben und Eingabe drücken", "Type a path and press Enter";
    NochNichtsGeoeffnet: "Noch nichts geöffnet", "Nothing opened yet";
    LeseOrdner: "Lese Ordner …", "Reading folder …";
    KeineUnterordner: "Keine Unterordner", "No subfolders";
    KeineBilderHier: "In diesem Ordner liegen keine Bilder", "There are no images in this folder";
    OeffnenBilder: "Öffnen · {n} Bilder", "Open · {n} images";
    Dateiname: "Dateiname", "File name";
    DateinameFehlt: "Dateiname fehlt", "File name missing";
    Speichern: "Speichern", "Save";
    // ---------------- Retusche ----------------
    QuelleEigene: "Ergebnis {n} kann nicht seine eigene Quelle sein", "Result {n} cannot be its own source";
    ErgebnisWeg: "Ergebnis {n} gibt es nicht mehr", "Result {n} no longer exists";
    QuellbildAlsQuelle: "Erst ein Quellbild als Quelle wählen", "Select a source image as source first";
    QuellbildNichtAktiv: "Quellbild {nr} war beim Rendern von Ergebnis {n} nicht aktiv", "Source image {nr} was not active when result {n} was rendered";
    Quellbild: "Quellbild", "Source image";
    RetuscheSpeichert: "Retusche wird gespeichert …", "Saving retouch …";
    RetuscheLaedt: "Retusche wird geladen …", "Loading retouch …";
    RueckgaengigRechnet: "Rückgängig rechnet …", "Undo in progress …";
    QuelleVorbereitet: "Quelle wird vorbereitet …", "Preparing source …";
    PinselErstErgebnis: "Pinsel: erst ein Ergebnis rendern oder wählen", "Brush: render or select a result first";
    IstRetuschequelle: "Ergebnis {n} ist Retuschequelle; Quellbild wählen hebt das auf", "Result {n} is the retouch source; selecting a source image cancels this";
    NichtsZurueckPinsel: "Nichts zurückzunehmen: Pinsel an einem Ergebnis benutzen", "Nothing to undo: use the brush on a result";
    NichtsZurueck: "Nichts zurückzunehmen", "Nothing to undo";
    NichtsZuWiederholen: "Nichts zu wiederholen", "Nothing to redo";
    RueckgaengigNicht: "Rückgängig nicht möglich: {fehler}", "Undo not possible: {fehler}";
    WiederholenNicht: "Wiederholen nicht möglich: {fehler}", "Redo not possible: {fehler}";
    SchrittGescheitert: "Retusche von Ergebnis {n}: Schritt gescheitert ({fehler}); der zuletzt gespeicherte Stand wird neu geladen", "Retouch of result {n}: step failed ({fehler}); reloading the last saved state";
    AusgabeAbgebrochen: " · Speichern des Bildes abgebrochen", " · saving the image cancelled";
    RetuscheNichtGespeichertVersuch: "Retusche nicht gespeichert: {grund}; neuer Versuch in {s} s", "Retouch not saved: {grund}; retrying in {s} s";
    RetuscheErgebnisNichtGespeichert: "Retusche von Ergebnis {n} nicht gespeichert: {grund}", "Retouch of result {n} not saved: {grund}";
    RetuscheVerworfen: "Retusche von Ergebnis {n} verworfen", "Retouch of result {n} discarded";
    RetuscheErgebnisFehler: "Retusche von Ergebnis {n}: {grund}", "Retouch of result {n}: {grund}";
    RetuscheNichtLadbar: "Retusche nicht ladbar: {fehler}", "Retouch not loadable: {fehler}";
    Abbruch: "Abbruch", "Aborted";
    LadenAbgebrochen: "Laden abgebrochen", "Loading aborted";
    VorbereitenAbgebrochen: "Vorbereiten abgebrochen", "Preparation aborted";
    PinselMeldung: "Pinsel: {grund}", "Brush: {grund}";
    KeinPinselstrichZurueck: "Kein Pinselstrich zurückzunehmen", "No brush stroke to undo";
    KeinZurueckgenommener: "Kein zurückgenommener Strich", "No undone stroke";
    KeinStrichZurueck: "Kein Strich zurückzunehmen", "No stroke to undo";
    RetuscheVerwerfenPunkte: "Retusche verwerfen …", "Discard retouch …";
    NichtRetuschiert: "Dieses Ergebnis ist nicht retuschiert", "This result is not retouched";
    Retusche: "Retusche", "Retouch";
    Aus: "Aus", "Off";
    PinselAusTipp: "Pinsel ausschalten (B)", "Turn brush off (B)";
    QuelleName: "Quelle: {name}", "Source: {name}";
    QuelleTipp: "Quellbild links wählen oder Rechtsklick auf ein Ergebnis", "Select a source image on the left or right-click a result";
    Groesse: "Größe", "Size";
    GroesseTipp: "Durchmesser am Bildschirm in Punkten (logische Pixel), [ und ]", "Diameter on screen in points (logical pixels), [ and ]";
    GroesseBildpixelMax: "{grund}; bei dieser Vergrößerung {g} Bildpixel (Höchstwert beim Malen, damit die Oberfläche flüssig bleibt)", "{grund}; at this magnification {g} image pixels (maximum while painting, to keep the interface smooth)";
    GroesseBildpixel: "{grund}; bei dieser Vergrößerung {g} Bildpixel", "{grund}; at this magnification {g} image pixels";
    Haerte: "Härte", "Hardness";
    HaerteTipp: "100 % = harte Kante, 0 % = weich bis zur Mitte", "100 % = hard edge, 0 % = soft to the centre";
    AlleStricheLoeschen: "Alle Striche dieses Ergebnisses löschen?", "Delete all strokes of this result?";
    Verwerfen: "Verwerfen", "Discard";
    EigeneQuelleAktiv: "Das aktive Ergebnis kann nicht seine eigene Quelle sein", "The active result cannot be its own source";
    AlsRetuschequelle: "Als Retuschequelle", "Use as retouch source";
    // ---------------- Stapelverarbeitung ----------------
    NichtsHinzufuegen: "Während der Stapelverarbeitung nichts hinzufügen", "Nothing can be added during batch processing";
    KeinOrdnerKeineBilddatei: "Kein Ordner und keine Bilddatei darunter", "No folder and no image file among them";
    HinzugefuegtEinzelne: "{reihen} hinzugefügt · {n} allein stehende Aufnahme übersprungen", "{reihen} added · {n} isolated shot skipped";
    HinzugefuegtEinzelneMehrere: "{reihen} hinzugefügt · {n} allein stehende Aufnahmen übersprungen", "{reihen} added · {n} isolated shots skipped";
    Hinzugefuegt: "{reihen} hinzugefügt", "{reihen} added";
    LaeuftSchon: "Läuft schon", "Already running";
    StapelBeendet: "Stapelverarbeitung beendet · {gut} von {n} fertig{fehler}", "Batch processing finished · {gut} of {n} done{fehler}";
    MitFehler: " · {n} mit Fehler", " · {n} with errors";
    EineReihe: "1 Reihe", "1 series";
    Reihen: "{n} Reihen", "{n} series";
    Tiff16: "TIFF 16 Bit", "TIFF 16-bit";
    Png16: "PNG 16 Bit", "PNG 16-bit";
    EinBild: "1 Bild", "1 image";
    Bilder: "{n} Bilder", "{n} images";
    OrdnerNichtLesbar: "Ordner nicht lesbar", "Folder not readable";
    EinzelneDateien: "Einzelne Dateien", "Individual files";
    DateienAus: "Ausgewählte Dateien aus {pfad}", "Selected files from {pfad}";
    Stapelverarbeitung: "Stapelverarbeitung", "Batch processing";
    Schliessen: "Schließen", "Close";
    SchliessenTipp: "Zurück zur Bildansicht; eine laufende Verarbeitung läuft weiter", "Back to the image view; a running batch continues";
    AlleReihen: "Alle Reihen: {m} · Radius {r} · Glättung {g} · {a} · {f}", "All series: {m} · radius {r} · smoothing {g} · {a} · {f}";
    AusrichtenKlein: "ausrichten", "align";
    OhneAusrichten: "ohne Ausrichten", "no alignment";
    OrdnerHinzufuegen: "Ordner hinzufügen …", "Add folder …";
    OrdnerHinzufuegenTipp: "Ordner wählen; Ordner und Bilder lassen sich auch hierher ziehen", "Choose a folder; folders and images can also be dragged here";
    KeinOrdnerOffen: "Kein Ordner geöffnet", "No folder open";
    OffenenHinzufuegen: "Offenen Ordner hinzufügen", "Add open folder";
    StapelEinstTipp: "Methode, Radius, Glättung, Ausrichten, Belichtung und Ausgabe der offenen Sitzung", "Method, radius, smoothing, alignment, exposure and output of the open session";
    EinstSitzungUebernommen: "Einstellungen der offenen Sitzung übernommen", "Settings of the open session applied";
    OrdnerTeilen: "Ordner teilen", "Split folders";
    TeilenNicht: "nicht", "no";
    TeilenZeit: "nach Zeitabstand", "by time gap";
    TeilenAnzahl: "nach Bildzahl", "by image count";
    TeilenTipp: "Gilt für Ordner, die danach hinzukommen", "Applies to folders added afterwards";
    SekundenTipp: "Neue Reihe, wenn zwei Aufnahmen weiter auseinanderliegen", "New series when two shots are further apart";
    BilderEinheit: " Bilder", " images";
    AnzahlTipp: "Bilder je Reihe; die letzte darf kürzer sein", "Images per series; the last may be shorter";
    Ziel: "Ziel", "Target";
    ZielHinweis: "leer = Arbeitsordner der Reihe", "empty = working folder of the series";
    ZielTipp: "Leer lassen: Ergebnisse landen im Arbeitsordner neben jeder Quelle", "Leave empty: results go to the working folder next to each source";
    NochKeineReihe: "Noch keine Reihe. Ordner hinzufügen oder hierher ziehen.", "No series yet. Add folders or drag them here.";
    FertigName: "fertig · {name}", "done · {name}";
    LaeuftGerade: "Läuft gerade", "Running";
    Entfernen: "Entfernen", "Remove";
    Gesamt: "Gesamt {p}", "Total {p}";
    StapelAbbrechenTipp: "Bricht die laufende Reihe ab; die übrigen bleiben in der Schlange", "Cancels the running series; the others stay in the queue";
    RendernImFenster: "Rendern im Fenster läuft", "Rendering in the window is running";
    ErstOrdnerHinzufuegen: "Erst Ordner hinzufügen", "Add folders first";
    AlleFertig: "Alle Reihen sind fertig", "All series are done";
    StartReihen: "Start · {reihen}", "Start · {reihen}";
    NochKeineFertig: "Noch keine Reihe fertig", "No series done yet";
    FertigeEntfernen: "Fertige entfernen", "Remove finished";
    StapelGestartet: "Stapelverarbeitung gestartet", "Batch processing started";
    NichtGestartet: "Nicht gestartet: {fehler}", "Not started: {fehler}";
    StatusWartet: "wartet", "waiting";
    StatusLaeuft: "läuft {p} · {schritt}", "running {p} · {schritt}";
    StatusFertig: "fertig: {datei} ({dauer})", "done: {datei} ({dauer})";
    StatusFehler: "Fehler: {fehler}", "Error: {fehler}";
    StatusAbgebrochen: "abgebrochen", "cancelled";
    // ---------------- Kommandozeile ----------------
    EinzelneUebersprungen: "Hinweis: einzelne Aufnahme ohne Reihe übersprungen: {pfad}", "Note: single shot without series skipped: {pfad}";
    UnbekannteOption: "Unbekannte Option {o}", "Unknown option {o}";
    ZuVieleArgumente: "Zu viele Argumente", "Too many arguments";
    BrauchtWert: "{name} braucht einen Wert", "{name} needs a value";
    KeinGueltigerText: "Wert von {name} ist kein gültiger Text", "Value of {name} is not valid text";
    MethodeKennt: "{name} kennt gewichtet, tiefenkarte oder pyramide, nicht „{w}“", "{name} accepts weighted, depthmap or pyramid, not “{w}”";
    ZuGross: "{name} zu groß", "{name} too large";
    BrauchtOrdner: "{name} braucht einen Ordner", "{name} needs a folder";
    StapelnOhneOrdner: "{befehl} braucht mindestens einen ORDNER", "{befehl} needs at least one FOLDER";
    QualitaetNurJpeg: "{name} gilt nur mit --ausgabe jpeg", "{name} only applies with --output jpeg";
    ZahlErwartet: "{name} erwartet eine Zahl, nicht „{w}“", "{name} expects a number, not “{w}”";
    BelichtungBereich: "{name} muss zwischen −20 und +20 liegen, nicht {w}", "{name} must be between −20 and +20, not {w}";
    AusgabeKennt: "{name} kennt tiff, png oder jpeg, nicht „{w}“", "{name} accepts tiff, png or jpeg, not “{w}”";
    GanzeZahlErwartet: "{name} erwartet eine ganze Zahl, nicht „{w}“", "{name} expects a whole number, not “{w}”";
    ZahlBereich: "{name} muss zwischen {von} und {bis} liegen, nicht {z}", "{name} must be between {von} and {bis}, not {z}";
    TeilenFalsch: "{name} erwartet zeit=SEKUNDEN oder anzahl=N, nicht „{w}“", "{name} expects time=SECONDS or count=N, not “{w}”";
    AnzahlAbZwei: "{name} {art}=N braucht N ab 2 (eine Reihe hat mindestens zwei Bilder)", "{name} {art}=N needs N of at least 2 (a series has at least two images)";
    Kurzhilfe: HILFE_DE, HILFE_EN;
}

/// Kurzhilfe der Kommandozeile, Deutsch (auch [`crate::stapel::HILFE`]).
pub const HILFE_DE: &str = "\
Aufruf: fokusstapel-studio [ORDNER]
       fokusstapel-studio stapeln ORDNER… [Optionen]
       fokusstapel-studio --hilfe | --version

Ohne Argument öffnet sich das Fenster, mit ORDNER das Fenster mit diesem Ordner.
„stapeln“ rechnet ohne Fenster jede Reihe mit denselben Einstellungen.

Optionen für stapeln (die englischen Optionsnamen gehen ebenso):
  --methode M              Methode: gewichtet, tiefenkarte oder pyramide
                           (Standard pyramide)
  --radius N               Radius 1 bis 64 (Standard je Methode: gewichtet 16,
                           tiefenkarte und pyramide 8)
  --glaettung N            Glättung 0 bis 20 (Standard je Methode: gewichtet 10,
                           tiefenkarte und pyramide 4)
  --ausgabe tiff|png|jpeg  Ausgabeformat (Standard tiff, 16 Bit)
  --qualitaet N            JPEG-Qualität 1 bis 100 (nur mit --ausgabe jpeg,
                           Standard 92)
  --ziel ORDNER            Bilder dorthin schreiben (Standard: Arbeitsordner der Reihe,
                           meist <ordner>/.fokusstapel-studio/, bei geteilten
                           Reihen darin auswahl-<hash>/)
  --teilen zeit=S          Neue Reihe, wenn zwei Aufnahmen mehr als S Sekunden trennen
  --teilen anzahl=N        Feste Bildzahl je Reihe (N ab 2; ein Rest von einem
                           Bild kommt zur vorigen Reihe)
  --belichtung EV          Helligkeitskorrektur in Blenden (Standard 0)
  --ohne-ausrichten        Bilder nicht ausrichten

Je Reihe eine Zeile auf stderr; beim Teilen nach Zeit allein stehende Aufnahmen
werden nicht gestapelt und als Hinweis gemeldet. Exitcode 0: alles fertig,
1: mindestens eine Reihe gescheitert, 2: Aufruf falsch.";

/// Kurzhilfe der Kommandozeile, Englisch. Die deutschen Optionsnamen gelten weiter;
/// genannt sind die englischen Aliase.
pub const HILFE_EN: &str = "\
Usage: fokusstapel-studio [FOLDER]
       fokusstapel-studio stack FOLDER… [options]
       fokusstapel-studio --help | --version

Without an argument the window opens; with FOLDER the window opens that folder.
“stack” (also “stapeln”) processes every series without a window, all with the
same settings.

Options for stack (the German option names work as well):
  --method M               Method: weighted, depthmap or pyramid
                           (default pyramid)
  --radius N               Radius 1 to 64 (default per method: weighted 16,
                           depthmap and pyramid 8)
  --smoothing N            Smoothing 0 to 20 (default per method: weighted 10,
                           depthmap and pyramid 4)
  --output tiff|png|jpeg   Output format (default tiff, 16-bit)
  --quality N              JPEG quality 1 to 100 (only with --output jpeg,
                           default 92)
  --target FOLDER          Write images there (default: working folder of the series,
                           usually <folder>/.fokusstapel-studio/, for split
                           series auswahl-<hash>/ inside it)
  --split time=S           New series when two shots are more than S seconds apart
  --split count=N          Fixed number of images per series (N at least 2; a
                           remainder of one image joins the previous series)
  --exposure EV            Brightness correction in stops (default 0)
  --no-align               Do not align the images

One line per series on stderr; when splitting by time, isolated shots are not
stacked and are reported as a note. Exit code 0: all done, 1: at least one series
failed, 2: wrong invocation.";

/// Text in der gewählten Sprache (Kurzform für [`T::in_`]).
#[must_use]
pub fn t(sprache: Sprache, k: T) -> &'static str {
    k.in_(sprache)
}

/// Kommazahl in Engine-Texten („−31,0“, „0,93“, „6,9 GiB“) auf Dezimalpunkt umstellen:
/// Ein Komma zwischen zwei Ziffern wird zum Punkt, jedes andere Komma bleibt.
fn dezimalpunkt(text: &str) -> String {
    let z: Vec<char> = text.chars().collect();
    z.iter()
        .enumerate()
        .map(|(i, &c)| {
            let ziffer =
                |j: Option<usize>| j.and_then(|j| z.get(j)).is_some_and(char::is_ascii_digit);
            if c == ',' && ziffer(i.checked_sub(1)) && ziffer(Some(i + 1)) {
                '.'
            } else {
                c
            }
        })
        .collect()
}

/// Lücke für die englische Fassung: Ist sie eine Zahl, höchstens mit Vorzeichen und
/// Einheit („−31,0“, „0,42“, „6,9 GiB“, „+33,5“), bekommt sie den Dezimalpunkt. Alles
/// andere, vor allem Pfade und Dateinamen (`/fotos/serie_1,5x`, `31 (IMG_1,2.tif)`),
/// bleibt unverändert.
fn zahl_englisch(luecke: &str) -> String {
    let zahl = luecke
        .rsplit_once(' ')
        .filter(|(_, einheit)| {
            (1..=4).contains(&einheit.len()) && einheit.chars().all(|c| c.is_ascii_alphabetic())
        })
        .map_or(luecke, |(zahl, _)| zahl);
    let ohne_vorzeichen = zahl.trim_start_matches(['+', '-', '−']);
    let mut teile = ohne_vorzeichen.splitn(2, ',');
    let ganz = teile.next().unwrap_or_default();
    let ist_zahl = !ganz.is_empty()
        && ganz.chars().all(|c| c.is_ascii_digit())
        && teile
            .next()
            .is_none_or(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if ist_zahl {
        dezimalpunkt(luecke)
    } else {
        luecke.to_owned()
    }
}

/// Muster bekannter deutscher Meldungen aus Engine und Kern. `{}` ist eine Lücke (`{?}`
/// eine, die leer sein darf, `{p}` ein Pfad, der unverändert bleibt, `{u}` eine, deren
/// Inhalt selbst bekannt sein muss, sonst bleibt die ganze Meldung im Original); in der
/// englischen Fassung stehen `{0}`, `{1}` … für die Lücken. Lücken werden selbst wieder
/// übersetzt (verschachtelte Gründe), Lücken, die nur eine Kommazahl sind, bekommen den
/// Dezimalpunkt (siehe [`zahl_englisch`]); Pfade und Dateinamen bleiben, wie sie sind.
/// Reihenfolge zählt: Besondere Muster vor allgemeinen.
///
/// Quellen: `fokus-stapler/src/pipeline.rs` (Hinweise zur Ausrichtung),
/// `pipeline/ausrichten.rs`, `geometrie/ecc.rs` (Gründe), `pipeline/speicher.rs`
/// (Speicherbudget), `studio-kern/src/sitzung.rs` (Öffnen), `studio-kern/src/lib.rs`
/// (Fehlerarten), eigene Fehler dieser App (`vorlieben.rs`, `arbeiter.rs`).
pub const MUSTER: &[(&str, &str)] = &[
    // Hinweise zur Ausrichtung je Aufnahme (pipeline.rs).
    (
        "Aufnahme {}: Sprung gegenüber der vorigen Aufnahme ({}, Maßstab {} %); nicht gestapelt",
        "Shot {0}: jump relative to the previous shot ({1}, scale {2} %); not stacked",
    ),
    (
        "Aufnahme {}: Ausrichtung außerhalb der Grenzen ({}, Maßstab {} %); Profilwert verwendet",
        "Shot {0}: alignment outside the limits ({1}, scale {2} %); profile value used",
    ),
    (
        "Aufnahme {}: Ausrichtung nicht gesichert ({}, Korrelation {}); wie die vorige Aufnahme ausgerichtet",
        "Shot {0}: alignment not reliable ({1}, correlation {2}); aligned like the previous shot",
    ),
    (
        "{} Aufnahmen zwischen {} und {}: Lage über der Grenze der Reihe (Maßstab bis {} %, starke Fokusatmung); gemessene Ausrichtung verwendet, hochskaliert",
        "{0} shots between {1} and {2}: position beyond the limit of the series (scale up to {3} %, strong focus breathing); measured alignment used, upscaled",
    ),
    (
        "Aufnahme {}: Lage über der Grenze der Reihe (Maßstab bis {} %, starke Fokusatmung); gemessene Ausrichtung verwendet, hochskaliert",
        "Shot {0}: position beyond the limit of the series (scale up to {1} %, strong focus breathing); measured alignment used, upscaled",
    ),
    ("Aufnahme {}: {}", "Shot {0}: {1}"),
    // Gründe der Ausrichtung (ausrichten.rs, ecc.rs, pipeline.rs).
    (
        "Residuum-Grenze oder Mindestkorrelation verletzt",
        "residual limit or minimum correlation violated",
    ),
    ("Grenze verletzt", "limit violated"),
    (
        "Grenze der Reihe überschritten, Messung verlässlich und angewendet",
        "limit of the series exceeded, measurement reliable and applied",
    ),
    (
        "Messung zur vorigen Aufnahme unsicher, gegen Aufnahme {} gemessen (Korrelation {})",
        "measurement against the previous shot uncertain, measured against shot {0} (correlation {1})",
    ),
    // Weitere Hinweise der Engine (pipeline.rs).
    (
        "Ausrichten aus: Profil und bildbasierte Ausrichtung nicht verwendet",
        "Alignment off: profile and image-based alignment not used",
    ),
    (
        "Ergebnis fertig; Arbeitsdateien aufräumen: {}",
        "Result done; cleaning up working files: {0}",
    ),
    // Speicherbudget (speicher.rs, lib.rs).
    ("Speicherbudget prüfen: {u}", "Check the memory budget: {0}"),
    (
        "{} braucht etwa {} Arbeitsspeicher, eingeplant sind {}, frei sind gerade {}. Was tun: {}",
        "{0} needs about {1} of memory, the budget is {2}, currently free: {3}. What to do: {4}",
    ),
    (
        "{} braucht etwa {} Arbeitsspeicher, eingeplant sind {}. Was tun: {}",
        "{0} needs about {1} of memory, the budget is {2}. What to do: {3}",
    ),
    (
        "Das Budget ist mit der Umgebungsvariable {} festgelegt. {}",
        "The budget is set by the environment variable {0}. {1}",
    ),
    (
        "Es ist genug frei: den Wert auf {} erhöhen oder die Variable entfernen (dann gilt das aus dem freien Speicher abgeleitete Budget) und neu rendern.",
        "Enough is free: raise the value to {0} or remove the variable (then the budget derived from free memory applies) and render again.",
    ),
    (
        "Es ist genug frei. Das Budget mit der Umgebungsvariable {} erhöhen und neu rendern.",
        "Enough is free. Raise the budget with the environment variable {0} and render again.",
    ),
    (
        "Andere Programme schließen, bis etwa {} frei sind, und neu rendern{?}, weniger Aufnahmen stapeln oder die Bilder verkleinert stapeln.",
        "Close other programs until about {0} is free and render again{1}, stack fewer shots or stack the images downscaled.",
    ),
    (
        " (dabei die Variable erhöhen oder entfernen)",
        " (raising or removing the variable)",
    ),
    (
        "Die Methode Pyramide mit {} Aufnahmen bei {}",
        "The pyramid method with {0} shots at {1}",
    ),
    // Öffnen (sitzung.rs) und Fehlerarten (lib.rs).
    (
        "In {p} liegen keine unterstützten Bilder (JPEG, TIFF, PNG, RAW)",
        "There are no supported images in {0} (JPEG, TIFF, PNG, RAW)",
    ),
    (
        "Keine unterstützten Bilder in der Auswahl (JPEG, TIFF, PNG, RAW)",
        "No supported images in the selection (JPEG, TIFF, PNG, RAW)",
    ),
    ("Keine Dateien übergeben", "No files given"),
    ("Ordner {p} nicht lesbar: {}", "Folder {0} not readable: {1}"),
    ("{p} ist kein Ordner", "{0} is not a folder"),
    ("Dateizugriff nicht möglich: {}", "File access not possible: {0}"),
    // Eingabefehler und voller Datenträger (pipeline.rs, lib.rs). Die Dateinamen der
    // ungleichen Bildmaße sind Pfade und bleiben unverändert.
    (
        "Unterschiedliche Bildmaße: {p} hat {} × {} px, {p} hat {} × {} px. Alle Aufnahmen einer Reihe brauchen dieselbe Größe und dieselbe Lage (hoch oder quer); abweichende Aufnahmen abhaken",
        "Different image sizes: {0} is {1} × {2} px, {3} is {4} × {5} px. All shots of a series need the same size and the same orientation (portrait or landscape); untick the differing shots",
    ),
    ("Eingabe prüfen: {u}", "Check the input: {0}"),
    // Retusche aus Quellen eines Ergebnisses (pipeline/ausgerichtet.rs).
    (
        "Quellbild {} ist per EXIF gedreht, das Ergebnis stammt von einer älteren Version, die die Drehung nicht anwandte; Ergebnis neu rendern, dann ist Retusche aus dieser Quelle möglich",
        "Source image {0} is rotated by EXIF, the result comes from an older version that did not apply the rotation; render the result again, then retouching from this source is possible",
    ),
    (
        "Quellbild {p} wurde seit dem Rendern verändert; Retusche aus dieser Quelle gesperrt",
        "Source image {0} has changed since rendering; retouching from this source is locked",
    ),
    ("Quellbild fehlt: {p}", "Source image missing: {0}"),
    // RAW-Leser und Ausrichtung (roh.rs, pipeline/ausrichten.rs).
    (
        "RAW-Bild zu groß: {} × {} px (höchstens {} px Kante und {} Megapixel)",
        "RAW image too large: {0} × {1} px (at most {2} px edge and {3} megapixels)",
    ),
    ("Keine Aufnahmen zum Ausrichten", "No shots to align"),
    (
        "Datenträger voll ({}). Was tun: Platz schaffen und neu rendern; die Arbeitsdateien eines Laufs brauchen etwa Aufnahmen × Breite × Höhe × 12 Byte.",
        "Disk full ({0}). What to do: free up space and render again; the working files of a run need about shots × width × height × 12 bytes.",
    ),
    (
        "Datei zu groß für den Datenträger ({}). Was tun: einen Datenträger ohne Größengrenze für Dateien wählen (etwa nicht FAT32) und neu rendern.",
        "File too large for the disk ({0}). What to do: choose a disk without a file size limit (for example not FAT32) and render again.",
    ),
    ("Abgebrochen", "Cancelled"),
    // Fehler dieser App aus Hintergrundthreads und vor der Sprachwahl.
    ("Vorlieben nicht lesbar ({p}): {}", "Preferences not readable ({0}): {1}"),
    ("Vorlieben nicht gespeichert ({p}): {}", "Preferences not saved ({0}): {1}"),
    ("Ordner nicht lesbar ({p}): {}", "Folder not readable ({0}): {1}"),
    ("Bilddaten unstimmig ({}, {} Byte)", "Image data inconsistent ({0}, {1} bytes)"),
    ("Hintergrundarbeit nicht startbar: {}", "Background work could not start: {0}"),
];

/// Deutsche Meldung aus Engine oder Kern für die Anzeige: Im Englischen übersetzt, wenn
/// ein Muster aus [`MUSTER`] passt, sonst unverändert. Im Deutschen immer unverändert.
#[must_use]
pub fn fremdtext(sprache: Sprache, text: &str) -> String {
    match sprache {
        Sprache::De => text.to_owned(),
        Sprache::En => uebersetzen(text, 0).unwrap_or_else(|| text.to_owned()),
    }
}

/// Übersetzt `text` nach dem ersten passenden Muster; `None`, wenn keines passt.
fn uebersetzen(text: &str, tiefe: u8) -> Option<String> {
    if tiefe > 4 {
        return None;
    }
    MUSTER.iter().find_map(|(de, en)| {
        let luecken = passen(de, text)?;
        let mut innen = Vec::with_capacity(luecken.len());
        for (l, art) in &luecken {
            innen.push(match art {
                Luecke::Pfad => (*l).to_owned(),
                Luecke::Text => uebersetzen(l, tiefe + 1).unwrap_or_else(|| zahl_englisch(l)),
                // Nur übersetzen, wenn der Inhalt selbst bekannt ist; sonst passt das Muster
                // nicht, und die Meldung bleibt ganz im Original.
                Luecke::Pflicht => uebersetzen(l, tiefe + 1)?,
            });
        }
        Some(fuellen(en, |name| {
            name.parse::<usize>()
                .ok()
                .and_then(|i| innen.get(i).cloned())
        }))
    })
}

/// Art einer Lücke im Muster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Luecke {
    /// `{}`/`{?}`: wird übersetzt, wenn bekannt, sonst bleibt sie (Zahlen mit Punkt).
    Text,
    /// `{p}`: Pfad oder Dateiname, bleibt unverändert.
    Pfad,
    /// `{u}`: muss selbst übersetzbar sein, sonst passt das Muster nicht.
    Pflicht,
}

/// Lücken von `muster` in `text`, wenn der Text dazu passt, jede mit ihrer Art. Feste
/// Teile müssen in dieser Reihenfolge vorkommen. `{}` ist eine Lücke mit mindestens einem
/// Zeichen (die kürzeste, die passt), `{?}` darf leer sein, `{p}` ist ein Pfad (mindestens
/// ein Zeichen, wird nie übersetzt oder umformatiert), `{u}` muss selbst übersetzbar sein.
fn passen<'a>(muster: &str, text: &'a str) -> Option<Vec<(&'a str, Luecke)>> {
    // Muster in feste Teile und Lückenarten zerlegen: teile[0] Lücke teile[1] Lücke …
    let mut teile = Vec::new();
    let mut leer_erlaubt = Vec::new();
    let mut pfade = Vec::new();
    let mut rest = muster;
    loop {
        // (Position, Länge, darf leer sein, ist Pfad) der vordersten Lücke.
        let naechste = [
            ("{}", false, Luecke::Text),
            ("{?}", true, Luecke::Text),
            ("{p}", false, Luecke::Pfad),
            ("{u}", false, Luecke::Pflicht),
        ]
        .into_iter()
        .filter_map(|(z, leer, pfad)| rest.find(z).map(|pos| (pos, z.len(), leer, pfad)))
        .min_by_key(|&(pos, ..)| pos);
        let Some((pos, laenge, leer, pfad)) = naechste else {
            break;
        };
        teile.push(&rest[..pos]);
        leer_erlaubt.push(leer);
        pfade.push(pfad);
        rest = &rest[pos + laenge..];
    }
    teile.push(rest);
    let (erster, folgende) = teile.split_first()?;
    let mut ort = text.strip_prefix(erster)?;
    let mut luecken = Vec::new();
    for (i, teil) in folgende.iter().enumerate() {
        let mindestens = usize::from(!leer_erlaubt[i]);
        if i + 1 == folgende.len() {
            let l = ort.strip_suffix(teil)?;
            if l.len() < mindestens {
                return None;
            }
            luecken.push((l, pfade[i]));
            ort = "";
        } else {
            // Mindestens ein ganzes Zeichen, nicht ein Byte: Beginnt die Lücke mit einem
            // Mehrbyte-Zeichen (etwa „Ähre_002.jpg“), läge Byte 1 mitten im Zeichen.
            let ab = if mindestens > 0 {
                ort.chars().next()?.len_utf8()
            } else {
                0
            };
            let pos = ort.get(ab..)?.find(teil)? + ab;
            luecken.push((&ort[..pos], pfade[i]));
            ort = &ort[pos + teil.len()..];
        }
    }
    ort.is_empty().then_some(luecken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Schlüssel, deren Text in beiden Sprachen bewusst gleich ist.
    const GLEICH: &[T] = &[
        T::Hundert,
        T::EngineTrenner,
        T::Radius,
        T::Version,
        T::StartReihen,
    ];

    fn platzhalter(text: &str) -> BTreeSet<String> {
        let mut aus = BTreeSet::new();
        let mut rest = text;
        while let Some(a) = rest.find('{') {
            let Some(e) = rest[a..].find('}') else { break };
            aus.insert(rest[a..=a + e].to_owned());
            rest = &rest[a + e + 1..];
        }
        aus
    }

    /// (a) Jeder Schlüssel hat in beiden Sprachen einen nicht leeren Text, und Englisch
    /// ist nicht versehentlich der deutsche Text (außer den bewusst gleichen).
    #[test]
    fn katalog_vollstaendig() {
        assert!(
            T::ALLE.len() > 250,
            "Katalog unerwartet klein: {}",
            T::ALLE.len()
        );
        let mut fehlt = Vec::new();
        for &k in T::ALLE {
            for s in Sprache::ALLE {
                if k.in_(s).trim().is_empty() {
                    fehlt.push(format!("{k:?} ({})", s.kuerzel()));
                }
            }
            if k.de() == k.en() && !GLEICH.contains(&k) {
                fehlt.push(format!("{k:?} (en = de)"));
            }
        }
        assert!(fehlt.is_empty(), "Texte fehlen: {fehlt:?}");
    }

    #[test]
    fn platzhalter_gleich() {
        for &k in T::ALLE {
            assert_eq!(platzhalter(k.de()), platzhalter(k.en()), "{k:?}");
        }
    }

    #[test]
    fn englisch_ohne_deutsche_buchstaben() {
        for &k in T::ALLE {
            assert!(
                !k.en().contains(['ä', 'ö', 'ü', 'Ä', 'Ö', 'Ü', 'ß']),
                "{k:?}: {}",
                k.en()
            );
        }
    }

    #[test]
    fn f_fuellt_platzhalter() {
        let n = 5;
        assert_eq!(
            T::Geoeffnet.f(
                Sprache::En,
                &[("name", &"reihe"), ("n", &n), ("zusatz", &"")]
            ),
            "reihe opened · 5 source images"
        );
        assert_eq!(
            T::Geoeffnet.f(
                Sprache::De,
                &[("name", &"reihe"), ("n", &n), ("zusatz", &"")]
            ),
            "reihe geöffnet · 5 Quellbilder"
        );
    }

    #[test]
    fn engine_hinweise_englisch() {
        let en = |t: &str| fremdtext(Sprache::En, t);
        assert_eq!(
            en("Aufnahme 31 (IMG_0031.JPG): Ausrichtung nicht gesichert (Residuum-Grenze oder Mindestkorrelation verletzt, Korrelation 0,42); wie die vorige Aufnahme ausgerichtet"),
            "Shot 31 (IMG_0031.JPG): alignment not reliable (residual limit or minimum correlation violated, correlation 0.42); aligned like the previous shot"
        );
        assert_eq!(
            en("Aufnahme 7: Sprung gegenüber der vorigen Aufnahme (Grenze verletzt, Maßstab −31,0 %); nicht gestapelt"),
            "Shot 7: jump relative to the previous shot (limit violated, scale −31.0 %); not stacked"
        );
        assert_eq!(
            en("12 Aufnahmen zwischen 3 und 14: Lage über der Grenze der Reihe (Maßstab bis +33,5 %, starke Fokusatmung); gemessene Ausrichtung verwendet, hochskaliert"),
            "12 shots between 3 and 14: position beyond the limit of the series (scale up to +33.5 %, strong focus breathing); measured alignment used, upscaled"
        );
        assert_eq!(
            en("Aufnahme 4 (b.tif): Messung zur vorigen Aufnahme unsicher, gegen Aufnahme 2 gemessen (Korrelation 0,91)"),
            "Shot 4 (b.tif): measurement against the previous shot uncertain, measured against shot 2 (correlation 0.91)"
        );
        assert_eq!(
            en("In /x/y liegen keine unterstützten Bilder (JPEG, TIFF, PNG, RAW)"),
            "There are no supported images in /x/y (JPEG, TIFF, PNG, RAW)"
        );
        // Unbekanntes bleibt im Original, Deutsch bleibt immer.
        assert_eq!(en("Etwas ganz anderes"), "Etwas ganz anderes");
        let de = "Aufnahme 7: Grenze verletzt";
        assert_eq!(fremdtext(Sprache::De, de), de);
    }

    #[test]
    fn speichermeldung_englisch() {
        let t = "Speicherbudget prüfen: Die Methode Pyramide mit 12 Aufnahmen bei 8256 × 5504 px braucht etwa 6,9 GiB Arbeitsspeicher, eingeplant sind 5,9 GiB, frei sind gerade 20,0 GiB. Was tun: Es ist genug frei. Das Budget mit der Umgebungsvariable FOKUSSTAPEL_SPEICHER_MB=11700 erhöhen und neu rendern.";
        assert_eq!(
            fremdtext(Sprache::En, t),
            "Check the memory budget: The pyramid method with 12 shots at 8256 × 5504 px needs about 6.9 GiB of memory, the budget is 5.9 GiB, currently free: 20.0 GiB. What to do: Enough is free. Raise the budget with the environment variable FOKUSSTAPEL_SPEICHER_MB=11700 and render again."
        );
    }

    /// Die festen Teile jedes Musters, die aus der Engine stammen, stehen dort noch so
    /// im Quelltext. Ändert die Engine einen Text, schlägt dieser Test an, statt dass die
    /// Übersetzung still ins Leere läuft.
    #[test]
    fn muster_stehen_noch_in_den_quellen() {
        let quellen = [
            include_str!("../../fokus-stapler/src/pipeline.rs"),
            include_str!("../../fokus-stapler/src/pipeline/ausrichten.rs"),
            include_str!("../../fokus-stapler/src/pipeline/speicher.rs"),
            include_str!("../../fokus-stapler/src/pipeline/ausgerichtet.rs"),
            include_str!("../../fokus-stapler/src/roh.rs"),
            include_str!("../../fokus-stapler/src/geometrie/ecc.rs"),
            include_str!("../../fokus-stapler/src/lib.rs"),
            include_str!("../../studio-kern/src/sitzung.rs"),
            include_str!("../../studio-kern/src/lib.rs"),
            include_str!("vorlieben.rs"),
            include_str!("arbeiter.rs"),
            include_str!("retusche.rs"),
        ]
        .concat();
        // Fortsetzungszeilen in Rust-Texten (`\` am Zeilenende) wie der Compiler
        // zusammenziehen: Die Einrückung der Folgezeile fällt weg.
        let mut zusammen = String::new();
        for zeile in quellen.lines() {
            if let Some(vorne) = zusammen.strip_suffix('\\') {
                zusammen = format!("{vorne}{}", zeile.trim_start());
            } else {
                zusammen.push('\n');
                zusammen.push_str(zeile);
            }
        }
        for (de, _) in MUSTER {
            let teile = de
                .split("{?}")
                .flat_map(|t| t.split("{p}"))
                .flat_map(|t| t.split("{u}"))
                .flat_map(|t| t.split("{}"));
            for teil in teile.map(str::trim).filter(|t| t.len() > 3) {
                assert!(
                    zusammen.contains(teil),
                    "nicht mehr in den Quellen: „{teil}“"
                );
            }
        }
    }

    /// Neue Meldungen der Fehlersuche: ungleiche Bildmaße (Dateinamen bleiben, auch
    /// solche mit Komma oder Versionsnummer) und voller Datenträger.
    #[test]
    fn bildmasse_und_datentraeger_englisch() {
        let en = |t: &str| fremdtext(Sprache::En, t);
        assert_eq!(
            en("Eingabe prüfen: Unterschiedliche Bildmaße: f1,5.CR3 hat 4000 × 6000 px, v1.2,3_a.tif hat 6000 × 4000 px. Alle Aufnahmen einer Reihe brauchen dieselbe Größe und dieselbe Lage (hoch oder quer); abweichende Aufnahmen abhaken"),
            "Check the input: Different image sizes: f1,5.CR3 is 4000 × 6000 px, v1.2,3_a.tif is 6000 × 4000 px. All shots of a series need the same size and the same orientation (portrait or landscape); untick the differing shots"
        );
        assert_eq!(
            en("Datenträger voll (No space left on device (os error 28)). Was tun: Platz schaffen und neu rendern; die Arbeitsdateien eines Laufs brauchen etwa Aufnahmen × Breite × Höhe × 12 Byte."),
            "Disk full (No space left on device (os error 28)). What to do: free up space and render again; the working files of a run need about shots × width × height × 12 bytes."
        );
        // Die echte Meldung (Kern, über `fokus_stapler::datentraeger_voll`) passt.
        let voll =
            studio_kern::KernFehler::Datei(std::io::Error::from(std::io::ErrorKind::FileTooLarge))
                .to_string();
        assert!(
            en(&voll).starts_with("File too large for the disk ("),
            "{voll}"
        );
        // Negativkontrolle: Ein Pfad mit Komma zwischen Ziffern in einer nicht
        // übersetzten Lücke wird nicht zum Dezimalpunkt.
        assert_eq!(zahl_englisch("f1,5.CR3"), "f1,5.CR3");
        assert_eq!(zahl_englisch("2,5"), "2.5");
    }

    /// „Eingabe prüfen: …“ und „Speicherbudget prüfen: …“ werden nur übersetzt, wenn der
    /// Grund selbst bekannt ist; ein unbekannter Grund lässt die ganze Meldung im
    /// Original. Vorher entstand „Check the input: <deutscher Rest>“.
    #[test]
    fn unbekannter_grund_bleibt_ganz_im_original() {
        let en = |t: &str| fremdtext(Sprache::En, t);
        for t in [
            "Eingabe prüfen: Etwas ganz Unbekanntes",
            "Speicherbudget prüfen: Etwas ganz Unbekanntes",
            "Eingabe prüfen: Quellbild 3 kaputt, 2,5 MB",
        ] {
            assert_eq!(en(t), t);
        }
        assert_eq!(
            en("Eingabe prüfen: Keine Aufnahmen zum Ausrichten"),
            "Check the input: No shots to align"
        );
        assert_eq!(
            en("Eingabe prüfen: Quellbild 3 ist per EXIF gedreht, das Ergebnis stammt von einer älteren Version, die die Drehung nicht anwandte; Ergebnis neu rendern, dann ist Retusche aus dieser Quelle möglich"),
            "Check the input: Source image 3 is rotated by EXIF, the result comes from an older version that did not apply the rotation; render the result again, then retouching from this source is possible"
        );
        assert_eq!(
            en("Eingabe prüfen: RAW-Bild zu groß: 70000 × 8 px (höchstens 65535 px Kante und 400 Megapixel)"),
            "Check the input: RAW image too large: 70000 × 8 px (at most 65535 px edge and 400 megapixels)"
        );
        assert_eq!(
            en("Eingabe prüfen: Quellbild /a/b,1.tif wurde seit dem Rendern verändert; Retusche aus dieser Quelle gesperrt"),
            "Check the input: Source image /a/b,1.tif has changed since rendering; retouching from this source is locked"
        );
    }

    /// Ein Dateiname, der mit einem Umlaut beginnt, mitten in einer Meldung: Die Lücke
    /// endet an einer Zeichengrenze (vorher passte das Muster nicht, die Meldung blieb
    /// halb deutsch).
    #[test]
    fn luecke_mit_umlaut_am_anfang() {
        assert_eq!(
            fremdtext(Sprache::En, "Eingabe prüfen: Unterschiedliche Bildmaße: Ähre_002.jpg hat 4000 × 6000 px, Ähre_001.jpg hat 6000 × 4000 px. Alle Aufnahmen einer Reihe brauchen dieselbe Größe und dieselbe Lage (hoch oder quer); abweichende Aufnahmen abhaken"),
            "Check the input: Different image sizes: Ähre_002.jpg is 4000 × 6000 px, Ähre_001.jpg is 6000 × 4000 px. All shots of a series need the same size and the same orientation (portrait or landscape); untick the differing shots"
        );
    }

    /// Platzhalter werden in einem Durchgang gefüllt: Ein Ordnername mit `{n}` bleibt.
    #[test]
    fn platzhalter_im_eingesetzten_wert_bleiben() {
        assert_eq!(
            fuellen("{name} geöffnet · {n} Quellbilder", |k| match k {
                "name" => Some("serie{n}".into()),
                "n" => Some("5".into()),
                _ => None,
            }),
            "serie{n} geöffnet · 5 Quellbilder"
        );
        assert_eq!(fuellen("{a} {unbekannt} {", |_| None), "{a} {unbekannt} {");
        assert_eq!(
            fremdtext(Sprache::En, "Ordner /x/{1} nicht lesbar: kaputt"),
            "Folder /x/{1} not readable: kaputt"
        );
    }

    #[test]
    fn dezimalpunkt_nur_zwischen_ziffern() {
        assert_eq!(dezimalpunkt("−31,0 %, a, b 0,93"), "−31.0 %, a, b 0.93");
    }

    /// Nur Lücken, die eine Zahl sind, bekommen den Dezimalpunkt; Pfade und Dateinamen
    /// mit Komma zwischen Ziffern bleiben unverändert.
    #[test]
    fn pfade_und_dateinamen_bleiben() {
        for (ein, aus) in [
            ("−31,0", "−31.0"),
            ("+33,5", "+33.5"),
            ("0,42", "0.42"),
            ("6,9 GiB", "6.9 GiB"),
            ("12", "12"),
            ("/fotos/serie_1,5x", "/fotos/serie_1,5x"),
            ("31 (IMG_1,2.tif)", "31 (IMG_1,2.tif)"),
            ("1,5", "1.5"),
            ("1,5x", "1,5x"),
            ("1,", "1,"),
        ] {
            assert_eq!(zahl_englisch(ein), aus, "{ein}");
        }
        let en = |t: &str| fremdtext(Sprache::En, t);
        assert_eq!(
            en("In /fotos/serie_1,5x liegen keine unterstützten Bilder (JPEG, TIFF, PNG, RAW)"),
            "There are no supported images in /fotos/serie_1,5x (JPEG, TIFF, PNG, RAW)"
        );
        assert_eq!(en("/a/1,5 ist kein Ordner"), "/a/1,5 is not a folder");
        // Auch ein relativer Ordnername, der wie eine Zahl aussieht, bleibt ein Pfad.
        assert_eq!(en("1,5 ist kein Ordner"), "1,5 is not a folder");
        assert_eq!(
            en("Ordner 2,5 nicht lesbar: Keine Berechtigung"),
            "Folder 2,5 not readable: Keine Berechtigung"
        );
        assert_eq!(
            en("Aufnahme 4 (IMG_1,2.tif): Messung zur vorigen Aufnahme unsicher, gegen Aufnahme 2 gemessen (Korrelation 0,91)"),
            "Shot 4 (IMG_1,2.tif): measurement against the previous shot uncertain, measured against shot 2 (correlation 0.91)"
        );
    }
}
