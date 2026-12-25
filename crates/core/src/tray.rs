//! Icons that programs put into the notification area. They arrive as a block of bytes whose layout
//! is the 32-bit NOTIFYICONDATAW behind a header of two numbers, whatever the program is made for.

/// Marks a message from `Shell_NotifyIcon`.
const MAGIC: u32 = 0x3475_3423;
const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const VERSION: u32 = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    pub window: u32,
    pub id: u32,
    pub guid: [u8; 16],
    pub callback: u32,
    /// Handle of the picture; belongs to the program.
    pub icon: u32,
    pub tip: String,
    pub hidden: bool,
    pub version: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Nothing,
    /// The picture has to be fetched again, too.
    Picture(usize),
    Other,
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}
fn text_at(b: &[u8], at: usize, chars: usize) -> String {
    let end = (at + chars * 2).min(b.len());
    let units: Vec<u16> = b.get(at..end).unwrap_or(&[]).as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&units)
}

/// Apply one message to the list. Any bytes will do; those that make no sense change nothing.
pub fn apply(list: &mut Vec<Icon>, b: &[u8]) -> Change {
    read(list, b).unwrap_or(Change::Nothing)
}

fn read(list: &mut Vec<Icon>, b: &[u8]) -> Option<Change> {
    if u32_at(b, 0)? != MAGIC {
        return None;
    }
    let (what, window, id, flags) = (u32_at(b, 4)?, u32_at(b, 12)?, u32_at(b, 16)?, u32_at(b, 20)?);
    let has = |bit: u32| flags & bit != 0;
    let guid: [u8; 16] = has(0x20).then(|| b.get(944..960)).flatten().map_or([0; 16], |g| g.try_into().unwrap());
    let same = |i: &Icon| if guid != [0; 16] { i.guid == guid } else { i.window == window && i.id == id };
    let at = list.iter().position(same);
    match (what, at) {
        (DELETE, Some(i)) => {
            list.remove(i);
            Some(Change::Other)
        }
        (VERSION, Some(i)) => {
            list[i].version = u32_at(b, 808)?;
            Some(Change::Nothing)
        }
        // A program that believes its icon to be there still, after we have missed the beginning.
        (ADD | MODIFY, _) => {
            let i = at.unwrap_or_else(|| {
                list.push(Icon { window, id, guid, ..Icon::default() });
                list.len() - 1
            });
            let e = &mut list[i];
            (e.window, e.id) = (window, id);
            if has(1) {
                e.callback = u32_at(b, 24)?;
            }
            if has(4) {
                e.tip = text_at(b, 32, 128);
            }
            if has(8) && u32_at(b, 292)? & 1 != 0 {
                e.hidden = u32_at(b, 288)? & 1 != 0;
            }
            if has(2) {
                e.icon = u32_at(b, 28)?;
                return Some(Change::Picture(i));
            }
            Some(if at.is_some() { Change::Other } else { Change::Picture(i) })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn msg(what: u32, window: u32, id: u32, flags: u32) -> Vec<u8> {
        let mut b = vec![0; 964];
        for (at, v) in [(0, MAGIC), (4, what), (8, 956), (12, window), (16, id), (20, flags), (24, 0x8001), (28, 77)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (i, c) in "Hi ☕".encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&c.to_le_bytes());
        }
        b
    }
    #[test]
    fn from_the_first_to_the_last_message() {
        let mut l = vec![];
        assert_eq!(apply(&mut l, &msg(ADD, 5, 1, 7)), Change::Picture(0));
        assert_eq!((l[0].callback, l[0].icon, l[0].tip.as_str()), (0x8001, 77, "Hi ☕"));
        let mut v = msg(VERSION, 5, 1, 0);
        v[808] = 4;
        assert_eq!(apply(&mut l, &v), Change::Nothing);
        assert_eq!(l[0].version, 4);
        assert_eq!(apply(&mut l, &msg(MODIFY, 5, 1, 4)), Change::Other);
        let mut h = msg(MODIFY, 5, 1, 8);
        (h[288], h[292]) = (1, 1);
        apply(&mut l, &h);
        assert!(l[0].hidden);
        apply(&mut l, &msg(DELETE, 5, 2, 0));
        assert_eq!(l.len(), 1);
        apply(&mut l, &msg(DELETE, 5, 1, 0));
        assert!(l.is_empty());
    }
    #[test]
    fn known_by_guid_when_there_is_one() {
        let mut l = vec![];
        let with = |what, window| {
            let mut m = msg(what, window, 0, 0x27);
            m[944] = 9;
            m
        };
        apply(&mut l, &with(ADD, 5));
        apply(&mut l, &with(ADD, 6));
        assert_eq!((l.len(), l[0].window), (1, 6), "the program was started again");
    }
    #[test]
    fn any_bytes_will_do() {
        let mut l = vec![];
        let whole = msg(ADD, 1, 1, 0xff);
        for n in 0..whole.len() {
            apply(&mut l, &whole[..n]);
        }
        apply(&mut l, &[0xff; 964]);
        apply(&mut l, &[]);
        assert!(l.len() <= 1);
    }
}
