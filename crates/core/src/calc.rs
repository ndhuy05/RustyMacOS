//! Sums typed into Spotlight.

/// The result of `text`, if it is a sum and not just a number.
pub fn eval(text: &str) -> Option<String> {
    let s: Vec<char> = text.trim().trim_end_matches('=').chars().filter(|c| !c.is_whitespace()).map(|c| if c == '×' { '*' } else { c }).map(|c| if c == '÷' { '/' } else { c }).collect();
    if !s.iter().skip(1).any(|c| "+-*/^%".contains(*c)) || !s.iter().any(char::is_ascii_digit) {
        return None;
    }
    let mut p = Parser { s: &s, i: 0, depth: 0 };
    let v = p.sum()?;
    (p.i == s.len() && v.is_finite()).then(|| show(v))
}

fn show(v: f64) -> String {
    let r = format!("{v:.8}");
    let r = r.trim_end_matches('0').trim_end_matches('.');
    if r == "-0" {
        "0".into()
    } else {
        r.into()
    }
}

struct Parser<'a> {
    s: &'a [char],
    i: usize,
    depth: u32,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn take(&mut self, set: &str) -> Option<char> {
        let c = self.peek().filter(|c| set.contains(*c))?;
        self.i += 1;
        Some(c)
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(o) = self.take("+-") {
            let b = self.product()?;
            v = if o == '+' { v + b } else { v - b };
        }
        Some(v)
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(o) = self.take("*/") {
            let b = self.power()?;
            v = if o == '*' { v * b } else { v / b };
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        if self.take("-").is_some() {
            return self.nested(Self::power).map(|v| -v);
        }
        let mut v = self.atom()?;
        while self.take("%").is_some() {
            v /= 100.0;
        }
        if self.take("^").is_some() {
            return self.nested(Self::power).map(|e| v.powf(e));
        }
        Some(v)
    }
    fn nested(&mut self, f: fn(&mut Self) -> Option<f64>) -> Option<f64> {
        self.depth += 1;
        let v = if self.depth > 100 { None } else { f(self) };
        self.depth -= 1;
        v
    }
    fn atom(&mut self) -> Option<f64> {
        if self.take("(").is_some() {
            let v = self.nested(Self::sum)?;
            return self.take(")").map(|_| v);
        }
        let from = self.i;
        while self.take("0123456789.").is_some() {}
        self.s[from..self.i].iter().collect::<String>().parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::eval;
    #[test]
    fn sums() {
        for (q, a) in [("2+2*3", "8"), ("(2+2)*3", "12"), ("2^3^2", "512"), ("-2^2", "-4"), ("10/4", "2.5"), ("0.1+0.2", "0.3"), ("200*15%", "30"), ("7 × 6 =", "42")] {
            assert_eq!(eval(q).as_deref(), Some(a), "{q}");
        }
    }
    #[test]
    fn things_that_are_not_sums() {
        for q in ["", "42", "-5", "c++", "1/0", "(1+2", "2+", "win-r", &"(".repeat(5000), &format!("1+{}1", "-".repeat(5000))] {
            assert_eq!(eval(q), None, "{q}");
        }
    }
}
