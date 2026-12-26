//! What the shell's own keys do. Fed by a keyboard hook, one key at a time.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Win,
    Alt,
    Shift,
    Ctrl,
    Tab,
    Grave,
    Esc,
    Enter,
    Left,
    Right,
    Up,
    Down,
    S,
    Print,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Spotlight,
    /// The next app, or the one before.
    Switch(i32),
    /// The next window of the same app.
    Sibling,
    /// Alt was let go.
    Commit,
    Cancel,
    Overview,
    /// Windows is about to take a picture of the screen.
    Snap,
    /// A key for the open menu.
    Menu(Key),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Out {
    /// Nobody else gets to see this key.
    pub swallow: bool,
    /// Press something harmless first, so that Windows does not take Win or Alt for a key that was
    /// pressed on its own.
    pub mask: bool,
    pub act: Option<Do>,
}

#[derive(Default)]
pub struct Keys {
    win: bool,
    /// No other key since Win went down.
    lone: bool,
    alt: bool,
    shift: bool,
    switching: bool,
    /// Enter has not been let go since it was pressed.
    enter: bool,
    /// Keys whose press was swallowed: their release has to go the same way.
    taken: Vec<u32>,
}

impl Keys {
    /// `menu`: a menu is open and wants the keyboard.
    pub fn feed(&mut self, code: u32, key: Key, down: bool, menu: bool) -> Out {
        if !down {
            let swallow = self.taken.contains(&code);
            self.taken.retain(|t| *t != code);
            return Out { swallow, ..self.up(key) };
        }
        let held = key == Key::Enter && self.enter;
        let mut out = self.down(key, menu);
        // Held down, it goes on being ours, even when the menu it was for has closed.
        if self.taken.contains(&code) {
            out.swallow = true;
        } else if out.swallow && !held {
            self.taken.push(code);
        }
        out
    }
    fn down(&mut self, key: Key, menu: bool) -> Out {
        let take = |act| Out { swallow: true, mask: false, act: Some(act) };
        match key {
            Key::Win => {
                self.lone = !self.win || self.lone;
                self.win = true;
                return Out::default();
            }
            Key::Alt => self.alt = true,
            Key::Shift => self.shift = true,
            _ => {}
        }
        let lone = std::mem::take(&mut self.lone);
        let again = key == Key::Enter && std::mem::replace(&mut self.enter, true);
        if key == Key::Print || key == Key::S && self.win && self.shift {
            return Out { act: Some(Do::Snap), ..Out::default() };
        }
        if self.switching {
            return match key {
                Key::Tab => take(Do::Switch(if self.shift { -1 } else { 1 })),
                Key::Right => take(Do::Switch(1)),
                Key::Left => take(Do::Switch(-1)),
                Key::Esc => {
                    self.switching = false;
                    take(Do::Cancel)
                }
                _ => Out::default(),
            };
        }
        // It may have opened a question such as "Shut down?", and must not answer that as well.
        if menu && again {
            return Out { swallow: true, ..Out::default() };
        }
        if menu && matches!(key, Key::Esc | Key::Enter | Key::Left | Key::Right | Key::Up | Key::Down) {
            return take(Do::Menu(key));
        }
        match key {
            Key::Tab if self.alt => {
                self.switching = true;
                take(Do::Switch(if self.shift { -1 } else { 1 }))
            }
            Key::Grave if self.alt => take(Do::Sibling),
            // Start opens on a Win that saw no other key, and this one it never sees.
            Key::Tab if self.win => Out { mask: lone, ..take(Do::Overview) },
            _ => Out::default(),
        }
    }
    fn up(&mut self, key: Key) -> Out {
        match key {
            Key::Win => {
                self.win = false;
                let lone = std::mem::take(&mut self.lone);
                Out { mask: lone, act: lone.then_some(Do::Spotlight), swallow: false }
            }
            Key::Alt => {
                self.alt = false;
                let was = std::mem::take(&mut self.switching);
                Out { mask: was, act: was.then_some(Do::Commit), swallow: false }
            }
            Key::Shift => {
                self.shift = false;
                Out::default()
            }
            Key::Enter => {
                self.enter = false;
                Out::default()
            }
            _ => Out::default(),
        }
    }
    /// What is really held, since releases disappear behind the lock screen. Returns `true` when an
    /// open switcher has to be put away.
    pub fn sync(&mut self, win: bool, alt: bool, shift: bool) -> bool {
        self.win &= win;
        self.lone &= win;
        self.alt &= alt;
        self.shift &= shift;
        let lost = self.switching && !self.alt;
        self.switching &= self.alt;
        lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(k: &mut Keys, keys: &[(Key, bool)]) -> Vec<Out> {
        keys.iter().map(|(key, down)| k.feed(*key as u32, *key, *down, false)).collect()
    }
    #[test]
    fn win_alone_opens_spotlight() {
        let o = run(&mut Keys::default(), &[(Key::Win, true), (Key::Win, true), (Key::Win, false)]);
        assert_eq!(o[2], Out { mask: true, act: Some(Do::Spotlight), swallow: false });
        assert!(!o[0].swallow, "Win+E and the others have to keep working");
    }
    #[test]
    fn win_with_another_key_is_left_alone() {
        let o = run(&mut Keys::default(), &[(Key::Win, true), (Key::Other, true), (Key::Other, false), (Key::Win, false)]);
        assert!(o.iter().all(|o| *o == Out::default()));
    }
    #[test]
    fn a_screenshot_is_announced_and_still_taken() {
        let snap = Out { act: Some(Do::Snap), ..Out::default() };
        assert_eq!(run(&mut Keys::default(), &[(Key::Win, true), (Key::Shift, true), (Key::S, true)])[2], snap);
        assert_eq!(run(&mut Keys::default(), &[(Key::Print, true)])[0], snap);
        assert_eq!(run(&mut Keys::default(), &[(Key::Alt, true), (Key::Print, true)])[1], snap);
        let o = run(&mut Keys::default(), &[(Key::S, true), (Key::S, false), (Key::Shift, true), (Key::S, true), (Key::Shift, false), (Key::Win, true), (Key::S, true)]);
        assert!(o.iter().all(|o| *o == Out::default()), "writing an s, and Win+S");
    }
    #[test]
    fn switching() {
        let mut k = Keys::default();
        let o = run(&mut k, &[(Key::Alt, true), (Key::Tab, true), (Key::Tab, false), (Key::Shift, true), (Key::Tab, true), (Key::Tab, false), (Key::Alt, false), (Key::Tab, true)]);
        assert_eq!(o[1].act, Some(Do::Switch(1)));
        assert!(o[1].swallow && o[2].swallow);
        assert_eq!(o[4].act, Some(Do::Switch(-1)));
        assert_eq!(o[6], Out { mask: true, act: Some(Do::Commit), swallow: false });
        assert_eq!(o[7], Out::default());
    }
    #[test]
    fn a_menu_gets_arrows_only_while_it_is_open() {
        let mut k = Keys::default();
        assert_eq!(k.feed(1, Key::Down, true, true).act, Some(Do::Menu(Key::Down)));
        assert!(k.feed(1, Key::Down, false, false).swallow, "the release goes where the press went");
        assert_eq!(k.feed(1, Key::Down, true, false), Out::default());
    }
    #[test]
    fn releases_lost_behind_the_lock_screen() {
        let mut k = Keys::default();
        run(&mut k, &[(Key::Win, true), (Key::Other, true)]);
        k.sync(false, false, false);
        assert_eq!(run(&mut k, &[(Key::Tab, true)])[0], Out::default());
        run(&mut k, &[(Key::Alt, true), (Key::Tab, true)]);
        assert!(k.sync(false, false, false));
        assert!(!k.sync(false, false, false));
    }
    #[test]
    fn an_enter_held_down_does_not_answer_the_question_it_opened() {
        let mut k = Keys::default();
        assert_eq!(k.feed(13, Key::Enter, true, false), Out::default(), "picked in Spotlight");
        assert_eq!(k.feed(13, Key::Enter, true, true), Out { swallow: true, ..Out::default() });
        assert!(!k.feed(13, Key::Enter, false, true).swallow, "the program that saw the press has to see the release");
        assert_eq!(k.feed(13, Key::Enter, true, true).act, Some(Do::Menu(Key::Enter)), "picked in a menu");
        assert_eq!(k.feed(13, Key::Enter, true, true), Out { swallow: true, ..Out::default() });
    }
    #[test]
    fn a_key_taken_once_stays_taken_until_it_is_let_go() {
        let mut k = Keys::default();
        assert!(k.feed(13, Key::Enter, true, true).swallow);
        assert!(k.feed(13, Key::Enter, true, false).swallow, "held down after the menu has closed");
        assert!(k.feed(13, Key::Enter, false, false).swallow);
        assert_eq!(k.feed(13, Key::Enter, true, false), Out::default());
        assert_eq!(k.feed(13, Key::Enter, false, false), Out::default());
    }
}
