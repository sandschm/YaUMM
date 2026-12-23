# YaUMM

**Y**et **a**nother **U**pdate **M**anager for **m**acOS. YaUMM zeigt, welche Programme auf dem Mac veraltet sind, lädt die Updates direkt beim Hersteller, prüft sie und installiert sie nach Rückfrage.

*A native macOS app, written in Rust, that checks, downloads, verifies and installs updates from many sources. The user interface is in German.*

![Liste der verfügbaren Updates](docs/updates.png)

## Was YaUMM aktualisiert

| Quelle | Prüfen | Herunterladen | Installieren |
|---|---|---|---|
| Apps, die im Homebrew-Katalog stehen | ja | ja | ja, mit Backup |
| Microsoft 365 | ja | ja | öffnet den Installer von macOS |
| Homebrew | ja | nur Apps | über Homebrew |
| SDKMAN (Java, Maven, Gradle …) | ja | ja | über SDKMAN |
| GOG-Spiele | ja | mit GOG-Konto | öffnet den Installer von macOS |
| JetBrains Toolbox | ja | ja | öffnet die Toolbox |
| App Store | ja | nein | öffnet den App Store |

Homebrew, SDKMAN und GOG müssen **nicht** installiert sein. Was fehlt, blendet YaUMM aus. Der Homebrew-Katalog dient auch ohne Homebrew als Versionsquelle.

## Installation

1. `YaUMM-<Version>.dmg` von der [Release-Seite](https://github.com/sandschm/YaUMM/releases) laden und YaUMM in den Programme-Ordner ziehen.
2. YaUMM öffnen. macOS blockiert den ersten Start, weil die App nicht von Apple beglaubigt ist.
3. Unter *Systemeinstellungen → Datenschutz & Sicherheit* auf *Dennoch öffnen* klicken.

YaUMM braucht mindestens macOS 14. Beim ersten Ersetzen einer App fragt macOS nach der Freigabe *App-Verwaltung*.

## Sicherheit

- Downloads laufen nur über HTTPS. Prüfsummen werden geprüft, wo es welche gibt.
- Eine neue App muss vom selben Hersteller signiert sein wie die installierte. Sonst wird sie abgelehnt.
- Alte und neue Version tauschen in einem einzigen Schritt die Plätze. Die alte bleibt als Backup und lässt sich zurückholen.
- Neue Hauptversionen sind nie vorausgewählt, weil sie eine neue Lizenz kosten können.
- YaUMM fragt nie nach dem Mac-Passwort. Von GOG speichert es nur ein Token im Schlüsselbund.

Zum Prüfen fragt YaUMM Homebrew, Apple, SDKMAN und GOG nach aktuellen Versionen. Apple erfährt dabei die Kennungen der installierten App-Store-Apps, GOG die Nummern der installierten Spiele.

## Kommandozeile

```bash
alias yaumm=/Applications/YaUMM.app/Contents/MacOS/yaumm
yaumm check              # zeigt verfügbare Updates, verändert nichts
yaumm download VLC       # lädt und prüft, installiert nicht
yaumm install VLC        # installiert nach Rückfrage
yaumm restore VLC        # holt die vorige Version zurück
```

## Selbst bauen

Nötig sind [Rust](https://rustup.rs) und die Command Line Tools von Apple.

```bash
cargo test --workspace   # Tests
cargo run -p yaumm       # App starten
packaging/bundle.sh      # YaUMM.app und DMG in dist/
```

`crates/yaumm-core` enthält die Fachlogik, `crates/yaumm` Fenster und Kommandozeile. Eine neue Update-Quelle ist eine neue Implementierung von `AppSource` oder `PackageSource`.

## Hinweise

- Die Schnittstelle von GOG ist inoffiziell und kann sich jederzeit ändern.
- YaUMM steht in keiner Verbindung zu Homebrew, SDKMAN, GOG, JetBrains, Microsoft oder Apple.

## Lizenz

YaUMM steht unter der [MIT-Lizenz](LICENSE). Die Lizenzen der verwendeten Bibliotheken liegen der App bei, siehe *Hilfe → Lizenzen*.

Entwickelt von Sandro Schmidt und Claude (Anthropic).
