# YaUMM

**Y**et **a**nother **U**pdate **M**anager for **m**acOS. YaUMM shows which software on your Mac is outdated, downloads updates straight from the publisher, verifies them and installs them after asking you.

![List of available updates](docs/updates.png)

It is a native app written in Rust, with a window and a command line interface. A click on an app shows its details: what it is, what is new in the latest version, who signed it, where its updates come from and which old versions can be restored. YaUMM speaks English and German and follows the language and appearance of your system unless you choose otherwise.

## What YaUMM updates

| Source | Check | Download | Install |
|---|---|---|---|
| Apps listed in the Homebrew catalog | yes | yes | yes, with a backup |
| Microsoft 365 | yes | yes | opens the macOS installer |
| Homebrew | yes | apps only | through Homebrew |
| SDKMAN (Java, Maven, Gradle …) | yes | yes | through SDKMAN |
| GOG games | yes | with a GOG account | opens the macOS installer |
| JetBrains Toolbox | yes | yes | opens Toolbox |
| App Store | yes | no | opens the App Store |
| Your own sources (GitHub, Sparkle) | yes | yes | yes, with a backup |

You do **not** need Homebrew, SDKMAN or GOG. YaUMM leaves out what is not there. The Homebrew catalog serves as a source of version numbers even without Homebrew.

### Your own sources

If YaUMM finds no source for an app, or you prefer another one, you can assign it: choose the app under *All software* and click *Change source …* in its details. Enter a GitHub project (`owner/project`) or the address of a Sparkle feed. The source is only saved if it answers.

This works for apps that no other program manages, so not for apps from the App Store, Homebrew, JetBrains Toolbox, Microsoft or GOG. YaUMM ignores previews and versions that need a newer macOS (Sparkle), and it never guesses if a release has several packages for your Mac.

YaUMM keeps itself up to date the same way. Since it is not notarized, macOS may ask you to allow it again after an update, as after the first installation.

## Installation

1. Download `YaUMM-<version>.dmg` from the [releases page](https://github.com/sandschm/YaUMM/releases) and drag YaUMM into your Applications folder.
2. Open YaUMM. macOS blocks the first start, because the app is not notarized by Apple.
3. Go to *System Settings → Privacy & Security* and click *Open Anyway*.

YaUMM needs macOS 14 or later. When it replaces an app for the first time, macOS asks for the *App Management* permission.

## Safety

- Downloads only use HTTPS. Checksums are verified wherever they are published.
- A new app must be signed by the same publisher as the installed one. Otherwise it is rejected.
- For your own sources, an app without a publisher's signature is only installed if GitHub publishes a checksum. This shows that the file arrived unchanged, not that the project is trustworthy, so only assign sources that you trust.
- The old and the new version trade places in a single step. The old one is kept as a backup and can be restored.
- New major versions are never preselected, because they may require a new license.
- YaUMM never asks for your Mac password. For GOG it only stores a token in the keychain.

To find current versions, YaUMM asks Homebrew, Apple, SDKMAN, GOG, GitHub (for YaUMM itself) and the sources that you assign. Apple receives the identifiers of the App Store apps you have installed, GOG the numbers of your installed games. When you open the details of an app, YaUMM loads its release notes from GitHub, the App Store or the publisher's update feed.

## Command line

```bash
alias yaumm=/Applications/YaUMM.app/Contents/MacOS/yaumm
yaumm check              # shows available updates, changes nothing
yaumm download VLC       # downloads and verifies, does not install
yaumm install VLC        # installs after asking you
yaumm restore VLC        # brings back the previous version
yaumm source set qBittorrent qbittorrent/qBittorrent   # assigns a source
yaumm source             # lists the sources that you assigned
yaumm source remove qBittorrent
```

## Building it yourself

You need [Rust](https://rustup.rs) and Apple's Command Line Tools.

```bash
cargo test --workspace   # tests
cargo run -p yaumm       # start the app
packaging/bundle.sh      # YaUMM.app and disk image in dist/
```

`crates/yaumm-core` contains the domain logic, `crates/yaumm` the window and the command line. A new update source is a new implementation of `AppSource` or `PackageSource`. Texts are written in both languages right where they are used, with the `tr!` macro.

## Notes

- GOG's interface is unofficial and may change at any time.
- YaUMM is not affiliated with Homebrew, SDKMAN, GOG, JetBrains, Microsoft or Apple.

## License

YaUMM is available under the [MIT license](LICENSE). The licenses of the libraries it uses ship with the app, see *Help → Licenses*.

Developed by Sandro Schmidt and Claude (Anthropic).
