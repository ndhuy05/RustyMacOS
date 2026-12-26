//! How well a name fits what was typed.

/// Vietnamese input turns `downloads` into `dơnloads` and `restart` into `rétart`.
const ACCENTS: [(char, &str); 7] = [('a', "àáảãạăằắẳẵặâầấẩẫậ"), ('e', "èéẻẽẹêềếểễệ"), ('i', "ìíỉĩị"), ('o', "òóỏõọôồốổỗộơờớởỡợ"), ('u', "ùúủũụưừứửữự"), ('y', "ỳýỷỹỵ"), ('d', "đ")];

fn plain(s: &str) -> String {
    let one = |c: char| ACCENTS.iter().find(|a| !c.is_ascii() && a.1.contains(c)).map_or(c, |a| a.0);
    s.to_lowercase().chars().map(one).collect()
}

/// Higher is better; `None` when it does not fit at all.
pub fn score(query: &str, name: &str) -> Option<i32> {
    let (q, n) = (plain(query.trim()), plain(name));
    if q.is_empty() {
        return None;
    }
    // Between equals the shorter name wins.
    let short = -(n.chars().count().min(60) as i32);
    if n == q {
        return Some(1000);
    }
    if n.starts_with(&q) {
        return Some(800 + short);
    }
    let words: Vec<&str> = n.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(&q)) {
        return Some(600 + short);
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if q.chars().count() > 1 && initials.starts_with(&q) {
        return Some(500 + short);
    }
    if q.contains(' ') && q.split_whitespace().all(|part| words.iter().any(|w| w.starts_with(part))) {
        return Some(450 + short);
    }
    if q.chars().count() > 1 && n.contains(&q) {
        return Some(300 + short);
    }
    // Letters in the right order, for those who type fast: `vsc` for Visual Studio Code is above.
    let mut rest = n.chars();
    (q.chars().count() > 2 && q.chars().all(|c| rest.any(|x| x == c))).then_some(100 + short)
}

/// The best `max` of them, best first.
pub fn best<T>(query: &str, items: impl IntoIterator<Item = T>, name: impl Fn(&T) -> &str, max: usize) -> Vec<(i32, T)> {
    let mut out: Vec<(i32, T)> = items.into_iter().filter_map(|t| score(query, name(&t)).map(|s| (s, t))).collect();
    out.sort_by_key(|o| std::cmp::Reverse(o.0));
    // Loose fits only help when there is nothing better.
    if out.first().is_some_and(|o| o.0 > 200) {
        out.retain(|o| o.0 > 200);
    }
    out.truncate(max);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loose_fits_give_way() {
        let names = ["Character Map", "Terminal"];
        assert_eq!(best("term", names, |n| n, 9).len(), 1);
        assert_eq!(best("chrm", names, |n| n, 9).len(), 1);
    }
    #[test]
    fn order_of_fits() {
        let names = ["Notepad", "Notepad++", "OneNote", "Visual Studio Code", "Photos", "Video Editor"];
        let top = |q| best(q, names, |n| n, 9).into_iter().map(|b| b.1).collect::<Vec<_>>();
        assert_eq!(top("note")[..2], ["Notepad", "Notepad++"]);
        assert_eq!(top("vsc")[0], "Visual Studio Code");
        assert_eq!(top("studio")[0], "Visual Studio Code");
        assert_eq!(top("vis cod")[0], "Visual Studio Code");
        assert!(top("zzz").is_empty() && top(" ").is_empty());
        assert_eq!(top("photos")[0], "Photos");
    }
    #[test]
    fn letters_beyond_ascii() {
        assert!(score("tài", "Tài liệu").is_some());
        assert!(score("ệ", "Tài liệu").is_none());
    }
    #[test]
    fn typed_with_vietnamese_input_on() {
        for (typed, name) in [("dơnloads", "Downloads"), ("rétart", "Restart"), ("shut dơn", "Shut down"), ("tai lieu", "Tài liệu"), ("đia", "Dia")] {
            assert!(score(typed, name).is_some(), "{typed}");
        }
    }
}
