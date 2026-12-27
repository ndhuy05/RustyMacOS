//! Settings, kept in a file that can be edited by hand. A wrong value falls back alone.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Apps kept in the Dock, by their Windows app id or the path of their program.
    pub pins: Vec<String>,
    pub dock_size: f32,
    pub magnify: bool,
    pub autohide: bool,
    /// The Windows key opens Spotlight, Alt+Tab and Win+Tab are ours.
    pub keys: bool,
    /// The glass bends what is really behind it. Leaves the Dock and all panels out of screenshots.
    pub live_glass: bool,
    /// How solid that glass is: 0 is clear, 0.5 as on a Mac, 1 almost solid.
    pub glass: f32,
    /// Whether the pins of the Windows taskbar have been taken over already.
    pub imported: bool,
}

/// Nothing in such a file can be used.
pub fn broken(text: &str) -> bool {
    text.parse::<toml::Table>().is_err()
}

impl Default for Config {
    fn default() -> Self {
        Config { pins: vec![], dock_size: 48.0, magnify: true, autohide: false, keys: true, live_glass: true, glass: 0.5, imported: false }
    }
}

impl Config {
    pub fn read(text: &str) -> Config {
        let table: toml::Table = text.parse().unwrap_or_default();
        let mut c = Config::default();
        // One value at a time, so that a mistake in one does not lose the others.
        for (k, v) in table {
            let one = toml::Table::from_iter([(k.clone(), v)]);
            let Ok(got) = one.try_into::<Config>() else { continue };
            match k.as_str() {
                "pins" => c.pins = got.pins,
                "dock_size" if got.dock_size.is_finite() => c.dock_size = got.dock_size.clamp(32.0, 96.0),
                "magnify" => c.magnify = got.magnify,
                "autohide" => c.autohide = got.autohide,
                "keys" => c.keys = got.keys,
                "live_glass" => c.live_glass = got.live_glass,
                "glass" if got.glass.is_finite() => c.glass = got.glass.clamp(0.0, 1.0),
                "imported" => c.imported = got.imported,
                _ => {}
            }
        }
        c
    }
    /// Pin an app between two others of the Dock. Either may be something that is not pinned, and
    /// there may be pins the Dock does not show.
    pub fn pin(&mut self, id: &str, before: &str, after: &str) {
        self.pins.retain(|p| p != id);
        let at = |id: &str| self.pins.iter().position(|p| p == id);
        let i = at(after).or(at(before).map(|i| i + 1)).unwrap_or(self.pins.len());
        self.pins.insert(i, id.into());
    }
    pub fn write(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::Config;
    #[test]
    fn round_trip() {
        let c = Config { pins: vec!["a!b".into(), r"C:\x y\z.exe".into()], dock_size: 64.0, magnify: false, autohide: true, keys: false, live_glass: false, glass: 0.25, imported: true };
        assert_eq!(Config::read(&c.write()), c);
    }
    #[test]
    fn one_mistake_stays_one() {
        let c = Config::read("dock_size = \"big\"\nmagnify = false\nautohide = 3\nnonsense = 1");
        assert_eq!(c, Config { magnify: false, ..Config::default() });
        assert_eq!(Config::read("dock_size = 9000.0").dock_size, 96.0);
        assert_eq!(["glass = 7.0", "glass = -1.0", "glass = nan", "glass = \"clear\""].map(|t| Config::read(t).glass), [1.0, 0.0, 0.5, 0.5]);
        assert_eq!(Config::read("not toml at all ]["), Config::default());
    }
    #[test]
    fn pins_the_dock_does_not_show_keep_their_places() {
        let mut c = Config { pins: ["a", "gone", "b", "c"].map(String::from).to_vec(), ..Config::default() };
        c.pin("c", "a", "b");
        assert_eq!(c.pins, ["a", "gone", "c", "b"]);
        c.pin("new", "b", "not pinned");
        assert_eq!(c.pins, ["a", "gone", "c", "b", "new"]);
        c.pin("a", "launchpad", "nothing");
        assert_eq!(c.pins, ["gone", "c", "b", "new", "a"]);
    }
    #[test]
    fn knows_a_file_it_cannot_read() {
        assert!(super::broken("magnify = tru"));
        assert!(!super::broken("dock_size = \"big\""));
        assert!(!super::broken(""));
    }
}
