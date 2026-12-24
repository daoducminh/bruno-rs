//! `new Date(text).getTime()` the way Node.js reads the text: as ISO 8601, or else word by word.

use chrono::{DateTime, Duration, Local, LocalResult, NaiveDate, TimeZone, Utc};

use crate::time::CYCLE;

/// The last moment that a JavaScript date can hold, in milliseconds.
const LAST: i64 = 8_640_000_000_000_000;
/// Numbers keep this many digits.
const DIGITS: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    Month(i64),
    /// Hours to add: 0 or 12.
    Half(i64),
    /// Hours east of Greenwich.
    Zone(i64),
    /// The `T` between date and time.
    Time,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    /// The value and its number of digits.
    Number(i64, usize),
    Symbol(char),
    /// A word, and whether it is only one letter.
    Word(Word, bool),
    Space,
    Other,
    End,
}

fn word(text: &str) -> Word {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let start: String = text.chars().take(3).collect::<String>().to_ascii_lowercase();
    if let Some(i) = MONTHS.iter().position(|m| *m == start) {
        return Word::Month(i as i64 + 1);
    }
    match (text.chars().count(), start.as_str()) {
        (2, "am") => Word::Half(0),
        (2, "pm") => Word::Half(12),
        (1, "z") | (2, "ut") | (3, "utc" | "gmt") => Word::Zone(0),
        (3, "edt") => Word::Zone(-4),
        (3, "cdt" | "est") => Word::Zone(-5),
        (3, "mdt" | "cst") => Word::Zone(-6),
        (3, "pdt" | "mst") => Word::Zone(-7),
        (3, "pst") => Word::Zone(-8),
        (1, "t") => Word::Time,
        _ => Word::Unknown,
    }
}

fn tokens(text: &str) -> Vec<Token> {
    // Line separators count as words here.
    let is_space = |c: char| c.is_whitespace() && !matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}') || c == '\u{feff}';
    let chars: Vec<char> = text.chars().take_while(|c| *c != '\0').collect();
    let run = |from: usize, is: &dyn Fn(char) -> bool| from + chars[from..].iter().take_while(|c| is(**c)).count();
    let (mut out, mut i) = (Vec::new(), 0);
    while let Some(&c) = chars.get(i) {
        let start = i;
        i += 1;
        out.push(match c {
            '0'..='9' => {
                i = run(start, &|c| c.is_ascii_digit());
                let digits = chars[start..i].iter().skip_while(|c| **c == '0').take(DIGITS);
                Token::Number(digits.fold(0, |n, d| n * 10 + i64::from(*d as u32 - '0' as u32)), i - start)
            }
            ':' | '-' | '+' | '.' | ')' => Token::Symbol(c),
            c if c >= 'A' && !is_space(c) => {
                i = run(start, &|c| c >= 'A' && !is_space(c));
                Token::Word(word(&chars[start..i].iter().collect::<String>()), i == start + 1)
            }
            c if is_space(c) => Token::Space,
            '(' => {
                let mut open = 1;
                while let (1.., Some(c)) = (open, chars.get(i)) {
                    open += i32::from(*c == '(') - i32::from(*c == ')');
                    i += 1;
                }
                Token::Other
            }
            _ => Token::Other,
        });
    }
    out
}

/// The first three digits after the point.
fn milliseconds(number: i64, length: usize) -> i64 {
    match length.min(DIGITS) as u32 {
        length @ 0..=3 => number * 10_i64.pow(3 - length),
        length => number / 10_i64.pow(length - 3),
    }
}

#[derive(Default)]
struct Reader {
    tokens: Vec<Token>,
    at: usize,
    day: Vec<i64>,
    month: Option<i64>,
    is_iso: bool,
    time: Vec<i64>,
    half: Option<i64>,
    east: Option<bool>,
    hours: Option<i64>,
    minutes: Option<i64>,
}

impl Reader {
    fn peek(&self) -> Token {
        self.tokens.get(self.at).copied().unwrap_or(Token::End)
    }

    fn next(&mut self) -> Token {
        let token = self.peek();
        self.at += 1;
        token
    }

    fn skip(&mut self, symbol: char) -> bool {
        let found = self.peek() == Token::Symbol(symbol);
        self.at += usize::from(found);
        found
    }

    /// Takes a number with this many digits, if it is not over `last` and not under `first`.
    fn number(&mut self, length: usize, first: i64, last: i64) -> Option<i64> {
        match self.peek() {
            Token::Number(n, l) if l == length && (first..=last).contains(&n) => {
                self.at += 1;
                Some(n)
            }
            _ => None,
        }
    }

    fn zone(&mut self, hours: i64) {
        (self.east, self.hours, self.minutes) = (Some(hours >= 0), Some(hours.abs()), Some(0));
    }

    /// Whether the time goes on with this number.
    fn expects(&self, n: i64) -> bool {
        let last = match self.time.len() {
            1 | 2 => 59,
            3 => 999,
            _ => return false,
        };
        n <= last
    }

    fn end_time(&mut self, n: i64) {
        self.time.push(n);
        self.time.resize(self.time.len().max(4), 0);
    }

    /// Reads `yyyy-mm-ddThh:mm:ss.sssZ`. `Some(false)` means that the rest is written in words.
    fn iso(&mut self) -> Option<bool> {
        if let Token::Symbol(sign @ ('+' | '-')) = self.peek() {
            self.at += 1;
            let Token::Number(year, 6) = self.peek() else {
                self.at -= 1;
                return Some(false);
            };
            if sign == '-' && year == 0 {
                // The number is lost, the sign is not.
                self.tokens[self.at] = Token::Symbol(sign);
                return Some(false);
            }
            self.at += 1;
            self.day.push(if sign == '-' { -year } else { year });
        } else {
            let Some(year) = self.number(4, 0, 9999) else { return Some(false) };
            self.day.push(year);
        }
        for last in [12, 31] {
            if self.skip('-') {
                let Some(n) = self.number(2, 1, last) else { return Some(false) };
                self.day.push(n);
            } else {
                break;
            }
        }
        if let Token::Word(Word::Time, _) = self.peek() {
            self.at += 1;
            let hour = self.number(2, 0, 24)?;
            let last = if hour == 24 { 0 } else { 59 };
            self.time.push(hour);
            if !self.skip(':') {
                return None;
            }
            let minute = self.number(2, 0, last)?;
            self.time.push(minute);
            if self.skip(':') {
                let second = self.number(2, 0, last)?;
                self.time.push(second);
                if self.skip('.') {
                    let Token::Number(n, length) = self.next() else { return None };
                    if hour == 24 && n > 0 {
                        return None;
                    }
                    self.time.push(milliseconds(n, length));
                }
            }
            match self.peek() {
                Token::Word(Word::Zone(0), true) => {
                    self.at += 1;
                    self.zone(0);
                }
                Token::Symbol(sign @ ('+' | '-')) => {
                    self.at += 1;
                    self.east = Some(sign == '+');
                    if let Token::Number(n, 4) = self.peek() {
                        self.at += 1;
                        if n / 100 > 23 || n % 100 > 59 {
                            return None;
                        }
                        (self.hours, self.minutes) = (Some(n / 100), Some(n % 100));
                    } else {
                        self.hours = Some(self.number(2, 0, 23)?);
                        if !self.skip(':') {
                            return None;
                        }
                        self.minutes = Some(self.number(2, 0, 59)?);
                    }
                }
                _ => {}
            }
            if self.peek() != Token::End {
                return None;
            }
        } else if self.peek() != Token::End {
            return Some(false);
        }
        if self.time.is_empty() {
            self.zone(0);
        }
        self.is_iso = true;
        Some(true)
    }

    /// Reads whatever `iso` left, one word or number after the other.
    fn words(&mut self) -> Option<()> {
        let mut has_number = !self.day.is_empty();
        loop {
            match self.next() {
                Token::End => return Some(()),
                Token::Number(n, _) => {
                    has_number = true;
                    if self.skip(':') {
                        let twice = self.skip(':');
                        if self.time.len() >= if twice { 1 } else { 4 } {
                            return None;
                        }
                        self.time.push(n);
                        if twice {
                            self.time.push(0);
                        } else {
                            self.skip('.');
                        }
                    } else if self.skip('.') && self.expects(n) {
                        self.time.push(n);
                        let Token::Number(n, length) = self.next() else { return None };
                        self.end_time(milliseconds(n, length));
                    } else if self.hours.is_some() && self.minutes.is_none() && n <= 59 {
                        self.minutes = Some(n);
                    } else if self.expects(n) {
                        self.end_time(n);
                        match self.peek() {
                            Token::End | Token::Space | Token::Symbol('+' | '-') | Token::Word(Word::Zone(0), true) => {
                            }
                            _ => return None,
                        }
                    } else {
                        if self.day.len() == 3 {
                            return None;
                        }
                        self.day.push(n);
                        self.skip('-');
                    }
                }
                Token::Word(Word::Half(hours), _) if !self.time.is_empty() => self.half = Some(hours),
                Token::Word(Word::Month(month), _) => {
                    self.month = Some(month);
                    self.skip('-');
                }
                Token::Word(Word::Zone(hours), _) if has_number => self.zone(hours),
                Token::Word(..) => {
                    if has_number || matches!(self.peek(), Token::Number(..)) {
                        return None;
                    }
                }
                Token::Symbol(sign @ ('+' | '-'))
                    if !self.time.is_empty() || (self.hours, self.minutes) == (Some(0), Some(0)) =>
                {
                    self.east = Some(sign == '+');
                    let (mut n, mut length) = (0, 0);
                    if let Token::Number(number, l) = self.peek() {
                        self.at += 1;
                        (n, length) = (number, l);
                    }
                    has_number = true;
                    (self.hours, self.minutes) = match length {
                        _ if self.peek() == Token::Symbol(':') => (Some(n), None),
                        1 | 2 => (Some(n), Some(0)),
                        3 | 4 => (Some(n / 100), Some(n % 100)),
                        _ => return None,
                    };
                }
                Token::Symbol('+' | '-' | ')') if has_number => return None,
                _ => {}
            }
        }
    }

    fn date(&self) -> Option<(i64, i64, i64)> {
        let is_day = |n: i64| (1..=31).contains(&n);
        let part = |i: usize| self.day.get(i).copied().unwrap_or(1);
        if self.day.is_empty() {
            return None;
        }
        let (year, month, day) = match self.month {
            None if self.is_iso || !is_day(part(0)) => (part(0), part(1), part(2)),
            None => (part(2), part(0), part(1)),
            Some(month) if !is_day(part(0)) => (part(0), month, part(1)),
            Some(month) => (part(1), month, part(0)),
        };
        let century = match year {
            0..=49 if !self.is_iso => 2000,
            50..=99 if !self.is_iso => 1900,
            _ => 0,
        };
        ((1..=12).contains(&month) && is_day(day)).then_some((year + century, month, day))
    }

    fn time(&self) -> Option<i64> {
        let part = |i: usize| self.time.get(i).copied().unwrap_or(0);
        let (mut hour, rest) = (part(0), part(1) * 60_000 + part(2) * 1000 + part(3));
        if let Some(half) = self.half {
            if hour > 12 {
                return None;
            }
            hour = hour % 12 + half;
        }
        let fits = part(1) <= 59 && part(2) <= 59 && part(3) <= 999 && hour <= 23;
        (fits || hour == 24 && rest == 0).then_some(hour * 3_600_000 + rest)
    }
}

/// The time in milliseconds, or `None` for `Invalid Date`.
pub fn parse(text: &str) -> Option<i64> {
    let mut reader = Reader { tokens: tokens(text), ..Reader::default() };
    if !reader.iso()? {
        reader.words()?;
    }
    let (year, month, day) = reader.date()?;
    if year.abs() > 400_000 {
        return None;
    }
    let first = NaiveDate::from_ymd_opt(year.rem_euclid(400) as i32, month as u32, 1)?;
    let days = first.signed_duration_since(NaiveDate::default()).num_days() + day - 1;
    let at = days * 86_400_000 + year.div_euclid(400) * CYCLE + reader.time()?;
    let at = match reader.east {
        Some(east) => {
            // The original counts with 32 bits.
            let count = |n: Option<i64>, seconds: u32| (n.unwrap_or(0) as u32).wrapping_mul(seconds);
            let offset = count(reader.hours, 3600).wrapping_add(count(reader.minutes, 60));
            let offset = i64::from(i32::try_from(offset).ok()?) * 1000;
            at + if east { -offset } else { offset }
        }
        None => local(at)?,
    };
    (at.abs() <= LAST).then_some(at)
}

/// A time on the clock of this machine.
fn local(at: i64) -> Option<i64> {
    // The library ends before JavaScript does, and the rules no longer change there.
    let shift = if at.abs() > 500 * CYCLE { at.signum() * 250 * CYCLE } else { 0 };
    let clock = DateTime::<Utc>::from_timestamp_millis(at - shift)?.naive_utc();
    let at = match Local.from_local_datetime(&clock) {
        LocalResult::Single(t) => t,
        LocalResult::Ambiguous(a, b) => a.min(b),
        // The clock went forward over this time: it counts from before that.
        LocalResult::None => {
            let day = Duration::days(1);
            Local.from_local_datetime(&(clock - day)).earliest()? + day
        }
    };
    Some(at.timestamp_millis() + shift)
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::time::iso;

    #[test]
    fn iso_dates() {
        for (text, wanted) in [
            ("2020-02-03", "2020-02-03T00:00:00.000Z"),
            ("2020-02-03T04:05:06.789Z", "2020-02-03T04:05:06.789Z"),
            ("2020-02-03T24:00Z", "2020-02-04T00:00:00.000Z"),
            ("+012020-02-03T04:05+01:30", "+012020-02-03T02:35:00.000Z"),
            ("-000001-01-01T00:00Z", "-000001-01-01T00:00:00.000Z"),
            ("+275760-09-13", "+275760-09-13T00:00:00.000Z"),
        ] {
            assert_eq!(parse(text).map(iso).as_deref(), Some(wanted), "{text}");
        }
    }

    #[test]
    fn dates_in_words() {
        for (text, wanted) in [
            ("Tue, 14 Nov 2023 22:13:20 GMT", "2023-11-14T22:13:20.000Z"),
            ("Nov 14 2023 10:13 pm UTC", "2023-11-14T22:13:00.000Z"),
            ("(a (b)) 14 november 49 1:2:3.4 GMT-0230", "2049-11-14T03:32:03.400Z"),
            ("2/30/50 0:0 PST", "1950-03-02T08:00:00.000Z"),
            ("4 GMT", "2001-04-01T00:00:00.000Z"),
        ] {
            assert_eq!(parse(text).map(iso).as_deref(), Some(wanted), "{text}");
        }
    }

    #[test]
    fn no_dates() {
        for text in
            ["", "x", "2020-02-03T", "2020-02-03T25:00Z", "32 Jan 2020 1:00 am x", "+275760-09-14", "13:00 PM 1/1/20"]
        {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
