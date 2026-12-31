//! Feeds of Sparkle, the updater that many Mac apps contain.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use url::Url;

use super::{Package, PackageProblem, Release, ReleaseError, text};
use crate::tr;
use crate::version::Version;

const ITEM: &str = "item";
const ENCLOSURE: &str = "enclosure";
/// Contains further enclosures that only fit certain older versions.
const DELTAS: &str = "sparkle:deltas";
const VERSION: &str = "sparkle:version";
const SHORT_VERSION: &str = "sparkle:shortVersionString";
const CHANNEL: &str = "sparkle:channel";
const MINIMUM_SYSTEM: &str = "sparkle:minimumSystemVersion";
const SYSTEM: &str = "sparkle:os";
const NOTES_LINK: &str = "sparkle:releaseNotesLink";
const DESCRIPTION: &str = "description";

#[derive(Debug, Default)]
struct Item {
    /// The same number as `CFBundleVersion` of the app.
    build: Option<String>,
    version: Option<String>,
    /// Only previews and the like belong to a channel.
    channel: Option<String>,
    minimum_system: Option<String>,
    system: Option<String>,
    url: Option<String>,
    /// The address of a page with the notes.
    notes_link: Option<String>,
    /// The notes themselves.
    description: String,
}

/// What a feed says about the changes in a version.
pub(super) struct Notes {
    pub text: Option<String>,
    /// Can be relative to the feed.
    pub page: Option<String>,
}

impl Item {
    fn field(&mut self, name: &str) -> Option<&mut Option<String>> {
        match name {
            VERSION => Some(&mut self.build),
            SHORT_VERSION => Some(&mut self.version),
            CHANNEL => Some(&mut self.channel),
            MINIMUM_SYSTEM => Some(&mut self.minimum_system),
            SYSTEM => Some(&mut self.system),
            NOTES_LINK => Some(&mut self.notes_link),
            "url" => Some(&mut self.url),
            _ => None,
        }
    }

    fn fits(&self, system: &str) -> bool {
        let minimum = self.minimum_system.as_deref().and_then(Version::parse);
        self.channel.is_none()
            && self
                .system
                .as_deref()
                .is_none_or(|name| name.eq_ignore_ascii_case("macos"))
            && minimum.is_none_or(|minimum| Some(minimum) <= Version::parse(system))
    }

    /// Sparkle orders by build number as well.
    fn order(&self) -> Option<Version> {
        let text = self.build.as_deref().or(self.version.as_deref())?;
        Version::parse(text)
    }
}

pub(super) fn parse(xml: &str, address: &str, system: &str) -> Result<Release, ReleaseError> {
    let (_, newest) = items(xml)?
        .into_iter()
        .filter(|item| item.fits(system))
        .filter_map(|item| Some((item.order()?, item)))
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .ok_or(ReleaseError::NoRelease)?;
    let version = newest.version.or_else(|| newest.build.clone());
    // Addresses can be relative to the feed.
    let url = newest
        .url
        .and_then(|url| Url::parse(address).ok()?.join(&url).ok());
    Ok(Release {
        version: version.ok_or(ReleaseError::NoRelease)?,
        build: newest.build,
        package: url.ok_or(PackageProblem::Missing).map(|url| Package {
            url: url.into(),
            checksum: None,
        }),
    })
}

pub(super) fn notes(xml: &str, version: &str) -> Result<Option<Notes>, ReleaseError> {
    let Some(wanted) = Version::parse(version) else {
        return Ok(None);
    };
    let is_wanted = |text: &Option<String>| {
        let version = text.as_deref().and_then(Version::parse);
        version.as_ref() == Some(&wanted)
    };
    let item = items(xml)?
        .into_iter()
        .find(|item| is_wanted(&item.version) || is_wanted(&item.build));
    Ok(item.map(|item| Notes {
        text: Some(item.description).filter(|text| !text.trim().is_empty()),
        page: item.notes_link,
    }))
}

fn items(xml: &str) -> Result<Vec<Item>, ReleaseError> {
    let mut reader = Reader::from_str(xml);
    let mut items = Vec::new();
    let mut current: Option<Item> = None;
    // The element whose text is being read.
    let mut open = String::new();
    let mut is_in_deltas = false;
    let mut has_root = false;
    loop {
        match reader.read_event().map_err(invalid)? {
            Event::Start(tag) => {
                has_root = true;
                open = tag.name().as_ref().to_owned();
                match open.as_str() {
                    ITEM => current = Some(Item::default()),
                    DELTAS => is_in_deltas = true,
                    ENCLOSURE if !is_in_deltas => read_enclosure(&tag, current.as_mut())?,
                    _ => {}
                }
            }
            Event::Empty(tag) if tag.name().as_ref() == ENCLOSURE && !is_in_deltas => {
                read_enclosure(&tag, current.as_mut())?;
            }
            Event::Text(text) => add_text(current.as_mut(), &open, &text),
            Event::CData(text) => add_text(current.as_mut(), &open, &text),
            // Escaped HTML consists of many of these.
            Event::GeneralRef(name) if open == DESCRIPTION => {
                if let (Some(item), Some(text)) = (&mut current, text::entity(&name)) {
                    item.description.push_str(&text);
                }
            }
            Event::End(tag) => {
                open.clear();
                match tag.name().as_ref() {
                    ITEM => items.extend(current.take()),
                    DELTAS => is_in_deltas = false,
                    _ => {}
                }
            }
            Event::Eof if has_root => return Ok(items),
            Event::Eof => {
                return Err(ReleaseError::InvalidResponse(tr!(
                    "this is not a feed",
                    "das ist kein Feed"
                )));
            }
            _ => {}
        }
    }
}

/// Older feeds describe the version in attributes instead of elements.
fn read_enclosure(tag: &BytesStart<'_>, item: Option<&mut Item>) -> Result<(), ReleaseError> {
    let Some(item) = item else {
        return Ok(());
    };
    for name in [VERSION, SHORT_VERSION, SYSTEM, "url"] {
        if let Some(attribute) = tag.try_get_attribute(name).map_err(invalid)?
            && let Some(field) = item.field(name)
        {
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(invalid)?;
            field.get_or_insert_with(|| value.trim().to_owned());
        }
    }
    Ok(())
}

fn add_text(item: Option<&mut Item>, element: &str, text: &str) {
    if element == DESCRIPTION {
        if let Some(item) = item {
            item.description.push_str(text);
        }
        return;
    }
    let text = text.trim();
    if !text.is_empty()
        && element != "url"
        && let Some(field) = item.and_then(|item| item.field(element))
    {
        *field = Some(text.to_owned());
    }
}

fn invalid(error: impl ToString) -> ReleaseError {
    ReleaseError::InvalidResponse(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDRESS: &str = "https://x.example/updates/appcast.xml";

    fn newest(items: &str, system: &str) -> Result<Release, ReleaseError> {
        let xml = format!(
            r#"<?xml version="1.0"?><rss xmlns:sparkle="x"><channel><title>Demo</title>{items}</channel></rss>"#
        );
        parse(&xml, ADDRESS, system)
    }

    #[test]
    fn versions_in_attributes_are_read_in_any_order() {
        let release = newest(
            r#"<item><enclosure url="https://x.example/9.zip" sparkle:version="3.9.1"/></item>
               <item><enclosure url="https://x.example/11.zip?a=1&amp;b=2" sparkle:version="3.11"></enclosure></item>
               <item><enclosure url="https://x.example/10.zip" sparkle:version="3.10"/></item>"#,
            "27.3",
        )
        .unwrap();
        assert_eq!(release.version, "3.11");
        assert_eq!(
            release.package.unwrap().url,
            "https://x.example/11.zip?a=1&b=2"
        );
    }

    #[test]
    fn elements_are_read_and_deltas_are_ignored() {
        let release = newest(
            r#"<item><sparkle:version>4190</sparkle:version>
               <sparkle:shortVersionString> 2.0 </sparkle:shortVersionString>
               <sparkle:deltas><enclosure url="old.delta" sparkle:version="1"/></sparkle:deltas>
               <enclosure url="../Demo.dmg"/></item>"#,
            "27.3",
        )
        .unwrap();
        assert_eq!(release.version, "2.0");
        assert_eq!(release.build.as_deref(), Some("4190"));
        assert_eq!(release.package.unwrap().url, "https://x.example/Demo.dmg");
    }

    #[test]
    fn previews_other_systems_and_too_new_versions_are_left_out() {
        let items = r#"
            <item><sparkle:version>1</sparkle:version><enclosure url="1.zip"/></item>
            <item><sparkle:version>2</sparkle:version><enclosure url="2.zip"/>
              <sparkle:minimumSystemVersion>27.0</sparkle:minimumSystemVersion></item>
            <item><sparkle:version>3</sparkle:version><enclosure url="3.exe" sparkle:os="windows"/></item>
            <item><sparkle:version>4</sparkle:version><enclosure url="4.zip"/>
              <sparkle:channel>beta</sparkle:channel></item>"#;
        assert_eq!(newest(items, "27.3").unwrap().version, "2");
        assert_eq!(newest(items, "26.5").unwrap().version, "1");
    }

    #[test]
    fn answers_without_a_release_are_errors() {
        assert!(matches!(newest("", "27.3"), Err(ReleaseError::NoRelease)));
        for text in ["", "not found", "<a></b>"] {
            assert!(
                matches!(
                    parse(text, ADDRESS, "27.3"),
                    Err(ReleaseError::InvalidResponse(_))
                ),
                "{text}"
            );
        }
        let only_news = newest("<item><sparkle:version>5</sparkle:version></item>", "27.3");
        assert_eq!(only_news.unwrap().package, Err(PackageProblem::Missing));
    }
}
