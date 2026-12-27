//! Everything a click, a key or a menu can ask for.
use crate::sys::status::Media;
use crate::sys::wins::Place;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Restart,
    ShutDown,
    LogOut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Magnify,
    Autohide,
    Bigger,
    Smaller,
    Login,
}

/// The menus there are. Those of the menu bar come first, in their order there.
#[derive(Clone, Debug, PartialEq)]
pub enum Which {
    Logo,
    App,
    File,
    Edit,
    View,
    Go,
    Window,
    Help,
    Battery,
    Wifi,
    /// Of an icon in the Dock.
    Dock(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Nothing,
    Menu(Which),
    Extra(usize),
    Spotlight,
    Launchpad,
    Control,
    Notes,
    Overview,
    About,
    /// A file, address or settings page.
    Open(String),
    Reveal(String),
    Launch(String),
    /// What a click in the Dock does.
    Dock(String),
    Focus(isize),
    Close(isize),
    Minimize(isize),
    Zoom(isize),
    Place(isize, Place),
    Hide(String),
    HideOthers(String),
    ShowAll,
    QuitApp(String),
    /// Stops the program at once. It cannot ask to save.
    End(String),
    /// Keys for the program in front.
    Press(&'static [u16]),
    Pin(String, bool),
    Set(Setting),
    Lock,
    Sleep,
    /// Asks first.
    Ask(Power),
    Power(Power),
    EmptyTrash,
    Volume,
    Brightness,
    /// How solid the glass is.
    Glass,
    Wifi,
    Bluetooth,
    Dark,
    Media(Media),
    /// A line of the results.
    Pick(usize),
    Dismiss(Option<u32>),
    Cancel,
    Quit,
}
