//! Random values for `{{$random...}}` placeholders, with Faker's patterns. `words.rs` holds its words.

use std::collections::HashMap;
use std::sync::LazyLock;

use base64::prelude::{Engine, BASE64_STANDARD as B64};
use rand::seq::IndexedRandom;
use rand::Rng;

use crate::address::encode_component;
use crate::{time, words};

const DIGITS: &str = "0123456789";
/// Faker draws hexadecimal digits of both cases and lowers them, so letters are twice as likely.
const HEX: &str = "0123456789abcdefabcdef";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const UPPER_ALNUM: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const ALNUM: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// The lists of `words.rs` by name.
static LISTS: LazyLock<HashMap<&str, Vec<&str>>> =
    LazyLock::new(|| words::LISTS.iter().map(|(name, words)| (*name, words.split('|').collect())).collect());

fn n(from: u64, to: u64) -> u64 {
    rand::rng().random_range(from..=to)
}
fn coin() -> bool {
    rand::rng().random()
}
fn chars(set: &str, len: u64) -> String {
    let set: Vec<char> = set.chars().collect();
    (0..len).filter_map(|_| set.choose(&mut rand::rng())).collect()
}
fn many(count: u64, sep: &str, f: impl Fn() -> String) -> String {
    (0..count).map(|_| f()).collect::<Vec<_>>().join(sep)
}
/// A word of a list, with what it has in braces filled in.
fn word(list: &str) -> String {
    debug_assert!(LISTS.contains_key(list), "no list {list}");
    let words = LISTS.get(list).map_or(&[][..], Vec::as_slice);
    fill(words.choose(&mut rand::rng()).copied().unwrap_or_default())
}
/// Puts a word of the list `name` for `{{name}}`, a number for `{{0-99}}` and one of the words for `{{a/b}}`.
fn fill(text: &str) -> String {
    let Some((before, rest)) = text.split_once("{{") else { return text.to_string() };
    let (inside, after) = rest.split_once("}}").unwrap_or((rest, ""));
    debug_assert!(LISTS.contains_key(inside) || inside.contains(['-', '/']), "no list {inside}");
    let range = inside.split_once('-').and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)));
    let value = match range {
        Some((from, to)) => n(from, to).to_string(),
        None if LISTS.contains_key(inside) => word(inside),
        None => inside.split('/').collect::<Vec<_>>().choose(&mut rand::rng()).copied().unwrap_or_default().to_string(),
    };
    format!("{before}{value}{}", fill(after))
}

fn last_name() -> String {
    fill(if n(1, 100) > 5 {
        "{{person.last_name.generic}}"
    } else {
        "{{person.last_name.generic}}-{{person.last_name.generic}}"
    })
}
fn full_name() -> String {
    let sex = fill("{{female/male}}");
    let (first, last) = (word(&format!("person.first_name.{sex}")), last_name());
    let (prefix, suffix) = (word(&format!("person.prefix.{sex}")), word("person.suffix"));
    match n(1, 64) {
        1..=49 => format!("{first} {last}"),
        50..=56 => format!("{prefix} {first} {last}"),
        57..=63 => format!("{first} {last} {suffix}"),
        _ => format!("{prefix} {first} {last} {suffix}"),
    }
}
fn user() -> String {
    let (first, last) = (word("person.first_name.generic"), last_name());
    let name = match n(0, 2) {
        0 => format!("{first}{}{last}{}", fill("{{./_}}"), n(0, 99)),
        1 => format!("{first}{}{last}", fill("{{./_}}")),
        _ => format!("{first}{}", n(0, 99)),
    };
    name.replace('\'', "")
}
fn degrees(limit: i32) -> String {
    bruno_lang::js::number_to_string(f64::from(rand::rng().random_range(-limit * 10_000..=limit * 10_000)) / 1e4)
}
fn ipv4() -> String {
    many(4, ".", || n(0, 255).to_string())
}
fn ipv6() -> String {
    many(8, ":", || chars(HEX, 4))
}
fn domain_word() -> String {
    fill("{{word.adjective}}-{{word.noun}}").to_lowercase()
}

fn flickr(category: &str) -> String {
    format!("https://loremflickr.com/{}/{}{category}?lock={}", n(1, 3999), n(1, 3999), n(0, (1 << 53) - 1))
}
fn image() -> String {
    match coin() {
        true => flickr(""),
        false => format!("https://picsum.photos/seed/{}/{}/{}", chars(ALNUM, n(5, 10)), n(1, 3999), n(1, 3999)),
    }
}
fn avatar() -> String {
    fill(match coin() {
        true => "https://cdn.jsdelivr.net/gh/faker-js/assets-person-portrait/{{female/male}}/512/{{0-99}}.jpg",
        false => "https://avatars.githubusercontent.com/u/{{0-100000000}}",
    })
}
fn data_uri() -> String {
    let (w, h) = (n(1, 3999) as f64, n(1, 3999) as f64);
    let color = chars(HEX, 6);
    let text = format!(
        r#"<text x="{}" y="{}" font-size="20" alignment-baseline="middle" text-anchor="middle" fill="white">{w}x{h}</text>"#,
        w / 2.0,
        h / 2.0
    );
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" version="1.1" baseProfile="full" width="{w}" height="{h}"><rect width="100%" height="100%" fill="#{color}"/>{text}</svg>"##
    );
    match coin() {
        true => format!("data:image/svg+xml;charset=UTF-8,{}", encode_component(&svg)),
        false => format!("data:image/svg+xml;base64,{}", B64.encode(svg)),
    }
}

fn iban() -> String {
    let format = word("finance.iban");
    let mut parts = format.split(' ');
    let (country, mut account) = (parts.next().unwrap_or_default(), String::new());
    for (kind, len) in parts.map(|part| part.split_at(1)) {
        let mut left = len.parse().unwrap_or(0);
        while left > 0 {
            let next = match kind {
                "a" => chars(UPPER, 1),
                "c" if n(1, 5) == 5 => chars(UPPER, 1),
                "n" if left > 2 && n(1, 10) < 4 => fill("{{0/00}}{{1-9}}"),
                _ => chars(DIGITS, 1),
            };
            left -= next.len();
            account += &next;
        }
    }
    let digits = format!("{account}{country}00");
    let rest =
        digits.chars().filter_map(|c| c.to_digit(36)).fold(0, |r, d| (r * if d > 9 { 100 } else { 10 } + d) % 97);
    format!("{country}{:02}{account}", 98 - rest)
}
fn bic() -> String {
    let branch = match n(0, 3) {
        0 => "XXX".to_string(),
        1 => chars(UPPER_ALNUM, 3),
        _ => String::new(),
    };
    format!("{}{}{}{branch}", chars(UPPER, 4), word("finance.bic_country"), chars(UPPER_ALNUM, 2))
}
fn bitcoin() -> String {
    const MIXED: &str = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    const LOWER: &str = "023456789acdefghjklmnpqrstuvwxyz";
    match n(0, 3) {
        0 => format!("1{}", chars(MIXED, n(25, 33))),
        1 => format!("3{}", chars(MIXED, n(25, 33))),
        2 => format!("bc1{}", chars(LOWER, 39)),
        _ => format!("bc1p{}", chars(LOWER, 58)),
    }
}
fn price() -> String {
    let drawn = n(100, 100_000);
    let last = match n(0, 9) {
        0..=4 => 9,
        5..=7 => 5,
        8 => 0,
        _ => n(0, 9),
    };
    let cents = Some(drawn / 10 * 10 + last).filter(|cents| *cents <= 100_000).unwrap_or(drawn);
    format!("{}.{:02}", cents / 100, cents % 100)
}
fn file(extensions: &str) -> String {
    let words = many(n(1, 3), "_", || word("word.sample"));
    format!("{}.{}", words.to_lowercase().replace('-', "_"), word(extensions))
}

fn lorem(count: u64, sep: &str) -> String {
    many(count, sep, || word("lorem.word"))
}
fn sentence() -> String {
    let mut words = lorem(n(3, 10), " ");
    if let Some(first) = words.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    words + "."
}
fn sentences(from: u64, to: u64, sep: &str) -> String {
    many(n(from, to), sep, sentence)
}
fn paragraphs() -> String {
    many(3, "\n", || sentences(3, 3, " "))
}
/// A time between two numbers of seconds from now.
fn around(from: i64, to: i64) -> String {
    time::iso(time::now_ms() + rand::rng().random_range(from * 1000..=to * 1000))
}

pub fn uuid() -> String {
    let mut b: [u8; 16] = rand::rng().random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex::encode(b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

pub fn nanoid(len: u64) -> String {
    chars("useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict", len)
}

/// The value for `{{$name}}`, or `None` when the name is unknown.
pub fn generate(name: &str) -> Option<String> {
    Some(match name {
        "guid" | "randomUUID" => uuid(),
        "timestamp" => (time::now_ms() / 1000).to_string(),
        "isoTimestamp" => time::iso(time::now_ms()),
        "randomNanoId" => nanoid(21),
        "randomAlphaNumeric" => chars(ALNUM, 1),
        "randomBoolean" => coin().to_string(),
        "randomInt" => n(0, 1000).to_string(),
        "randomColor" => word("color.human"),
        "randomHexColor" => format!("#{}", chars(HEX, 6)),
        "randomAbbreviation" => word("hacker.abbreviation"),
        "randomIP" => {
            if coin() {
                ipv4()
            } else {
                ipv6()
            }
        }
        "randomIPV4" => ipv4(),
        "randomIPV6" => ipv6(),
        "randomMACAddress" => many(6, ":", || format!("{:02x}", n(0, 255))),
        "randomPassword" => chars(&format!("{ALNUM}_"), 15),
        "randomLocale" | "randomCountryCode" => word("location.country_code"),
        "randomUserAgent" => word("internet.user_agent_pattern"),
        "randomProtocol" => fill("{{http/https}}"),
        "randomSemver" => word("system.semver"),
        "randomFirstName" => word("person.first_name.generic"),
        "randomLastName" => last_name(),
        "randomFullName" => full_name(),
        "randomNamePrefix" => word("person.prefix.generic"),
        "randomNameSuffix" => word("person.suffix"),
        "randomJobArea" => word("person.job_area"),
        "randomJobDescriptor" => word("person.job_descriptor"),
        "randomJobTitle" => fill("{{person.job_descriptor}} {{person.job_area}} {{person.job_type}}"),
        "randomJobType" => word("person.job_type"),
        "randomPhoneNumber" => word("phone_number.national"),
        "randomPhoneNumberExt" => format!("{} x{}", word("phone_number.national"), chars(DIGITS, 3)),
        "randomCity" => word("location.city_pattern"),
        "randomStreetName" => word("location.street_pattern"),
        "randomStreetAddress" => fill("{{location.building_number}} {{location.street_pattern}}"),
        "randomCountry" => word("location.country"),
        "randomLatitude" => degrees(90),
        "randomLongitude" => degrees(180),
        "randomAvatarImage" => avatar(),
        "randomImageUrl" => image(),
        "randomAbstractImage" => flickr("/abstract"),
        "randomAnimalsImage" => flickr("/animals"),
        "randomBusinessImage" => flickr("/business"),
        "randomCatsImage" => flickr("/cats"),
        "randomCityImage" => flickr("/city"),
        "randomFoodImage" => flickr("/food"),
        "randomNightlifeImage" => flickr("/nightlife"),
        "randomFashionImage" => flickr("/fashion"),
        "randomPeopleImage" => flickr("/people"),
        "randomNatureImage" => flickr("/nature"),
        "randomSportsImage" => flickr("/sports"),
        "randomTransportImage" => flickr("/transport"),
        "randomImageDataUri" => data_uri(),
        "randomBankAccount" => chars(DIGITS, 8),
        "randomBankAccountName" => fill("{{finance.account_type}} Account"),
        "randomCreditCardMask" => {
            let iban = iban();
            let (head, tail) = (&iban[..4], &iban[iban.len() - 2..]);
            format!("{head}{}{tail}", "*".repeat(iban.len() - 6))
        }
        "randomBankAccountBic" => bic(),
        "randomBankAccountIban" => iban(),
        "randomTransactionType" => word("finance.transaction_type"),
        "randomCurrencyCode" => word("finance.currency.code"),
        "randomCurrencyName" => word("finance.currency.name"),
        "randomCurrencySymbol" => word("finance.currency.symbol"),
        "randomBitcoin" => bitcoin(),
        "randomCompanyName" | "randomCompanySuffix" => word("company.name_pattern"),
        "randomBs" => fill("{{company.buzz_verb}} {{company.buzz_adjective}} {{company.buzz_noun}}"),
        "randomBsAdjective" => word("company.buzz_adjective"),
        "randomBsBuzz" => word("company.buzz_verb"),
        "randomBsNoun" => word("company.buzz_noun"),
        "randomCatchPhrase" => fill("{{company.adjective}} {{company.descriptor}} {{company.noun}}"),
        "randomCatchPhraseAdjective" => word("company.adjective"),
        "randomCatchPhraseDescriptor" => word("company.descriptor"),
        "randomCatchPhraseNoun" => word("company.noun"),
        "randomDatabaseColumn" => word("database.column"),
        "randomDatabaseType" => word("database.type"),
        "randomDatabaseCollation" => word("database.collation"),
        "randomDatabaseEngine" => word("database.engine"),
        "randomDateFuture" => around(1, 365 * 86_400),
        "randomDatePast" => around(-365 * 86_400, -1),
        "randomDateRecent" => around(-86_400, -1),
        "randomWeekday" => word("date.weekday.wide"),
        "randomMonth" => word("date.month.wide"),
        "randomDomainName" => domain_word() + &fill(".{{internet.domain_suffix}}"),
        "randomDomainSuffix" => word("internet.domain_suffix"),
        "randomDomainWord" => domain_word(),
        "randomEmail" => user() + &fill("@{{internet.free_email}}"),
        "randomExampleEmail" => user() + &fill("@{{internet.example_email}}"),
        "randomUserName" => user(),
        "randomUrl" => format!(
            "https://{}{}",
            domain_word(),
            fill(if coin() { ".{{internet.domain_suffix}}/" } else { ".{{internet.domain_suffix}}" })
        ),
        "randomFileName" => file("system.file_ext"),
        "randomFileType" => word("system.file_type"),
        "randomFileExt" => word("system.file_ext"),
        "randomCommonFileName" => file("system.common_file_ext"),
        "randomCommonFileType" => word("system.common_file_type"),
        "randomCommonFileExt" => word("system.common_file_ext"),
        "randomFilePath" => format!("{}/{}", word("system.directory_path"), file("system.file_ext")),
        "randomDirectoryPath" => word("system.directory_path"),
        "randomMimeType" => word("system.mime_type"),
        "randomPrice" => price(),
        "randomProduct" => word("commerce.product_name.product"),
        "randomProductAdjective" => word("commerce.product_name.adjective"),
        "randomProductMaterial" => word("commerce.product_name.material"),
        "randomProductName" => fill(
            "{{commerce.product_name.adjective}} {{commerce.product_name.material}} {{commerce.product_name.product}}",
        ),
        "randomDepartment" => word("commerce.department"),
        "randomNoun" | "randomWord" => word("hacker.noun"),
        "randomVerb" => word("hacker.verb"),
        "randomIngverb" => word("hacker.ingverb"),
        "randomAdjective" => word("hacker.adjective"),
        "randomPhrase" => word("hacker.phrase"),
        "randomWords" | "randomLoremWords" => lorem(3, " "),
        "randomLoremWord" => word("lorem.word"),
        "randomLoremSentence" => sentence(),
        "randomLoremSentences" => sentences(2, 6, " "),
        "randomLoremParagraph" => sentences(3, 3, " "),
        "randomLoremParagraphs" => paragraphs(),
        "randomLoremText" => match n(0, 4) {
            0 => sentence(),
            1 => sentences(2, 6, " "),
            2 => sentences(3, 3, " "),
            3 => paragraphs(),
            _ => sentences(1, 5, "\n"),
        },
        "randomLoremSlug" => lorem(3, "-"),
        "randomLoremLines" => sentences(1, 5, "\n"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_complete() {
        let names = regex::Regex::new(r#""(random\w+)""#).unwrap();
        for name in names.captures_iter(include_str!("mock.rs")).flat_map(|c| [c.extract::<1>().1[0]; 200]) {
            let value = generate(name).unwrap_or_else(|| panic!("{name} is unknown"));
            assert!(!value.is_empty() && !value.contains("{{") && !value.contains("}}"), "{name}: {value}");
        }
    }

    #[test]
    fn ibans_have_the_right_check_digits() {
        for _ in 0..1000 {
            let iban = iban();
            let digits = (iban[4..].to_string() + &iban[..4])
                .chars()
                .map(|c| c.to_digit(36).unwrap().to_string())
                .collect::<String>();
            assert_eq!(digits.chars().fold(0, |rest, c| (rest * 10 + c.to_digit(10).unwrap()) % 97), 1, "{iban}");
        }
    }
}
